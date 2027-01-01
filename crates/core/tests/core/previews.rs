//! Stream previews: the repository's web dev server, run in the stream's
//! worktree and shown in the Design tab.

use mergetray_core::actions::RepositoryCommand;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::ServerId;
use mergetray_core::previews::{
    PreviewSetupState, RepositoryServer, ServerSpec, ServerState, SetupSession, StreamPreviews,
};
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, Session, SessionProvider, SessionState,
};
use serde_json::json;

use super::external_actions::{body, tool};

use super::*;

impl Harness {
    /// Replaces the repository's servers with `servers` (name, command, teardown).
    fn set_servers(
        &self,
        repository_id: RepositoryId,
        servers: &[(&str, &str, &str)],
    ) -> Vec<RepositoryServer> {
        let _saved = self
            .dispatch(Action::SetRepositoryServers {
                repository_id,
                servers: servers
                    .iter()
                    .map(|(name, command, teardown)| ServerSpec {
                        id: None,
                        name: (*name).to_owned(),
                        command: (*command).to_owned(),
                        teardown_command: (*teardown).to_owned(),
                        url: String::new(),
                    })
                    .collect(),
            })
            .unwrap();
        self.servers(repository_id)
    }

    fn set_preview_commands(&self, repository_id: RepositoryId, command: &str, teardown: &str) {
        let _servers = self.set_servers(repository_id, &[("Preview", command, teardown)]);
    }

    fn set_preview_command(&self, repository_id: RepositoryId, command: &str) {
        self.set_preview_commands(repository_id, command, "");
    }

    fn servers(&self, repository_id: RepositoryId) -> Vec<RepositoryServer> {
        self.core
            .list_repositories()
            .unwrap()
            .into_iter()
            .find(|view| view.repository.id == repository_id)
            .unwrap()
            .servers
    }

    fn previews(&self, stream_id: StreamId) -> StreamPreviews {
        self.core.stream_previews(stream_id).unwrap()
    }

    /// The stream's only server's state.
    fn preview(&self, stream_id: StreamId) -> ServerState {
        let previews = self.previews(stream_id);
        assert_eq!(previews.servers.len(), 1, "{previews:?}");
        previews.servers.into_iter().next().unwrap().state
    }

    fn server_state(&self, stream_id: StreamId, server_id: ServerId) -> ServerState {
        self.previews(stream_id)
            .servers
            .into_iter()
            .find(|preview| preview.server.id == server_id)
            .unwrap()
            .state
    }

    fn start_server(&self, stream_id: StreamId, server_id: ServerId) -> ActionOutcome {
        self.dispatch(Action::StartPreview {
            stream_id,
            server_id,
            rows: 24,
            cols: 100,
        })
        .unwrap()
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
            ServerState::CleanupRequired { .. }
        ));
    }
    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: first,
            server_id: None,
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
            server_id: None,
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
        matches!(h.preview(stream), ServerState::CleanupRequired { detail, .. } if detail.contains("cleanup-broke"))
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
            server_id: None,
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
            server_id: None,
            teardown_command: Some("true".to_owned()),
        })
        .unwrap();
    let stopped = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(stopped.status, ActionStatus::Succeeded);
    assert!(matches!(h.preview(stream), ServerState::Stopped { .. }));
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
                    server_id: None,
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
        ServerState::Stopped {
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
            spoken: false,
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
    assert!(h.servers(fixture.repository).is_empty());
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
    assert!(h.servers(fixture.repository).is_empty());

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
        ServerState::Stopped { terminal_id: None }
    );
    assert!(
        !h.logged_kinds()
            .contains(&"run_repository_command".to_owned())
    );
    let servers = h.servers(fixture.repository);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].command, VITE_LIKE);
    assert_eq!(servers[0].teardown_command, teardown);

    // Other sessions can't change the command that every stream runs.
    let coding_token = external_actions::read_thread_token(&sessions::thread_start_params(&coding));
    let denied = tool(
        &socket,
        &coding_token,
        "save_preview_command",
        &json!({"command": "echo hijacked"}),
    );
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(h.servers(fixture.repository)[0].command, VITE_LIKE);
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

/// Prints an address naming the server it runs as, then keeps serving.
fn named_server(port: u16) -> String {
    format!(
        "printf 'MERGETRAY_PREVIEW_URL=http://localhost:{port}/%s\\n' \"$MERGETRAY_SERVER\"; exec sleep 30"
    )
}

