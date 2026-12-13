//! Stream previews: the repository's web dev server, run in the stream's
//! worktree and shown in the Design tab.

use mergetray_core::actions::RepositoryCommand;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::previews::StreamPreview;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, Session, SessionProvider, SessionState,
};
use serde_json::json;

use super::external_actions::{body, tool};

use super::*;

impl Harness {
    fn set_preview_command(&self, repository_id: RepositoryId, preview_command: &str) {
        self.set_preview_commands(repository_id, preview_command, "");
    }

    fn set_preview_commands(
        &self,
        repository_id: RepositoryId,
        preview_command: &str,
        teardown: &str,
    ) {
        let _saved = self
            .dispatch(Action::SetRepositoryCommands {
                repository_id,
                launch_command: String::new(),
                checks_command: String::new(),
                preview_command: preview_command.to_owned(),
                preview_teardown_command: teardown.to_owned(),
                preview_url: String::new(),
            })
            .unwrap();
    }

    fn preview(&self, stream_id: StreamId) -> StreamPreview {
        self.core.stream_preview(stream_id).unwrap()
    }

    fn logged_kinds(&self) -> Vec<String> {
        self.core
            .action_log(50)
            .unwrap()
            .into_iter()
            .map(|record| record.kind)
            .collect()
    }
}

/// Vite colors part of its address, so the escapes land inside the URL.
const VITE_LIKE: &str =
    r"printf '  Local:   http://localhost:\033[1m4321\033[22m/\n'; exec sleep 30";

#[test]
fn preview_ownership_survives_exit_and_restart_and_keeps_each_streams_cleanup() {
    let mut h = harness();
    let database = h.worktrees.path().join("preview.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("widgets");
    let first = h.create("First", Some(fixture.repository), None);
    let second = h.create("Second", Some(fixture.repository), None);
    let prefix = h.worktrees.path().join("resource-");
    let log = h.worktrees.path().join("cleanup.log");
    let start = format!("touch '{}'$MERGETRAY_STREAM_ID", prefix.display());
    let teardown = format!(
        "printf '%s\\n' \"$PWD:$MERGETRAY_BRANCH:$MERGETRAY_STREAM_ID\" >> '{}'; rm '{}'$MERGETRAY_STREAM_ID",
        log.display(),
        prefix.display()
    );
    h.set_preview_commands(fixture.repository, &start, &teardown);
    let mut environments = Vec::new();
    for stream in [first, second] {
        let _started = h
            .dispatch(Action::RunRepositoryCommand {
                stream_id: stream,
                command: RepositoryCommand::Preview,
                rows: 24,
                cols: 100,
            })
            .unwrap();
        wait_until("the preview launcher to exit", || {
            h.detail(stream)
                .terminals
                .iter()
                .all(|t| t.session.ended_at.is_some())
        });
        environments.push(h.detail(stream).environment.unwrap().environment);
    }
    // Existing previews own their saved cleanup, even if repository settings change.
    h.set_preview_commands(fixture.repository, &start, "exit 99");
    tasks::reopen(&mut h, &database);
    for stream in [first, second] {
        assert!(matches!(
            h.preview(stream),
            StreamPreview::CleanupRequired { .. }
        ));
    }
    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: first,
            teardown_command: None,
        })
        .unwrap();
    assert!(!PathBuf::from(format!("{}{first}", prefix.display())).exists());
    assert!(PathBuf::from(format!("{}{second}", prefix.display())).exists());
    let _archived = h
        .dispatch(Action::SetAttention {
            stream_id: second,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert!(!PathBuf::from(format!("{}{second}", prefix.display())).exists());
    let output = std::fs::read_to_string(&log).unwrap();
    for (stream, environment) in [first, second].into_iter().zip(environments) {
        assert!(
            output.contains(&format!(
                "{}:{}:{stream}",
                environment.path, environment.branch
            )),
            "{output}"
        );
    }
    let _again = h
        .dispatch(Action::StopPreview {
            stream_id: first,
            teardown_command: None,
        })
        .unwrap();
    let unused = h.create("Unused", Some(fixture.repository), None);
    let _unused = h
        .dispatch(Action::SetAttention {
            stream_id: unused,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), output);
    assert!(h.logged_kinds().contains(&"retire_environment".to_owned()));
}

#[test]
fn failed_preview_cleanup_blocks_archival_and_restart_until_retried() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Preview", Some(fixture.repository), None);
    let blocker = h.worktrees.path().join("block-cleanup");
    std::fs::write(&blocker, "blocked").unwrap();
    h.set_preview_commands(
        fixture.repository,
        VITE_LIKE,
        &format!(
            "if test -f '{}'; then echo cleanup-broke >&2; exit 7; fi",
            blocker.display()
        ),
    );
    let start = Action::RunRepositoryCommand {
        stream_id: stream,
        command: RepositoryCommand::Preview,
        rows: 24,
        cols: 100,
    };
    let _started = h.dispatch(start.clone()).unwrap();
    let path = h.detail(stream).environment.unwrap().environment.path;
    let archive = Action::SetAttention {
        stream_id: stream,
        change: AttentionChange::Done,
    };
    assert!(
        h.dispatch(archive.clone())
            .unwrap_err()
            .to_string()
            .contains("cleanup-broke")
    );
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Active);
    assert!(Path::new(&path).exists());
    assert!(
        matches!(h.preview(stream), StreamPreview::CleanupRequired { detail, .. } if detail.contains("cleanup-broke"))
    );
    assert!(h.dispatch(start).is_err());
    assert!(
        h.dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .is_err()
    );
    assert!(
        h.dispatch(Action::RecreateEnvironment { stream_id: stream })
            .is_err()
    );
    assert!(
        h.dispatch(Action::StopPreview {
            stream_id: stream,
            teardown_command: None
        })
        .is_err()
    );
    let failed = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(failed.kind, "stop_preview");
    assert_eq!(failed.status, ActionStatus::Failed);
    // Correcting a broken saved command must not require editing the database.
    let _retried = h
        .dispatch(Action::StopPreview {
            stream_id: stream,
            teardown_command: Some("true".to_owned()),
        })
        .unwrap();
    let stopped = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(stopped.status, ActionStatus::Succeeded);
    assert!(matches!(h.preview(stream), StreamPreview::Stopped { .. }));
    let _archived = h.dispatch(archive).unwrap();
    assert!(!Path::new(&path).exists());
}

