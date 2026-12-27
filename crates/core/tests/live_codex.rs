//! Live checks against the real `codex app-server`. They use the signed-in
//! Codex account (a small turn each), so they only run on request:
//! `cargo test -p mergetray-core --test live_codex -- --ignored`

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

use mergetray_core::review_comments::CommentSide;
use mergetray_core::runtime::Runtime;
use mergetray_core::workflows::attached::{StreamRun, StreamRunState};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use std::sync::Arc;
use std::time::{Duration, Instant};

use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::ids::StreamId;
use mergetray_core::sessions::{SessionItem, SessionState};
use mergetray_core::time::SystemClock;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{Core, CoreDeps};

use live_support::{NoGitHub, git, make_clone};

/// A core using the real tools (so the real Codex), a registered clone, and a stream.
fn setup(root: &Path) -> (Core, StreamId) {
    let clone = make_clone(root);
    let deps = CoreDeps {
        github: Arc::new(NoGitHub),
        signals: Some(mergetray_core::signals::AgentSignals {
            socket: root.join("signals.control.sock"),
            forwarder: env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
            hook: Vec::new(),
        }),
        clock: Arc::new(SystemClock),
        ..CoreDeps::system(ToolPaths::resolve(), root.join("worktrees"))
    };
    assert!(
        deps.tools.codex.is_some(),
        "codex not found on the login shell PATH"
    );
    let core = Core::open(&root.join("db.sqlite"), deps).unwrap();
    let repository = match core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: clone.to_str().unwrap().to_owned(),
            },
        )
        .unwrap()
    {
        ActionOutcome::RepositoryRegistered { repository } => repository,
        other => unreachable_outcome(&other),
    };
    let stream = match core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Live Codex check".to_owned(),
                intent: "Verify Codex can commit in a MergeTray worktree.".to_owned(),
                repository_id: Some(repository.id),
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => unreachable_outcome(&other),
    };
    (core, stream.id)
}

fn unreachable_outcome<T>(outcome: &ActionOutcome) -> T {
    panic!("unexpected outcome {outcome:?}")
}

#[test]
#[ignore = "uses real Codex command discovery and file search; no model turn"]
fn codex_composer_catalogs_use_the_working_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let skill = root.join("clone/.agents/skills/mergetray-check");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: mergetray-check\ndescription: Verify composer discovery.\n---\nCheck the composer.\n",
    )
    .unwrap();
    let provider = mergetray_core::sessions::SessionProvider::Codex;
    let commands = core.prompt_commands(stream_id, provider).unwrap();
    assert!(
        commands
            .iter()
            .any(|command| command.invocation == "$mergetray-check")
    );
    let files = core
        .search_prompt_files(stream_id, provider, "SKILL.md")
        .unwrap();
    assert!(
        files
            .iter()
            .any(|file| file.path == skill.join("SKILL.md").to_str().unwrap())
    );
    assert!(core.stream_detail(stream_id).unwrap().sessions.is_empty());
}

#[test]
#[ignore = "uses the real Codex and a model turn"]
fn codex_can_commit_inside_a_mergetray_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);

    let session = match core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                provider: mergetray_core::sessions::SessionProvider::Codex,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                stream_id,
                prompt: "Run exactly this shell command and nothing else: \
                         git commit --allow-empty -m 'mergetray live check'. Then reply with the single word DONE."
                    .to_owned(),
                spoken: false,
                files: Vec::new(),
            model: None,
                effort: None,
            },
        )
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => session,
        other => unreachable_outcome(&other),
    };

    let deadline = Instant::now() + Duration::from_secs(240);
    let detail = loop {
        let detail = core.session_detail(session.id).unwrap();
        let state = detail.summary.session.state;
        assert_ne!(
            state,
            SessionState::WaitingForApproval,
            "Codex asked for approval, so the sandbox blocked the commit: {:?}",
            detail.approvals
        );
        if !state.is_active() {
            break detail;
        }
        assert!(Instant::now() < deadline, "timed out; last state {state}");
        std::thread::sleep(Duration::from_millis(500));
    };
    let transcript: Vec<_> = detail.items.iter().map(|record| &record.item).collect();
    assert_eq!(
        detail.summary.session.state,
        SessionState::Idle,
        "{:?}\n{transcript:#?}",
        detail.summary.session.state_detail
    );
    assert!(
        transcript
            .iter()
            .any(|item| matches!(item, SessionItem::Command { .. })),
        "{transcript:#?}"
    );

    let environment = core
        .stream_detail(stream_id)
        .unwrap()
        .environment
        .unwrap()
        .environment;
    let subject = git(Path::new(&environment.path), &["log", "-1", "--format=%s"]);
    assert_eq!(subject, "mergetray live check", "{transcript:#?}");
    core.shutdown();
}

