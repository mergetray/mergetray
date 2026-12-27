//! Live checks against real Claude Code inside MergeTray (stream-json). They use
//! the signed-in Claude account (a few small turns), so they only run on request:
//! `cargo test -p mergetray-core --test live_claude -- --ignored`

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
    ApprovalDecision, ApprovalStatus, ExecutionPolicy, ItemStatus, Session, SessionItem,
    SessionProvider, SessionState,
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
        deps.tools.claude.is_some(),
        "claude not found on the login shell PATH"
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
                title: "Live Claude Code check".to_owned(),
                intent: "Verify MergeTray can follow Claude Code through stream-json.".to_owned(),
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

#[test]
#[ignore = "uses real Claude Code command discovery; no model turn"]
fn claude_composer_catalog_uses_the_working_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let commands_dir = root.join("clone/.claude/commands");
    std::fs::create_dir_all(&commands_dir).unwrap();
    std::fs::write(
        commands_dir.join("mergetray-check.md"),
        "---\ndescription: Verify composer discovery.\n---\nCheck the composer.\n",
    )
    .unwrap();
    let commands = core
        .prompt_commands(stream_id, SessionProvider::ClaudeCode)
        .unwrap();
    assert!(
        commands
            .iter()
            .any(|command| command.invocation == "/mergetray-check")
    );
    assert!(core.stream_detail(stream_id).unwrap().sessions.is_empty());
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
            "timed out waiting for {what}: {:?}",
            detail.summary.session.state
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A worktree whose own settings make Claude Code ask before `touch`,
/// whatever the user's permission settings allow.
fn worktree_asking_before_touch(core: &Core, stream_id: StreamId) -> std::path::PathBuf {
    let ActionOutcome::EnvironmentReady { environment, .. } = core
        .dispatch(Actor::Human, Action::EnsureEnvironment { stream_id })
        .unwrap()
    else {
        panic!("expected a worktree");
    };
    let worktree = Path::new(&environment.path).to_path_buf();
    std::fs::create_dir_all(worktree.join(".claude")).unwrap();
    std::fs::write(
        worktree.join(".claude/settings.local.json"),
        r#"{"permissions":{"ask":["Bash(touch:*)"]}}"#,
    )
    .unwrap();
    worktree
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
                provider: SessionProvider::ClaudeCode,
                stream_id,
                prompt: prompt.to_owned(),
                spoken: false,
                files: Vec::new(),
                // The cheapest model is plenty for these checks.
                model: Some("haiku".to_owned()),
                effort: Some("low".to_owned()),
            },
        )
        .unwrap()
    else {
        panic!("expected a session");
    };
    *session
}

#[test]
#[ignore = "uses the real Claude Code and model turns"]
fn claude_code_runs_inside_mergetray_over_stream_json() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let worktree = worktree_asking_before_touch(&core, stream_id);
    let session = start_session(&core, stream_id, "Reply with exactly: live ok");
    let turns = |count: usize| {
        move |detail: &SessionDetail| {
            !detail.summary.session.state.is_active() && detail.turns.len() == count
        }
    };
    let first = wait_for(&core, session.id, "the first turn", turns(1));
    assert_eq!(first.summary.session.state, SessionState::Idle);
    let answer = first.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("live ok"), "last message: {answer:?}");
    let model = first.summary.session.model.clone().unwrap_or_default();
    assert!(
        model.starts_with("claude-haiku"),
        "init reports the model: {model}"
    );

    // A command covered by an ask rule waits for the person and runs after approval.
    follow_up(
        &core,
        session.id,
        "Use the Bash tool to run exactly this command and nothing else: touch permission-probe.txt. If it is denied, reply with exactly: denied",
    );
    let waiting = wait_for(&core, session.id, "the permission request", |detail| {
        detail.summary.session.state == SessionState::WaitingForApproval
    });
    let approval = waiting
        .approvals
        .iter()
        .find(|approval| approval.status == ApprovalStatus::Pending)
        .unwrap();
    assert_eq!(
        approval.request.command.as_deref(),
        Some("touch permission-probe.txt")
    );
    assert!(!worktree.join("permission-probe.txt").exists());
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
        second.approvals.first().unwrap().status,
        ApprovalStatus::Accepted
    );
    assert_eq!(second.summary.session.state, SessionState::Idle);
    assert!(
        second.items.iter().any(|record| matches!(
            &record.item,
            SessionItem::Command { status: ItemStatus::Completed, command, .. }
                if command.contains("touch")
        )),
        "{:#?}",
        second.items
    );
    assert!(worktree.join("permission-probe.txt").exists());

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
    // Ending stops the process; a follow-up resumes the conversation.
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
    let after_resume = usage();
    assert!(after_resume.input > before_resume.input);
    assert!(after_resume.output > before_resume.output);
    core.shutdown();
}

