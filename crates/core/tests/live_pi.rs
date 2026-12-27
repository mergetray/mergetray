//! Live checks against the real Pi inside MergeTray (`pi --mode rpc`). They use
//! the model providers configured for Pi (a few small turns), so they only run
//! on request:
//! `cargo test -p mergetray-core --test live_pi -- --ignored`
//!
//! Pi's own default model is used unless `MERGETRAY_LIVE_PI_MODEL` names one
//! (`provider/id`, as `pi --list-models` shows); pick a small one. The
//! session files land in Pi's own session folder, under the temporary
//! worktree's path.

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
use mergetray_core::ids::{SessionId, StreamId};
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, ExecutionPolicy, ItemStatus, Session,
    SessionItem, SessionProvider, SessionState,
};
use mergetray_core::signals::AgentSignals;
use mergetray_core::time::SystemClock;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{Core, CoreDeps};

use live_support::{NoGitHub, make_clone};

fn setup(root: &Path) -> (Core, StreamId) {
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
        deps.tools.pi.is_some(),
        "pi not found on the login shell PATH"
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
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Live Pi check".to_owned(),
                intent: "Verify MergeTray can follow Pi through RPC mode.".to_owned(),
                repository_id: Some(repository.id),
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
    (core, stream.id)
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

fn start_session(core: &Core, stream_id: StreamId, prompt: &str) -> Session {
    let ActionOutcome::SessionStarted { session, .. } = core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                execution_policy: ExecutionPolicy::Ordinary,
                provider: SessionProvider::Pi,
                stream_id,
                prompt: prompt.to_owned(),
                spoken: false,
                files: Vec::new(),
                model: std::env::var("MERGETRAY_LIVE_PI_MODEL").ok(),
                effort: Some("low".to_owned()),
            },
        )
        .unwrap()
    else {
        panic!("expected a session");
    };
    *session
}

/// MergeTray's extension asks before a write outside the worktree; the file
/// is written after approval. Commands run without a question.
fn write_outside_worktree_runs_after_approval(core: &Core, session_id: SessionId) {
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("permission-probe.txt");
    follow_up(
        core,
        session_id,
        &format!(
            "Use the write tool to create exactly this file with the content ok, and do nothing else: {}. If it is blocked, reply with exactly: blocked",
            target.display()
        ),
    );
    let waiting = wait_for(core, session_id, "the approval request", |detail| {
        detail.summary.session.state == SessionState::WaitingForApproval
    });
    let approval = waiting
        .approvals
        .iter()
        .find(|approval| approval.status == ApprovalStatus::Pending)
        .unwrap();
    assert_eq!(approval.kind, ApprovalKind::Permissions);
    let permissions = approval.request.permissions.clone().unwrap_or_default();
    assert_eq!(
        permissions.get("tool").and_then(|tool| tool.as_str()),
        Some("write"),
        "{:?}",
        approval.request
    );
    assert!(!target.exists());
    let _approved = core
        .dispatch(
            Actor::Human,
            Action::ResolveApproval {
                approval_id: approval.id,
                decision: ApprovalDecision::Accept,
            },
        )
        .unwrap();
    let second = wait_for(core, session_id, "the second turn", |detail| {
        !detail.summary.session.state.is_active() && detail.turns.len() == 2
    });
    assert_eq!(second.summary.session.state, SessionState::Idle);
    assert!(
        second.items.iter().any(|record| matches!(
            &record.item,
            SessionItem::FileChange {
                status: ItemStatus::Completed,
                ..
            }
        )),
        "{:#?}",
        second.items
    );
    assert!(target.exists());
}

#[test]
#[ignore = "uses the real Pi and model turns"]
fn pi_runs_inside_mergetray_over_rpc() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let session = start_session(&core, stream_id, "Reply with exactly: live ok");
    let turns = |count: usize| {
        move |detail: &SessionDetail| {
            !detail.summary.session.state.is_active() && detail.turns.len() == count
        }
    };
    let first = wait_for(&core, session.id, "the first turn", turns(1));
    assert_eq!(
        first.summary.session.state,
        SessionState::Idle,
        "{:?}",
        first.summary.session.state_detail
    );
    let answer = first.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("live ok"), "last message: {answer:?}");
    let model = first.summary.session.model.clone().unwrap_or_default();
    assert!(model.contains('/'), "Pi reports provider/model: {model}");

    write_outside_worktree_runs_after_approval(&core, session.id);

    let usage = || {
        core.metrics(&mergetray_core::metrics::MetricsQuery {
            days: 7,
            repository_id: None,
            utc_offset_minutes: 0,
            grain: None,
        })
        .unwrap()
        .current
        .tokens
    };
    let before_resume = usage();
    assert!(before_resume.input > 0 && before_resume.output > 0);
    // Ending stops the process; a follow-up resumes the same Pi session.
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
    let answer = third.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("live ok"), "remembers: {answer:?}");
    assert!(usage().input > before_resume.input);
    core.shutdown();
}

#[test]
#[ignore = "uses the real Pi (no model turn)"]
fn pi_lists_its_models_and_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let models = core.list_models(SessionProvider::Pi).unwrap();
    assert!(!models.is_empty(), "Pi lists its configured models");
    assert!(
        models.iter().all(|model| model.id.contains('/')),
        "each is provider/model: {models:?}"
    );
    assert!(
        models.iter().filter(|model| model.is_default).count() <= 1,
        "{models:?}"
    );
    let _commands = core
        .prompt_commands(stream_id, SessionProvider::Pi)
        .unwrap();
    assert!(core.stream_detail(stream_id).unwrap().sessions.is_empty());
    core.shutdown();
}