#[test]
#[ignore = "uses the real Codex and a model turn"]
fn codex_asks_before_running_gh_because_its_sandbox_has_no_network() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let session = match core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                provider: mergetray_core::sessions::SessionProvider::Codex,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                stream_id,
                prompt: "Use the gh CLI to find the login of the authenticated GitHub user, then reply with it."
                    .to_owned(),
                spoken: false,
                files: Vec::new(),
            model: None,
                effort: None,
            },
        )
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => session,
        other => unreachable_outcome(&other),
    };

    let deadline = Instant::now() + Duration::from_secs(240);
    let detail = loop {
        let detail = core.session_detail(session.id).unwrap();
        let state = detail.summary.session.state;
        if state == SessionState::WaitingForApproval || !state.is_active() {
            break detail;
        }
        assert!(Instant::now() < deadline, "timed out; last state {state}");
        std::thread::sleep(Duration::from_millis(500));
    };
    let transcript: Vec<_> = detail.items.iter().map(|record| &record.item).collect();
    assert_eq!(
        detail.summary.session.state,
        SessionState::WaitingForApproval,
        "Codex didn't ask before using gh:\n{transcript:#?}"
    );
    let approval = detail
        .approvals
        .iter()
        .find(|approval| approval.request.command.is_some())
        .unwrap();
    let command = approval.request.command.clone().unwrap_or_default();
    assert!(command.contains("gh"), "asked to run {command:?}");

    // Decline, so nothing runs; the check is only that Codex asked.
    let _declined = core
        .dispatch(
            Actor::Human,
            Action::ResolveApproval {
                approval_id: approval.id,
                decision: mergetray_core::sessions::ApprovalDecision::Decline,
            },
        )
        .unwrap();
    core.shutdown();
}

/// Two bounded read turns with a database reopen between them. The caller
/// selects an existing authorized HTTP reader; discovery never grants access.
#[test]
#[ignore = "uses real Codex start/resume and an explicitly selected existing HTTP reader"]
fn observation_start_and_resume_keep_the_same_policy() {
    use mergetray_core::sessions::ExecutionPolicy;
    let selected = std::env::var("MERGETRAY_OBSERVATION_READER").unwrap();
    let prompt = std::env::var("MERGETRAY_OBSERVATION_PROMPT").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, stream_id) = setup(&root);
    let tool = core
        .observation_tools()
        .unwrap()
        .into_iter()
        .find(|tool| format!("{}/{}", tool.server, tool.name) == selected)
        .unwrap_or_else(|| {
            panic!("The selected supported reader was not discovered; no observation turn ran.")
        });
    let policy = ExecutionPolicy::Observation { tools: vec![tool] };
    let session = match core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                provider: mergetray_core::sessions::SessionProvider::Codex,
                stream_id,
                execution_policy: policy.clone(),
                prompt: prompt.clone(),
                spoken: false,
                files: vec![],
                model: None,
                effort: Some("low".to_owned()),
            },
        )
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => unreachable_outcome(&other),
    };
    assert_live_read(&core, session.id, &policy, 1);
    let _ended = core
        .dispatch(
            Actor::Human,
            Action::EndSession {
                session_id: session.id,
            },
        )
        .unwrap();
    core.shutdown();
    drop(core);
    let core = Core::open(
        &root.join("db.sqlite"),
        CoreDeps {
            github: Arc::new(NoGitHub),
            clock: Arc::new(SystemClock),
            ..CoreDeps::system(ToolPaths::resolve(), root.join("worktrees"))
        },
    )
    .unwrap();
    assert_eq!(
        core.session_detail(session.id)
            .unwrap()
            .summary
            .session
            .execution_policy,
        policy
    );
    let _resumed = core
        .dispatch(
            Actor::Human,
            Action::SendFollowUp {
                approval_level: None,
                session_id: session.id,
                text: prompt,
                spoken: false,
                files: vec![],
                model: None,
                effort: None,
            },
        )
        .unwrap();
    assert_live_read(&core, session.id, &policy, 2);
    assert!(
        core.session_detail(session.id)
            .unwrap()
            .summary
            .session
            .ended_at
            .is_none()
    );
    assert!(
        core.session_detail(session.id)
            .unwrap()
            .items
            .iter()
            .all(|record| !matches!(
                record.item,
                SessionItem::Command { .. } | SessionItem::FileChange { .. }
            ))
    );
    core.shutdown();
}