fn wait_for_url(h: &Harness, stream: StreamId, server: ServerId) -> String {
    let mut url = String::new();
    wait_until("the server to print its address", || {
        if let ServerState::Running {
            target: mergetray_core::previews::PreviewTarget::Url { url: printed },
            ..
        } = h.server_state(stream, server)
        {
            url = printed;
            true
        } else {
            false
        }
    });
    url
}

#[test]
fn servers_run_side_by_side_and_stop_one_at_a_time() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Two servers", Some(fixture.repository), None);
    let servers = h.set_servers(
        fixture.repository,
        &[
            ("Web", &named_server(4101), ""),
            ("Docs", &named_server(4102), ""),
        ],
    );
    let [web, docs] = [servers[0].id, servers[1].id];
    assert_eq!(servers[0].name, "Web");
    let previews = h.previews(stream);
    assert_eq!(
        previews.setup,
        PreviewSetupState::Ready {
            rediscovering: None
        }
    );
    assert!(
        previews
            .servers
            .iter()
            .all(|preview| matches!(preview.state, ServerState::Stopped { terminal_id: None }))
    );

    let _web = h.start_server(stream, web);
    let _docs = h.start_server(stream, docs);
    assert_eq!(wait_for_url(&h, stream, web), "http://localhost:4101/Web");
    assert_eq!(wait_for_url(&h, stream, docs), "http://localhost:4102/Docs");

    // The same server can't run twice in one stream.
    assert!(
        h.dispatch(Action::StartPreview {
            stream_id: stream,
            server_id: web,
            rows: 24,
            cols: 100,
        })
        .is_err()
    );

    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: stream,
            server_id: Some(web),
            teardown_command: None,
        })
        .unwrap();
    assert!(matches!(
        h.server_state(stream, web),
        ServerState::Stopped {
            terminal_id: Some(_)
        }
    ));
    assert!(matches!(
        h.server_state(stream, docs),
        ServerState::Running { .. }
    ));

    // Any running server keeps the worktree.
    assert!(
        h.dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .is_err()
    );

    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert!(matches!(
        h.server_state(stream, docs),
        ServerState::Stopped { .. }
    ));
}

#[test]
fn a_failed_teardown_leaves_only_that_server_needing_cleanup() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Two servers", Some(fixture.repository), None);
    let servers = h.set_servers(
        fixture.repository,
        &[
            ("Web app", &named_server(4201), "echo web-broke >&2; exit 3"),
            ("Docs", &named_server(4202), "true"),
        ],
    );
    let [web, docs] = [servers[0].id, servers[1].id];
    let _web = h.start_server(stream, web);
    let _docs = h.start_server(stream, docs);
    let _url = wait_for_url(&h, stream, docs);
    let done = h.dispatch(Action::SetAttention {
        stream_id: stream,
        change: AttentionChange::Done,
    });
    assert!(done.unwrap_err().to_string().contains("web-broke"));
    assert!(matches!(
        h.server_state(stream, web),
        ServerState::CleanupRequired { .. }
    ));
    assert!(matches!(
        h.server_state(stream, docs),
        ServerState::Stopped { .. }
    ));
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Active);
}

#[test]
fn saving_servers_keeps_ids_by_name_and_keeps_a_removed_running_one_until_stopped() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Edits", Some(fixture.repository), None);
    let first = h.set_servers(
        fixture.repository,
        &[
            ("Web app", &named_server(4301), ""),
            ("Docs", &named_server(4302), ""),
        ],
    );
    let _web = h.start_server(stream, first[0].id);
    let _url = wait_for_url(&h, stream, first[0].id);

    let second = h.set_servers(
        fixture.repository,
        &[("Docs", "exec sleep 30", ""), ("API", "exec sleep 30", "")],
    );
    assert_eq!(
        second.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Docs", "API"]
    );
    assert_eq!(second[0].id, first[1].id);
    assert_eq!(second[0].command, "exec sleep 30");

    // The running Web app is gone from the repository but this stream still owns it.
    let previews = h.previews(stream);
    let removed = previews
        .servers
        .iter()
        .find(|preview| preview.server.id == first[0].id)
        .unwrap();
    assert!(removed.archived);
    assert!(matches!(removed.state, ServerState::Running { .. }));
    assert!(
        h.dispatch(Action::StartPreview {
            stream_id: stream,
            server_id: first[0].id,
            rows: 24,
            cols: 100,
        })
        .is_err()
    );
    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: stream,
            server_id: Some(first[0].id),
            teardown_command: None,
        })
        .unwrap();
    assert!(
        h.previews(stream)
            .servers
            .iter()
            .all(|preview| preview.server.id != first[0].id)
    );

    // Names must be unique and commands present.
    for bad in [
        vec![("A", "true", ""), ("A", "true", "")],
        vec![("A", "", "")],
        vec![("", "true", "")],
    ] {
        let refused = h.dispatch(Action::SetRepositoryServers {
            repository_id: fixture.repository,
            servers: bad
                .into_iter()
                .map(|(name, command, teardown)| ServerSpec {
                    id: None,
                    name: name.to_owned(),
                    command: command.to_owned(),
                    teardown_command: teardown.to_owned(),
                    url: String::new(),
                })
                .collect(),
        });
        assert!(refused.is_err());
    }
}