#[test]
fn an_agent_resolving_its_stream_stops_the_preview() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Preview", Some(fixture.repository), None);
    h.set_preview_command(fixture.repository, VITE_LIKE);
    let (coding, _) = h.start_session(stream, "reply ready").unwrap();
    let outcome = h
        .dispatch(Action::RunRepositoryCommand {
            stream_id: stream,
            command: RepositoryCommand::Preview,
            rows: 24,
            cols: 100,
        })
        .unwrap();
    let ActionOutcome::TerminalOpened { terminal, .. } = outcome else {
        panic!("expected a terminal");
    };
    let params = sessions::thread_start_params(&coding);
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: coding.id
                },
                Action::StopPreview {
                    stream_id: stream,
                    teardown_command: Some("echo bypass".to_owned()),
                }
            )
            .is_err()
    );
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let _idle = h.wait_for_state(coding.id, SessionState::Idle);

    let resolved = body(&tool(&socket, token, "resolve_stream", &json!({})));
    assert_eq!(resolved["resolved"], true, "{resolved}");
    assert_eq!(
        h.preview(stream),
        StreamPreview::Stopped {
            terminal_id: Some(terminal.id)
        }
    );
    let close = h
        .core
        .action_log(20)
        .unwrap()
        .into_iter()
        .find(|record| record.kind == "set_attention")
        .unwrap();
    assert_eq!(close.actor, ActorKind::Agent);
    assert_eq!(close.actor_session_id, Some(coding.id));
    assert_eq!(close.status, ActionStatus::Succeeded);
}

/// A registered clone whose default branch looks like a web project.
fn web_project(h: &Harness) -> CloneFixture {
    let fixture = h.register_clone("widgets");
    std::fs::write(fixture.seed.join("package.json"), "{}\n").unwrap();
    git(&fixture.seed, &["add", "package.json"]);
    let _sha = commit(&fixture.seed, "Add package.json");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    fixture
}