fn assert_live_read(
    core: &Core,
    session_id: mergetray_core::ids::SessionId,
    policy: &mergetray_core::sessions::ExecutionPolicy,
    reads: usize,
) {
    let mergetray_core::sessions::ExecutionPolicy::Observation { tools } = policy else {
        panic!("observation policy required");
    };
    let tool = tools.first().unwrap();
    let expected_tool = format!("{}.{}", tool.server, tool.name);
    let deadline = Instant::now() + Duration::from_secs(240);
    let detail = loop {
        let detail = core.session_detail(session_id).unwrap();
        if !detail.summary.session.state.is_active() {
            break detail;
        }
        assert_ne!(
            detail.summary.session.state,
            SessionState::WaitingForApproval,
            "Observation unexpectedly requested approval"
        );
        assert!(Instant::now() < deadline, "Observation read timed out");
        std::thread::sleep(Duration::from_millis(500));
    };
    assert_eq!(
        detail.summary.session.state,
        SessionState::Idle,
        "{:?}",
        detail.summary.session.state_detail
    );
    assert_eq!(&detail.summary.session.execution_policy, policy);
    assert!(
        detail
            .items
            .iter()
            .filter(|item| matches!(
                item.item,
                SessionItem::ToolCall {
                    status: mergetray_core::sessions::ItemStatus::Completed,
                    ref name,
                    ..
                } if *name == expected_tool
            ))
            .count()
            >= reads,
        "No completed reader invocation"
    );
    let last = detail
        .items
        .iter()
        .rev()
        .find_map(|item| match &item.item {
            SessionItem::AgentMessage {
                text,
                final_answer: true,
            } => Some(text),
            _ => None,
        })
        .unwrap();
    assert!(
        last.contains("READ_OK"),
        "The reader did not establish access: {last}"
    );
}

/// The app's own runtime, with a stream building with Semi-automatic.
fn start_semi_automatic(root: &Path) -> (Runtime, StreamId) {
    let clone = make_clone(root);
    let deps = CoreDeps {
        github: Arc::new(NoGitHub),
        signals: Some(mergetray_core::signals::AgentSignals {
            socket: root.join("signals.sock"),
            forwarder: env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
            hook: Vec::new(),
        }),
        clock: Arc::new(SystemClock),
        ..CoreDeps::system(ToolPaths::resolve(), root.join("worktrees"))
    };
    let runtime = Runtime::start(&root.join("signals.sqlite"), deps, 0).unwrap();
    let core = Arc::clone(runtime.core());
    let act = |action| core.dispatch(Actor::Human, action).unwrap();
    let repository = match act(Action::RegisterRepository {
        path: clone.to_str().unwrap().to_owned(),
    }) {
        ActionOutcome::RepositoryRegistered { repository } => repository,
        other => unreachable_outcome(&other),
    };
    let stream = match act(Action::CreateStream {
        title: "Add a discount function".to_owned(),
        intent: "Add discount.js, exporting applyDiscount(cents, percent). It returns the \
                 price in whole cents, rounded to the nearest cent, and throws a RangeError \
                 unless cents is a whole number of at least 0 and percent is from 0 to 100. \
                 Add nothing else."
            .to_owned(),
        repository_id: Some(repository.id),
        parent_id: None,
        source: None,
        local_checkout: false,
        kind: Some(mergetray_core::domain::StreamKind::Delivery),
    }) {
        ActionOutcome::StreamCreated { stream } => stream.id,
        other => unreachable_outcome(&other),
    };
    let choices = core
        .stream_detail(stream)
        .unwrap()
        .attached_workflow
        .choices;
    let semi = choices
        .iter()
        .find(|choice| choice.name == "Semi-automatic")
        .unwrap();
    let _attached = act(Action::AttachWorkflow {
        stream_id: stream,
        workflow_id: semi.workflow_id,
    });
    let _built = act(Action::StartStreamWork {
        approval_level: None,
        stream_id: stream,
        provider: mergetray_core::sessions::SessionProvider::Codex,
        rows: 24,
        cols: 80,
        model: None,
        effort: None,
    });
    (runtime, stream)
}