#[test]
fn setup_can_save_several_servers_after_approval() {
    let h = harness();
    let fixture = web_project(&h);
    let stream = h.create("Discover", Some(fixture.repository), None);
    let (setup, _initial_token) = set_up(&h, stream);
    assert!(matches!(
        h.previews(stream).setup,
        PreviewSetupState::SettingUp { .. }
    ));
    let token = hang_setup_and_token(&h, &setup);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let args = json!({
        "servers": [
            {"name": "Web app", "command": "pnpm dev:web"},
            {"name": "Docs", "command": "pnpm dev:docs", "teardownCommand": "true"}
        ]
    });
    let proposed = body(&tool(&socket, &token, "save_preview_command", &args));
    assert_eq!(proposed["status"], "approval_required", "{proposed}");
    let approval_id: mergetray_core::ids::ApprovalId =
        serde_json::from_value(proposed["approvalId"].clone()).unwrap();
    let pending = h
        .session(setup.id)
        .approvals
        .into_iter()
        .find(|approval| approval.id == approval_id)
        .unwrap();
    let shown = pending.request.command.as_deref().unwrap_or_default();
    for text in ["Web app", "pnpm dev:web", "Docs", "pnpm dev:docs"] {
        assert!(shown.contains(text), "{shown}");
    }
    assert!(h.servers(fixture.repository).is_empty());
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let servers = h.servers(fixture.repository);
    assert_eq!(
        servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Web app", "Docs"]
    );
    assert_eq!(servers[1].teardown_command, "true");
    // What setup saved counts, even while its session is still finishing.
    let previews = h.previews(stream);
    assert_eq!(
        previews.setup,
        PreviewSetupState::Ready {
            rediscovering: None
        }
    );
    assert_eq!(previews.servers.len(), 2);

    // Giving both forms, or neither, is refused, and so is a teardown that
    // goes with no command rather than being silently dropped.
    for bad in [
        json!({"command": "x", "servers": [{"name": "A", "command": "y"}]}),
        json!({}),
        json!({"servers": []}),
        json!({"servers": [{"name": "A", "command": "y"}], "teardownCommand": "down"}),
    ] {
        let refused = tool(&socket, &token, "save_preview_command", &bad);
        assert_eq!(refused["result"]["isError"], true, "{refused}");
    }
}