#[test]
#[ignore = "uses the real Claude Code (no model turn)"]
fn claude_code_names_the_versions_its_aliases_mean() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, _stream) = setup(&root);
    let models = core.list_models(SessionProvider::ClaudeCode).unwrap();
    let names: Vec<&str> = models
        .iter()
        .map(|model| model.display_name.as_str())
        .collect();
    assert!(
        names
            .iter()
            .all(|name| name.chars().any(|c| c.is_ascii_digit())),
        "every alias resolves to a version: {names:?}"
    );
    assert_eq!(
        models.iter().filter(|model| model.is_default).count(),
        1,
        "the user's default is one of them: {models:?}"
    );
    core.shutdown();
}

/// A successful native schema turn and ordinary follow-up through the core.
/// Invalid/missing results and interrupted turns are checked by the fake, not this probe.
#[test]
#[ignore = "uses real Claude Code structured output and one ordinary follow-up"]
fn claude_code_structured_task_result_is_validated_and_retained() {
    use mergetray_core::sessions::TaskResultStatus;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let local = core
        .task_catalog()
        .unwrap()
        .definitions
        .into_iter()
        .find(|task| task.name == "Review local work")
        .unwrap();
    let schema = serde_json::json!({"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false});
    let _saved = core
        .dispatch(
            Actor::Human,
            Action::SaveTaskDefinition {
                execution_policy: ExecutionPolicy::Ordinary,
                id: Some(local.id),
                expected_revision: Some(local.revision),
                name: local.name,
                template: "Return an object with ok set to true. Do not use tools or change files."
                    .to_owned(),
                parameters: vec![],
                result_schema: Some(schema.clone()),
            },
        )
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = core
        .dispatch(
            Actor::Human,
            Action::StartLocalReview {
                stream_id,
                provider: SessionProvider::ClaudeCode,
                model: None,
                effort: None,
                approval_level: None,
            },
        )
        .unwrap()
    else {
        panic!("expected a session")
    };
    let first = wait_for(&core, session.id, "the structured result", |detail| {
        !detail.summary.session.state.is_active()
    });
    let result = first.task_result.unwrap();
    assert_eq!(result.status, TaskResultStatus::Valid, "{result:?}");
    assert_eq!(result.value, Some(serde_json::json!({"ok": true})));
    assert_eq!(
        result.turn_id.as_deref(),
        Some(first.turns[0].turn_id.as_str())
    );
    let mergetray_core::prompts::AgentTask::LocalReview { snapshot, .. } =
        session.task.as_ref().unwrap()
    else {
        panic!("expected a local task snapshot")
    };
    assert_eq!(snapshot.definition.result_schema.as_ref(), Some(&schema));
    follow_up(&core, session.id, "Reply with exactly: ordinary follow-up");
    let second = wait_for(&core, session.id, "the ordinary follow-up", |detail| {
        !detail.summary.session.state.is_active() && detail.turns.len() == 2
    });
    assert_eq!(second.summary.session.state, SessionState::Idle);
    assert_eq!(
        second.summary.last_message.as_deref(),
        Some("ordinary follow-up")
    );
    assert_eq!(second.task_result, Some(result));
    core.shutdown();
}