/// A setup session a person started from the Design tab, and its MCP token.
fn set_up(h: &Harness, stream: StreamId) -> (Session, String) {
    let outcome = h
        .dispatch(Action::SetUpPreview {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session: setup, .. } = outcome else {
        panic!("expected a setup session");
    };
    let params = sessions::thread_start_params(&setup);
    let token = external_actions::read_thread_token(&params);
    (*setup, token)
}

/// Opens a hanging follow-up turn on `setup` and returns its resumed MCP token.
fn hang_setup_and_token(h: &Harness, setup: &Session) -> String {
    let _idle = h.wait_for_state(setup.id, SessionState::Idle);
    let _turn = h
        .dispatch(Action::SendFollowUp {
            session_id: setup.id,
            text: "hang".to_owned(),
            files: Vec::new(),
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap();
    let resumed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            fake_state_dir("mergetray-fake-codex")
                .join(format!("{}.resume.json", setup.provider_thread_id)),
        )
        .unwrap(),
    )
    .unwrap();
    external_actions::read_thread_token(&resumed)
}

#[test]
fn setting_up_the_preview_requires_human_approval_showing_commands_before_saving() {
    let h = harness();
    let fixture = web_project(&h);
    let stream = h.create("Preview", Some(fixture.repository), None);
    let (coding, _) = h.start_session(stream, "reply ready").unwrap();
    let _idle = h.wait_for_state(coding.id, SessionState::Idle);
    let (setup, _initial_token) = set_up(&h, stream);
    let prompt = sessions::first_turn_params(&setup)["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(prompt.contains("save_preview_command"), "{prompt}");
    assert!(h.logged_kinds().contains(&"set_up_preview".to_owned()));

    let token = hang_setup_and_token(&h, &setup);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let teardown = "docker compose -p \"mt-$MERGETRAY_STREAM_ID\" down";
    let args = json!({
        "command": VITE_LIKE,
        "unavailableReason": null,
        "teardownCommand": teardown
    });
    let proposed = body(&tool(&socket, &token, "save_preview_command", &args));
    assert_eq!(proposed["status"], "approval_required", "{proposed}");
    assert_eq!(proposed["saved"], false, "{proposed}");
    assert_eq!(proposed["running"], false, "{proposed}");
    let approval_id: mergetray_core::ids::ApprovalId =
        serde_json::from_value(proposed["approvalId"].clone()).unwrap();

    // Nothing is persisted or started before explicit human approval.
    let repository = &h.core.list_repositories().unwrap()[0].repository;
    assert!(repository.preview_command.is_empty());
    assert!(repository.preview_teardown_command.is_empty());
    assert!(
        !h.logged_kinds()
            .contains(&"run_repository_command".to_owned())
    );
    let pending = h
        .session(setup.id)
        .approvals
        .into_iter()
        .find(|approval| approval.id == approval_id)
        .unwrap();
    assert_eq!(pending.kind, ApprovalKind::WorkflowChange);
    assert_eq!(pending.status, ApprovalStatus::Pending);
    let shown = pending.request.command.as_deref().unwrap_or_default();
    assert!(shown.contains(VITE_LIKE), "{shown}");
    assert!(shown.contains(teardown), "{shown}");

    // Declining leaves repository commands untouched.
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    assert!(
        h.core.list_repositories().unwrap()[0]
            .repository
            .preview_command
            .is_empty()
    );

    // Proposing again and approving persists both commands without auto-starting the preview.
    let proposed_again = body(&tool(&socket, &token, "save_preview_command", &args));
    let approved_id: mergetray_core::ids::ApprovalId =
        serde_json::from_value(proposed_again["approvalId"].clone()).unwrap();
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approved_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    assert_eq!(
        h.preview(stream),
        StreamPreview::Stopped { terminal_id: None }
    );
    assert!(
        !h.logged_kinds()
            .contains(&"run_repository_command".to_owned())
    );
    let repository = &h.core.list_repositories().unwrap()[0].repository;
    assert_eq!(repository.preview_command, VITE_LIKE);
    assert_eq!(repository.preview_teardown_command, teardown);

    // Other sessions can't change the command that every stream runs.
    let coding_token = external_actions::read_thread_token(&sessions::thread_start_params(&coding));
    let denied = tool(
        &socket,
        &coding_token,
        "save_preview_command",
        &json!({"command": "echo hijacked"}),
    );
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(
        h.core.list_repositories().unwrap()[0]
            .repository
            .preview_command,
        VITE_LIKE
    );
}

#[test]
fn set_up_preview_does_not_inherit_global_full_access_default() {
    use mergetray_core::sessions::ApprovalLevel;
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    let fixture = web_project(&h);
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let stream = h.create("Preview", Some(fixture.repository), None);

    // Global Full Access default for Codex must not be inherited by preview setup.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap();
    let (setup, _) = set_up(&h, stream);
    assert_eq!(setup.approval_level, Some(ApprovalLevel::CodexAuto));
    assert_ne!(
        sessions::thread_start_params(&setup)["sandbox"],
        "danger-full-access"
    );
    let _idle = h.wait_for_state(setup.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: setup.id,
        })
        .unwrap();

    // Global Full Access default for Antigravity must not be inherited either.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let ActionOutcome::SessionStarted {
        session: agy_setup, ..
    } = h
        .dispatch(Action::SetUpPreview {
            stream_id: stream,
            provider: Some(SessionProvider::Antigravity),
        })
        .unwrap()
    else {
        panic!("expected Antigravity preview setup session");
    };
    assert_eq!(
        agy_setup.approval_level,
        Some(ApprovalLevel::AntigravityAuto)
    );
    let _failed = h.wait_for_state(agy_setup.id, SessionState::Failed);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: agy_setup.id,
        })
        .unwrap();

    // A stricter non-full-access default (like CodexAsk) is preserved.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexAsk),
            },
        })
        .unwrap();
    let (ask_setup, _) = set_up(&h, stream);
    assert_eq!(ask_setup.approval_level, Some(ApprovalLevel::CodexAsk));
}