#[test]
fn rediscovering_servers_starts_setup_in_a_new_stream_listing_the_current_ones() {
    let h = harness();
    let fixture = web_project(&h);
    let _servers = h.set_servers(fixture.repository, &[("Web app", "pnpm dev:web", "")]);
    let ActionOutcome::SessionStarted {
        stream, session, ..
    } = h
        .dispatch(Action::RediscoverPreviewServers {
            repository_id: fixture.repository,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected a setup session");
    };
    assert_eq!(stream.repository_id, Some(fixture.repository));
    // The setup session does the work, so the stream isn't an Issue.
    assert_eq!(stream.kind, mergetray_core::domain::StreamKind::Delivery);
    assert!(
        stream.title.starts_with("Discover servers"),
        "{}",
        stream.title
    );
    let prompt = sessions::first_turn_params(&session)["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(prompt.contains("Web app"), "{prompt}");
    assert!(prompt.contains("pnpm dev:web"), "{prompt}");
    assert!(matches!(
        h.previews(stream.id).setup,
        PreviewSetupState::Ready {
            rediscovering: Some(_)
        }
    ));
    let again = h.dispatch(Action::RediscoverPreviewServers {
        repository_id: fixture.repository,
        provider: Some(SessionProvider::Codex),
    });
    assert!(again.is_err());
    assert!(
        h.logged_kinds()
            .contains(&"rediscover_preview_servers".to_owned())
    );
}

#[test]
fn saved_servers_keep_starting_while_rediscovery_works() {
    let h = harness();
    let fixture = web_project(&h);
    let servers = h.set_servers(fixture.repository, &[("Web app", &named_server(4601), "")]);
    let other = h.create("Other", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted {
        stream, session, ..
    } = h
        .dispatch(Action::RediscoverPreviewServers {
            repository_id: fixture.repository,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected a setup session");
    };
    // Keeps the setup agent working for the rest of the test.
    let _token = hang_setup_and_token(&h, &session);
    let working = Some(SetupSession {
        session_id: session.id,
        stream_id: stream.id,
    });
    for shown in [other, stream.id] {
        let previews = h.previews(shown);
        assert_eq!(
            previews.setup,
            PreviewSetupState::Ready {
                rediscovering: working
            }
        );
        assert_eq!(previews.servers.len(), 1);
    }
    let _started = h.start_server(other, servers[0].id);
    let url = wait_for_url(&h, other, servers[0].id);
    assert!(url.starts_with("http://localhost:4601/"), "{url}");
    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: other,
            server_id: Some(servers[0].id),
            teardown_command: None,
        })
        .unwrap();
}

#[test]
fn archiving_stops_the_setup_agent_and_its_servers_but_not_another_streams_preview() {
    let h = harness();
    let fixture = web_project(&h);
    let servers = h.set_servers(fixture.repository, &[("Web app", &named_server(4611), "")]);
    let other = h.create("Other", Some(fixture.repository), None);
    let _started = h.start_server(other, servers[0].id);
    let _url = wait_for_url(&h, other, servers[0].id);
    let ActionOutcome::SessionStarted {
        stream, session, ..
    } = h
        .dispatch(Action::RediscoverPreviewServers {
            repository_id: fixture.repository,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected a setup session");
    };
    let _token = hang_setup_and_token(&h, &session);
    let _setup_server = h.start_server(stream.id, servers[0].id);

    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream.id,
            change: AttentionChange::Done,
        })
        .unwrap();
    wait_until("the setup agent stops", || {
        !h.session(session.id).summary.session.state.is_active()
    });
    assert!(matches!(
        h.server_state(stream.id, servers[0].id),
        ServerState::Stopped { .. }
    ));
    assert_eq!(
        h.previews(other).setup,
        PreviewSetupState::Ready {
            rediscovering: None
        }
    );
    assert!(matches!(
        h.server_state(other, servers[0].id),
        ServerState::Running { .. }
    ));
    let _stopped = h
        .dispatch(Action::StopPreview {
            stream_id: other,
            server_id: None,
            teardown_command: None,
        })
        .unwrap();
}

#[test]
fn rediscovery_that_cannot_start_leaves_no_stream_behind() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let _servers = h.set_servers(fixture.repository, &[("Web app", "true", "")]);
    let before = h.core.list_streams().unwrap().len();
    // Antigravity refuses a repository nobody trusted, before anything starts.
    let refused = h.dispatch(Action::RediscoverPreviewServers {
        repository_id: fixture.repository,
        provider: Some(SessionProvider::Antigravity),
    });
    assert!(refused.is_err());
    let streams = h.core.list_streams().unwrap();
    assert_eq!(streams.len(), before);
    assert!(
        streams
            .iter()
            .all(|summary| !summary.stream.title.starts_with("Discover servers"))
    );
}