fn worktree(core: &Core, stream: StreamId) -> PathBuf {
    let environment = core.stream_detail(stream).unwrap().environment.unwrap();
    PathBuf::from(environment.environment.path)
}

/// A person's comment, so there's always something to fix.
fn ask_for_a_comment(core: &Core, stream: StreamId) {
    let text = std::fs::read_to_string(worktree(core, stream).join("discount.js")).unwrap();
    let (index, line_text) = text
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("applyDiscount"))
        .unwrap();
    let _comment = core
        .dispatch(
            Actor::Human,
            Action::AddReviewComment {
                stream_id: stream,
                path: "discount.js".to_owned(),
                side: CommentSide::New,
                line: u32::try_from(index).unwrap() + 1,
                line_text: line_text.to_owned(),
                body: "Add this exact comment on its own line just above this function: \
                       // Returns whole cents."
                    .to_owned(),
            },
        )
        .unwrap();
}

/// Waits for the workflow to need a person, leaving a comment during its
/// first review. No agent may ask for anything on the way.
fn run_until_it_needs_a_person(core: &Core, stream: StreamId) -> StreamRun {
    let deadline = Instant::now() + Duration::from_mins(25);
    let mut commented = false;
    loop {
        let detail = core.stream_detail(stream).unwrap();
        let run = detail.attached_workflow.run.unwrap();
        if run.state() == StreamRunState::NeedsYou {
            return run;
        }
        if run.cursor.as_deref() == Some("review")
            && run.state() == StreamRunState::Running
            && !commented
        {
            ask_for_a_comment(core, stream);
            commented = true;
        }
        for summary in detail.sessions {
            let session = summary.session;
            assert!(
                !matches!(
                    session.state,
                    SessionState::WaitingForApproval | SessionState::WaitingForInput
                ),
                "asked for something: {:?}",
                core.session_detail(session.id).unwrap().approvals
            );
        }
        assert!(Instant::now() < deadline, "timed out at {:?}", run.cursor);
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The whole of Semi-automatic, up to opening a pull request.
#[test]
#[ignore = "uses the real Codex and several model turns"]
fn semi_automatic_builds_reviews_fixes_and_waits_for_a_person() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (mut runtime, stream) = start_semi_automatic(&root);
    let core = Arc::clone(runtime.core());
    let run = run_until_it_needs_a_person(&core, stream);

    let steps: Vec<_> = run
        .steps
        .iter()
        .map(|step| (step.node_id.as_str(), step.status, step.detail.as_deref()))
        .collect();
    assert_eq!(
        run.cursor.as_deref(),
        Some("open-pr"),
        "{:?}\n{steps:#?}",
        run.detail()
    );
    assert!(steps.iter().any(|(node, ..)| *node == "fix"), "{steps:#?}");
    let mut agents = HashSet::new();
    for step in &run.steps {
        let Some(session_id) = step.session_id else {
            continue;
        };
        assert!(agents.insert(session_id), "a session was used twice");
        let session = core.session_detail(session_id).unwrap().summary.session;
        if step.automatic {
            assert_eq!(
                session.execution_policy,
                mergetray_core::sessions::ExecutionPolicy::WorktreeOnly
            );
        }
    }

    let worktree = worktree(&core, stream);
    let written = std::fs::read_to_string(worktree.join("discount.js")).unwrap();
    assert!(written.contains("// Returns whole cents."), "{written}");
    assert_eq!(git(&worktree, &["rev-list", "--count", "HEAD"]), "1");
    runtime.shutdown();
}