#[test]
fn actions_logged_before_servers_still_parse_and_run_the_first_server() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Old log", Some(fixture.repository), None);
    let servers = h.set_servers(
        fixture.repository,
        &[
            ("Web app", &named_server(4401), ""),
            ("Docs", &named_server(4402), ""),
        ],
    );
    let parse = |value: serde_json::Value| serde_json::from_value::<Action>(value).unwrap();
    let save = parse(json!({
        "type": "save_preview_setup",
        "streamId": stream,
        "setup": {"kind": "command", "command": "pnpm dev"}
    }));
    assert!(matches!(save, Action::SavePreviewSetup { .. }));
    let _commands = parse(json!({
        "type": "set_repository_commands",
        "repositoryId": fixture.repository,
        "launchCommand": "",
        "checksCommand": "",
        "previewCommand": "old",
        "previewTeardownCommand": "",
        "previewUrl": ""
    }));
    let _started = h
        .dispatch(parse(json!({
            "type": "run_repository_command",
            "streamId": stream,
            "command": "preview",
            "rows": 24,
            "cols": 100
        })))
        .unwrap();
    let _url = wait_for_url(&h, stream, servers[0].id);
    assert!(matches!(
        h.server_state(stream, servers[1].id),
        ServerState::Stopped { .. }
    ));
    let _stopped = h
        .dispatch(parse(json!({
            "type": "stop_preview",
            "streamId": stream,
            "teardownCommand": null
        })))
        .unwrap();
    assert!(matches!(
        h.server_state(stream, servers[0].id),
        ServerState::Stopped { .. }
    ));
}

#[test]
fn a_database_from_before_servers_moves_its_preview_and_running_preview_to_one_server() {
    let mut h = harness();
    let database = h.worktrees.path().join("migrate.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("widgets");
    let stream = h.create("Running before", Some(fixture.repository), None);
    tasks::release(&mut h);
    {
        // Put the database back the way version 18 left it.
        let conn = rusqlite::Connection::open(&database).unwrap();
        conn.execute_batch(&format!(
            "DROP TABLE stream_previews;
             DROP TABLE repository_servers;
             DROP TABLE pull_request_comment_states;
             DROP TABLE stream_merges;
             DROP TABLE session_event_watches;
             ALTER TABLE streams DROP COLUMN kind;
             ALTER TABLE streams DROP COLUMN pinned_at;
             ALTER TABLE session_queued_messages DROP COLUMN sending;
             ALTER TABLE session_queued_messages DROP COLUMN send_error;
             ALTER TABLE session_queued_messages DROP COLUMN spoken;
             ALTER TABLE settings DROP COLUMN update_channel;
             ALTER TABLE repositories DROP COLUMN post_agent_reviews_to_github;
             DROP TABLE sketches;
             CREATE TABLE stream_previews (
                 stream_id        TEXT PRIMARY KEY NOT NULL REFERENCES streams (id),
                 terminal_id      TEXT NOT NULL,
                 cwd              TEXT NOT NULL,
                 branch           TEXT NOT NULL,
                 teardown_command TEXT NOT NULL,
                 cleanup_error    TEXT NOT NULL DEFAULT '',
                 url              TEXT NOT NULL DEFAULT ''
             ) STRICT;
             CREATE INDEX stream_previews_terminal ON stream_previews(terminal_id);
             UPDATE repositories SET preview_command = 'pnpm dev', preview_teardown_command = 'down', preview_url = 'http://localhost:9/';
             INSERT INTO stream_previews (stream_id, terminal_id, cwd, branch, teardown_command, cleanup_error)
                 VALUES ('{stream}', '{terminal}', '/tmp', 'main', 'saved-down', 'it broke');
             PRAGMA user_version = 18;",
            terminal = mergetray_core::ids::TerminalId::generate(),
        ))
        .unwrap();
    }
    tasks::reopen(&mut h, &database);
    let servers = h.servers(fixture.repository);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "Preview");
    assert_eq!(servers[0].command, "pnpm dev");
    assert_eq!(servers[0].teardown_command, "down");
    assert_eq!(servers[0].url, "http://localhost:9/");
    assert!(matches!(
        h.preview(stream),
        ServerState::CleanupRequired { teardown_command, detail, .. }
            if teardown_command == "saved-down" && detail == "it broke"
    ));
}

/// The terminal serving a running server, so a restart shows as a new one.
fn serving_terminal(
    h: &Harness,
    stream: StreamId,
    server: ServerId,
) -> Option<mergetray_core::ids::TerminalId> {
    match h.server_state(stream, server) {
        ServerState::Running { terminal_id, .. } | ServerState::Starting { terminal_id } => {
            Some(terminal_id)
        }
        _ => None,
    }
}

#[test]
fn restarting_the_preview_runs_the_streams_server_again() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Restart", Some(fixture.repository), None);
    let web = h.set_servers(fixture.repository, &[("Web", &named_server(4121), "")])[0].id;
    // Nothing to restart yet.
    let error = h
        .dispatch(Action::RestartPreview {
            stream_id: stream,
            server_id: None,
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("No server is running"),
        "{error}"
    );

    let _started = h.start_server(stream, web);
    let _url = wait_for_url(&h, stream, web);
    let before = serving_terminal(&h, stream, web).unwrap();
    let _restarted = h
        .dispatch(Action::RestartPreview {
            stream_id: stream,
            server_id: None,
        })
        .unwrap();
    let url = wait_for_url(&h, stream, web);
    assert!(url.ends_with("/Web"), "{url}");
    let after = serving_terminal(&h, stream, web).unwrap();
    assert_ne!(before, after);
    assert!(h.logged_kinds().contains(&"restart_preview".to_owned()));

    // MergeTray restarts it itself when a design-system agent finishes.
    let _automatic = h
        .core
        .dispatch(
            Actor::Automation,
            Action::RestartPreview {
                stream_id: stream,
                server_id: Some(web),
            },
        )
        .unwrap();
    let _url = wait_for_url(&h, stream, web);
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), after);
}

#[test]
fn an_agent_restarts_only_its_own_streams_preview_and_hears_the_new_address() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Mine", Some(fixture.repository), None);
    let other = h.create("Theirs", Some(fixture.repository), None);
    let web = h.set_servers(fixture.repository, &[("Web", &named_server(4122), "")])[0].id;
    let _started = h.start_server(stream, web);
    let _url = wait_for_url(&h, stream, web);
    let before = serving_terminal(&h, stream, web).unwrap();

    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = external_actions::read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let restarted = body(&tool(&socket, &token, "restart_preview", &json!({})));
    assert_eq!(restarted["restarted"], true, "{restarted}");
    assert_eq!(restarted["pending"], false, "{restarted}");
    assert_eq!(restarted["servers"][0]["serverId"], json!(web));
    assert_eq!(restarted["servers"][0]["state"], "running");
    assert!(
        restarted["servers"][0]["url"]
            .as_str()
            .unwrap()
            .ends_with("/Web"),
        "{restarted}"
    );
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), before);
    let record = h.log("restart_preview").pop().unwrap();
    assert_eq!(record.actor, ActorKind::Agent);

    // Another stream's preview is out of its reach.
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: session.id
                },
                Action::RestartPreview {
                    stream_id: other,
                    server_id: None
                }
            )
            .is_err()
    );
}

#[test]
fn the_preview_restarts_when_a_design_system_agent_finishes() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let web = h.set_servers(fixture.repository, &[("Web", &named_server(4123), "")])[0].id;
    let _started = h.start_server(stream, web);
    let _url = wait_for_url(&h, stream, web);
    let before = serving_terminal(&h, stream, web).unwrap();

    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::DetectDesignSystem {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
            packages: Vec::new(),
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _pass = h.core.run_workflows();
    let _url = wait_for_url(&h, stream, web);
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), before);
    let record = h.log("restart_preview").pop().unwrap();
    assert_eq!(record.actor, ActorKind::Automation);
    // Once: a later pass leaves it running.
    let restarted = serving_terminal(&h, stream, web).unwrap();
    let _pass = h.core.run_workflows();
    assert_eq!(serving_terminal(&h, stream, web).unwrap(), restarted);
}

#[test]
fn an_agent_calling_again_while_its_server_starts_waits_for_it_without_restarting_it() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Slow", Some(fixture.repository), None);
    let slow = format!("sleep 2; {}", named_server(4124));
    let web = h.set_servers(fixture.repository, &[("Web", &slow, "")])[0].id;
    let _started = h.start_server(stream, web);
    assert!(matches!(
        h.server_state(stream, web),
        ServerState::Starting { .. }
    ));
    let before = serving_terminal(&h, stream, web).unwrap();

    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = external_actions::read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Still starting, as after a restart that outlasted the call: it waits for
    // that one rather than restarting it again.
    let waited = body(&tool(&socket, &token, "restart_preview", &json!({})));
    assert_eq!(waited["restarted"], false, "{waited}");
    assert_eq!(waited["pending"], false, "{waited}");
    assert_eq!(waited["servers"][0]["state"], "running", "{waited}");
    assert_eq!(serving_terminal(&h, stream, web).unwrap(), before);
    assert!(h.log("restart_preview").is_empty());

    // Long past starting, it restarts.
    h.clock.advance_millis(11 * 60 * 1000);
    let restarted = body(&tool(&socket, &token, "restart_preview", &json!({})));
    assert_eq!(restarted["restarted"], true, "{restarted}");
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), before);
}

#[test]
fn a_restart_whose_teardown_fails_for_one_server_still_restarts_the_others() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Partial", Some(fixture.repository), None);
    let servers = h.set_servers(
        fixture.repository,
        &[
            ("Broken", &named_server(4125), "echo nope >&2; exit 1"),
            ("Web", &named_server(4126), ""),
        ],
    );
    let (broken, web) = (servers[0].id, servers[1].id);
    for server in [broken, web] {
        let _started = h.start_server(stream, server);
        let _url = wait_for_url(&h, stream, server);
    }
    let before = serving_terminal(&h, stream, web).unwrap();

    let error = h
        .dispatch(Action::RestartPreview {
            stream_id: stream,
            server_id: None,
        })
        .unwrap_err();
    assert!(error.to_string().contains("nope"), "{error}");
    // The healthy one stopped and started again; the broken one needs cleanup.
    let _url = wait_for_url(&h, stream, web);
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), before);
    assert!(matches!(
        h.server_state(stream, broken),
        ServerState::CleanupRequired { .. }
    ));
}

#[test]
fn restarting_leaves_a_removed_server_running_and_restarts_the_rest() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Removed", Some(fixture.repository), None);
    let first = h.set_servers(
        fixture.repository,
        &[
            ("Old", &named_server(4127), ""),
            ("Web", &named_server(4128), ""),
        ],
    );
    let (old, web) = (first[0].id, first[1].id);
    for server in [old, web] {
        let _started = h.start_server(stream, server);
        let _url = wait_for_url(&h, stream, server);
    }
    let _saved = h.set_servers(fixture.repository, &[("Web", &named_server(4128), "")]);
    let old_terminal = serving_terminal(&h, stream, old).unwrap();
    let web_terminal = serving_terminal(&h, stream, web).unwrap();

    // Named, it's refused before anything stops.
    let error = h
        .dispatch(Action::RestartPreview {
            stream_id: stream,
            server_id: Some(old),
        })
        .unwrap_err();
    assert!(error.to_string().contains("removed"), "{error}");
    assert_eq!(serving_terminal(&h, stream, old).unwrap(), old_terminal);
    assert_eq!(serving_terminal(&h, stream, web).unwrap(), web_terminal);

    // Every server: the removed one keeps running; the rest restart.
    let _restarted = h
        .dispatch(Action::RestartPreview {
            stream_id: stream,
            server_id: None,
        })
        .unwrap();
    let _url = wait_for_url(&h, stream, web);
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), web_terminal);
    assert_eq!(serving_terminal(&h, stream, old).unwrap(), old_terminal);
    assert!(matches!(
        h.server_state(stream, old),
        ServerState::Running { .. }
    ));
}

#[test]
fn the_refresh_after_design_work_waits_out_another_preview_operation() {
    use mergetray_core::design_progress::DesignState;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let marker = h.worktrees.path().join("stopping");
    let servers = h.set_servers(
        fixture.repository,
        &[
            ("Web", &named_server(4129), ""),
            (
                "Slow",
                &named_server(4130),
                &format!("touch '{}'; sleep 2", marker.display()),
            ),
        ],
    );
    let (web, slow) = (servers[0].id, servers[1].id);
    for server in [web, slow] {
        let _started = h.start_server(stream, server);
        let _url = wait_for_url(&h, stream, server);
    }
    let before = serving_terminal(&h, stream, web).unwrap();
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::DetectDesignSystem {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
            packages: Vec::new(),
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    // Another preview operation holds the stream's servers: the refresh waits.
    std::thread::scope(|scope| {
        let stopping = scope.spawn(|| {
            h.dispatch(Action::StopPreview {
                stream_id: stream,
                server_id: Some(slow),
                teardown_command: None,
            })
        });
        wait_until("the teardown to start", || marker.exists());
        let _pass = h.core.run_workflows();
        let progress = h.core.design_progress(stream).unwrap().unwrap();
        assert_eq!(progress.state, DesignState::Restarting, "{progress:?}");
        assert_eq!(serving_terminal(&h, stream, web).unwrap(), before);
        let _stopped = stopping.join().unwrap().unwrap();
    });

    // Once it's done, the next pass restarts the servers.
    let _pass = h.core.run_workflows();
    let _url = wait_for_url(&h, stream, web);
    assert_ne!(serving_terminal(&h, stream, web).unwrap(), before);
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.state, DesignState::Done, "{progress:?}");
}
