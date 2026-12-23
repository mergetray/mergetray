use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;

use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::SessionId;
use mergetray_core::sessions::{SessionProvider, SessionState};
use serde_json::{Value, json};

use super::*;

fn token_path(env: &Value) -> &Path {
    Path::new(
        env.get("MERGETRAY_CONTROL_TOKEN_FILE")
            .and_then(Value::as_str)
            .unwrap(),
    )
}

fn thread_mcp_env(params: &Value) -> &Value {
    params.pointer("/config/mcp_servers.mergetray/env").unwrap()
}

pub(super) fn read_thread_token(params: &Value) -> String {
    read_token(thread_mcp_env(params))
}

pub(super) fn read_token(env: &Value) -> String {
    std::fs::read_to_string(token_path(env)).unwrap()
}

pub(super) fn tool(socket: &Path, token: &str, name: &str, arguments: &Value) -> Value {
    mcp_request(
        socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
    )
}

#[expect(
    clippy::disallowed_methods,
    reason = "Exercise the headless MCP entry point directly"
)]
pub(super) fn mcp_request(socket: &Path, token: &str, request: &Value) -> Value {
    let mut token_file = tempfile::NamedTempFile::new().unwrap();
    token_file.write_all(token.as_bytes()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mergetray-headless"))
        .arg("mcp")
        .env("MERGETRAY_CONTROL_SOCKET", socket)
        .env("MERGETRAY_CONTROL_TOKEN_FILE", token_file.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

pub(super) fn body(response: &Value) -> Value {
    assert_ne!(
        response.pointer("/result/isError").unwrap_or(&Value::Null),
        true,
        "{response}"
    );
    serde_json::from_str(
        response
            .pointer("/result/content/0/text")
            .unwrap()
            .as_str()
            .unwrap(),
    )
    .unwrap()
}

fn subtree_harness() -> Harness {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    h
}

#[test]
fn session_mcp_resolves_its_own_stream_with_completion_guards_and_action_history() {
    let h = subtree_harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Check", Some(fixture.repository), None);
    let child = h.create("Required work", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let params = sessions::thread_start_params(&session);
    let token = &read_thread_token(&params);
    let env = thread_mcp_env(&params);
    assert!(env.get("MERGETRAY_CONTROL_TOKEN").is_none());
    let token_file = token_path(env);
    assert_eq!(
        token_file.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let blocked = tool(&socket, token, "resolve_stream", &json!({}));
    assert_eq!(blocked["result"]["isError"], true);
    assert!(blocked.to_string().contains("1 sub-stream is still open"));
    assert_eq!(h.detail(root).summary.stream.attention, Attention::Active);
    assert_eq!(h.log("set_attention")[0].status, ActionStatus::Failed);
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: child,
            change: AttentionChange::Done,
        })
        .unwrap();

    let actor = Actor::Agent {
        session_id: session.id,
    };
    let snooze = AttentionChange::Snoozed {
        until: None,
        scope: None,
    };
    for change in [
        AttentionChange::Done,
        AttentionChange::Active,
        AttentionChange::Cancelled,
        snooze,
    ] {
        let action = Action::SetAttention {
            stream_id: outside,
            change,
        };
        let error = h.core.dispatch(actor, action).unwrap_err();
        assert!(error.to_string().contains("stream tree"), "{error}");
    }
    assert_eq!(
        body(&tool(&socket, token, "resolve_stream", &json!({}))),
        json!({"resolved":true,"streamId":root})
    );
    let detail = h.detail(root);
    assert_eq!(detail.summary.stream.attention, Attention::Done);
    let closure = detail.summary.stream.closure.unwrap();
    assert_eq!(
        closure.reason,
        Some(mergetray_core::domain::ClosureReason::Resolved)
    );
    assert_eq!(closure.closed_by, Some(ActorKind::Agent));
    let action = h.log("set_attention").remove(0);
    assert_eq!(action.actor_session_id, Some(session.id));
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert!(
        detail
            .events
            .iter()
            .any(|event| event.action_id == Some(action.id)
                && matches!(
                    event.payload,
                    EventPayload::AttentionChanged {
                        to: Attention::Done,
                        ..
                    }
                ))
    );
    assert_eq!(
        h.session(session.id).summary.session.state,
        SessionState::Working
    );
    let path = h.detail(root).environment.unwrap().environment.path;
    let _pass = h.core.run_workflows();
    assert!(Path::new(&path).exists());
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _finished = h.wait_for_state(session.id, SessionState::Interrupted);
    let _pass = h.core.run_workflows();
    assert!(!Path::new(&path).exists());
    let retired = h.log("retire_environment");
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].status, ActionStatus::Succeeded);
    assert_eq!(retired[0].actor, ActorKind::Automation);
    let _pass = h.core.run_workflows();
    assert_eq!(h.log("retire_environment").len(), 1);
}

#[test]
fn resolving_a_stream_keeps_pending_questions_and_approvals_visible() {
    use mergetray_core::notifications::NeedsYouWatch;

    let h = harness();
    let fixture = h.register_clone("pending-input");
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    for (script, state) in [
        ("ask", SessionState::WaitingForInput),
        ("run true", SessionState::WaitingForApproval),
    ] {
        for resolve_first in [false, true] {
            let root = h.create("Check", Some(fixture.repository), None);
            let gate = h.worktrees.path().join(format!("{root}.script"));
            let mut watch = NeedsYouWatch::default();
            let _baseline = watch.observe(&h.core.list_streams().unwrap());
            let prompt = if resolve_first {
                format!("await {}", gate.display())
            } else {
                script.to_owned()
            };
            let (session, _) = h.start_session(root, &prompt).unwrap();
            let params = sessions::thread_start_params(&session);
            let token = &read_thread_token(&params);
            if resolve_first {
                let _working = h.wait_for_state(session.id, SessionState::Working);
                let _resolved = body(&tool(&socket, token, "resolve_stream", &json!({})));
                assert!(!h.detail(root).summary.status.in_inbox);
                let script_path = gate.with_extension("ready");
                std::fs::write(&script_path, script).unwrap();
                std::fs::rename(script_path, &gate).unwrap();
            }
            let _waiting = h.wait_for_state(session.id, state);
            let detail = h.detail(root);
            assert_eq!(detail.summary.stream.attention, Attention::Active);
            assert!(detail.summary.stream.closure.is_none());
            assert!(detail.summary.status.in_inbox);
            assert!(detail.summary.unread_sources.is_empty());
            assert!(
                watch
                    .observe(&h.core.list_streams().unwrap())
                    .iter()
                    .any(|arrival| arrival.stream_id == root)
            );
            if resolve_first {
                assert!(detail.events.iter().any(|event| matches!(
                    event.payload,
                    EventPayload::AttentionChanged {
                        from: Attention::Done,
                        to: Attention::Active,
                        ..
                    }
                )));
            }
            let blocked = tool(&socket, token, "resolve_stream", &json!({}));
            assert_eq!(blocked["result"]["isError"], true, "{blocked}");
            assert!(blocked.to_string().contains("waiting for your answer"));
            assert_eq!(h.log("set_attention")[0].status, ActionStatus::Failed);
            let _stopped = h
                .dispatch(Action::InterruptSession {
                    session_id: session.id,
                })
                .unwrap();
        }
    }
}

#[test]
fn session_mcp_creates_only_its_child_streams_and_logs_the_session() {
    let h = subtree_harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Upgrade", Some(fixture.repository), None);
    let outside = h.create("Other", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "reply Plan the upgrade").unwrap();
    let token = &read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let created = tool(
        &socket,
        token,
        "create_child_stream",
        &json!({"title":"Preparation","intent":"Prepare the package upgrade","parentStreamId":null}),
    );
    assert_eq!(created["result"]["isError"], Value::Null);
    let created = body(&created);
    let child = StreamId::parse(created["id"].as_str().unwrap()).unwrap();
    let detail = h.detail(child);
    assert_eq!(detail.summary.stream.parent_id, Some(root));
    assert!(detail.environment.is_none());

    let listed = tool(
        &socket,
        token,
        "list_child_streams",
        &json!({"parentStreamId":null}),
    );
    let listing = body(&listed);
    assert_eq!(listing["children"][0]["id"], created["id"]);
    assert_eq!(listing["children"][0]["readiness"]["category"], "needs_you");

    let denied = tool(
        &socket,
        token,
        "create_child_stream",
        &json!({"title":"No","intent":"No","parentStreamId":outside,
            "startWork":true,"model":"unknown-model"}),
    );
    assert_eq!(denied["result"]["isError"], true);
    assert!(denied.to_string().contains("must be in this session"));
    let unknown = tool(&socket, "wrong", "list_child_streams", &json!({}));
    assert_eq!(unknown["result"]["isError"], true);
    let action = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(action.actor, ActorKind::Agent);
    assert_eq!(action.actor_session_id, Some(session.id));
    assert_eq!(action.kind, "create_stream");

    let started = tool(
        &socket,
        token,
        "create_child_stream",
        &json!({"title":"Implementation","intent":"Update the package","startWork":true,
            "provider":null,"model":null,"effort":null,"approvalLevel":null}),
    );
    let started = body(&started);
    let child = StreamId::parse(started["id"].as_str().unwrap()).unwrap();
    let child_session = h
        .core
        .session_detail(SessionId::parse(started["sessionId"].as_str().unwrap()).unwrap())
        .unwrap()
        .summary
        .session;
    assert_eq!(child_session.stream_id, child);
    assert_eq!(child_session.provider, session.provider);
    assert!(child_session.brief.contains("Update the package"));
    assert!(h.detail(child).environment.is_some());
    let action = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(action.kind, "start_stream_work");
    assert_eq!(action.actor, ActorKind::Agent);
    assert_eq!(action.actor_session_id, Some(session.id));
    assert_eq!(action.status, ActionStatus::Succeeded);

    let no_run = tool(
        &socket,
        token,
        "save_automation_memory",
        &json!({
            "did":"Worked", "takeaway":"None", "learned":"None"
        }),
    );
    assert_eq!(no_run["result"]["isError"], true);

    // Agents see attention as the person does: deferred with its parent.
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: root,
            change: AttentionChange::Snoozed {
                until: Some(mergetray_core::time::Clock::now(&*h.clock).plus_millis(HOUR)),
                scope: None,
            },
        })
        .unwrap();
    let listed = tool(&socket, token, "list_child_streams", &json!({}));
    let listing = body(&listed);
    assert_eq!(listing["children"][0]["attention"], "snoozed");
    assert_eq!(listing["children"][0]["status"]["inInbox"], false);
    let source = &listing["children"][0]["status"]["snooze"]["effective"]["source"];
    assert_eq!(source["id"], root.to_string());

    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let expired = tool(&socket, token, "list_child_streams", &json!({}));
    assert_eq!(expired["result"]["isError"], true);
}

#[test]
fn agent_cannot_start_child_stream_with_full_access_approval_level() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Upgrade", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let (session, _) = h.start_session(root, "reply Plan").unwrap();
    let actor = Actor::Agent {
        session_id: session.id,
    };

    for (provider, approval_level) in [
        (
            SessionProvider::Codex,
            mergetray_core::sessions::ApprovalLevel::CodexFullAccess,
        ),
        (
            SessionProvider::Antigravity,
            mergetray_core::sessions::ApprovalLevel::AntigravityFullAccess,
        ),
    ] {
        let error = h
            .core
            .dispatch(
                actor,
                Action::StartStreamWork {
                    stream_id: child,
                    provider,
                    model: None,
                    effort: None,
                    approval_level: Some(approval_level),
                    rows: 24,
                    cols: 80,
                },
            )
            .unwrap_err();
        assert!(
            error.to_string().contains("cannot take this action"),
            "{approval_level:?}: {error}"
        );
    }

    // Even when a person sets Antigravity's default approval to Full access in Settings,
    // an agent starting a child stream without an explicit approval_level must not inherit it.
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(mergetray_core::sessions::ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let ActionOutcome::SessionStarted {
        session: child_session,
        ..
    } = h
        .core
        .dispatch(
            actor,
            Action::StartStreamWork {
                stream_id: child,
                provider: SessionProvider::Antigravity,
                model: None,
                effort: None,
                approval_level: None,
                rows: 24,
                cols: 80,
            },
        )
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    assert_eq!(
        child_session.approval_level,
        Some(mergetray_core::sessions::ApprovalLevel::AntigravityAuto)
    );
}

fn start_antigravity_session(
    h: &Harness,
    stream_id: StreamId,
    approval_level: Option<mergetray_core::sessions::ApprovalLevel>,
) -> mergetray_core::sessions::Session {
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            approval_level,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            provider: SessionProvider::Antigravity,
            stream_id,
            prompt: "echo".to_owned(),
            files: Vec::new(),
            model: Some("fake-gemini".into()),
            effort: Some("low".into()),
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    *session
}

fn start_agent_child_work(
    h: &Harness,
    parent_id: SessionId,
    child_stream: StreamId,
    provider: SessionProvider,
    approval_level: Option<mergetray_core::sessions::ApprovalLevel>,
) -> mergetray_core::sessions::Session {
    let ActionOutcome::SessionStarted { session, .. } = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: parent_id,
            },
            Action::StartStreamWork {
                stream_id: child_stream,
                provider,
                model: None,
                effort: None,
                approval_level,
                rows: 24,
                cols: 80,
            },
        )
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    *session
}

fn set_antigravity_default_approval(
    h: &Harness,
    level: Option<mergetray_core::sessions::ApprovalLevel>,
) {
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level,
            },
        })
        .unwrap();
}

#[test]
fn agent_child_stream_inherits_parent_approval_level_when_omitted() {
    use mergetray_core::sessions::ApprovalLevel;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();

    // Parent running with Accept edits: omitted approvalLevel inherits Accept edits,
    // even when Settings -> Agents has Full access configured.
    let root = h.create("Parent accept edits", Some(fixture.repository), None);
    let accept_parent =
        start_antigravity_session(&h, root, Some(ApprovalLevel::AntigravityAcceptEdits));
    set_antigravity_default_approval(&h, Some(ApprovalLevel::AntigravityFullAccess));

    let inherited_child = h.create("Child inherited", Some(fixture.repository), Some(root));
    let inherited = start_agent_child_work(
        &h,
        accept_parent.id,
        inherited_child,
        SessionProvider::Antigravity,
        None,
    );
    assert_eq!(
        inherited.approval_level,
        Some(ApprovalLevel::AntigravityAcceptEdits)
    );

    // Explicit approvalLevel still overrides the parent session's level.
    let explicit_child = h.create("Child explicit", Some(fixture.repository), Some(root));
    let explicit = start_agent_child_work(
        &h,
        accept_parent.id,
        explicit_child,
        SessionProvider::Antigravity,
        Some(ApprovalLevel::AntigravityDefault),
    );
    assert_eq!(
        explicit.approval_level,
        Some(ApprovalLevel::AntigravityDefault)
    );

    // Parent running with Full access: omitting approvalLevel inherits Full access
    // for the same provider, while switching providers falls back to the target provider's default.
    let full_root = h.create("Parent full access", Some(fixture.repository), None);
    let full_parent =
        start_antigravity_session(&h, full_root, Some(ApprovalLevel::AntigravityFullAccess));
    let full_child = h.create("Child full", Some(fixture.repository), Some(full_root));
    let inherited_full = start_agent_child_work(
        &h,
        full_parent.id,
        full_child,
        SessionProvider::Antigravity,
        None,
    );
    assert_eq!(
        inherited_full.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );

    let codex_child = h.create("Child codex", Some(fixture.repository), Some(full_root));
    let cross_provider = start_agent_child_work(
        &h,
        full_parent.id,
        codex_child,
        SessionProvider::Codex,
        None,
    );
    assert_eq!(
        cross_provider.approval_level,
        Some(ApprovalLevel::CodexAuto)
    );

    // Parent started with no recorded approval_level falls back to Antigravity Auto
    // instead of inheriting Full access added to Settings later.
    set_antigravity_default_approval(&h, None);
    let unset_root = h.create("Parent unset", Some(fixture.repository), None);
    let unset_parent = start_antigravity_session(&h, unset_root, None);
    assert_eq!(unset_parent.approval_level, None);
    set_antigravity_default_approval(&h, Some(ApprovalLevel::AntigravityFullAccess));
    let fallback_child = h.create("Child fallback", Some(fixture.repository), Some(unset_root));
    let fallback = start_agent_child_work(
        &h,
        unset_parent.id,
        fallback_child,
        SessionProvider::Antigravity,
        None,
    );
    assert_eq!(
        fallback.approval_level,
        Some(ApprovalLevel::AntigravityAuto)
    );
}

#[test]
fn agent_dispatch_enforces_scope_and_logs_denied_requests() {
    let h = subtree_harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Root", Some(fixture.repository), None);
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "reply Plan").unwrap();
    let actor = Actor::Agent {
        session_id: session.id,
    };
    for parent_id in [None, Some(outside)] {
        let error = h
            .core
            .dispatch(
                actor,
                Action::CreateStream {
                    title: "Denied".to_owned(),
                    intent: "No".to_owned(),
                    repository_id: Some(fixture.repository),
                    parent_id,
                    source: None,
                    local_checkout: false,
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains(if parent_id.is_none() {
            "child stream"
        } else {
            "session's stream tree"
        }));
        let record = h.core.action_log(1).unwrap().remove(0);
        assert_eq!(record.status, ActionStatus::Failed);
        assert_eq!(record.actor_session_id, Some(session.id));
        assert_eq!(record.error, Some(error.to_string()));
    }
    let created = h
        .core
        .dispatch(
            actor,
            Action::CreateStream {
                title: "Child".to_owned(),
                intent: "Plan".to_owned(),
                repository_id: Some(fixture.repository),
                parent_id: Some(root),
                source: None,
                local_checkout: false,
            },
        )
        .unwrap();
    let ActionOutcome::StreamCreated { stream } = created else {
        panic!("{created:?}")
    };
    assert_eq!(stream.parent_id, Some(root));
    assert!(h.detail(stream.id).environment.is_none());

    let start = |stream_id| Action::StartStreamWork {
        approval_level: None,
        model: None,
        effort: None,
        stream_id,
        provider: session.provider,
        rows: 30,
        cols: 100,
    };
    for target in [root, outside] {
        let error = h.core.dispatch(actor, start(target)).unwrap_err();
        assert!(error.to_string().contains(if target == root {
            "child stream"
        } else {
            "session's stream tree"
        }));
        let record = h.core.action_log(1).unwrap().remove(0);
        assert_eq!(record.status, ActionStatus::Failed);
        assert_eq!(record.actor_session_id, Some(session.id));
        assert_eq!(record.error, Some(error.to_string()));
    }
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let error = h.core.dispatch(actor, start(stream.id)).unwrap_err();
    assert!(error.to_string().contains("session has ended"));
    assert!(h.detail(stream.id).environment.is_none());

    let denied = h
        .core
        .dispatch(
            actor,
            Action::SaveWorkflowMemory {
                session_id: SessionId::generate(),
                did: "No".to_owned(),
                takeaway: "No".to_owned(),
                learned: "No".to_owned(),
                next_step: None,
            },
        )
        .unwrap_err();
    assert!(denied.to_string().contains("cannot take this action"));
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
}

/// A stream whose session has a short answer and a long one, and the control
/// socket for a session in another stream.
struct Reader {
    // Stop the listener before the harness removes its socket directory.
    _server: ControlServer,
    h: Harness,
    other: StreamId,
    elsewhere: SessionId,
    session: SessionId,
    token: String,
    socket: PathBuf,
}

fn reader() -> Reader {
    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    let fixture = h.register_clone("widgets");
    let root = h.create("Upgrade", Some(fixture.repository), None);
    let other = h.create("Parser", Some(fixture.repository), None);
    let (elsewhere, _) = h.start_session(other, "reply Shipped the parser").unwrap();
    let _idle = h.wait_for_state(elsewhere.id, SessionState::Idle);
    let long = "x".repeat(5000);
    let _followed = h.follow_up(elsewhere.id, &format!("reply {long}")).unwrap();
    wait_until("the second turn", || {
        let detail = h.session(elsewhere.id);
        detail.turns.len() == 2 && detail.summary.session.state == SessionState::Idle
    });
    let (session, _) = h.start_session(root, "reply Plan").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    Reader {
        h,
        other,
        elsewhere: elsewhere.id,
        session: session.id,
        token,
        socket,
        _server: server,
    }
}

#[test]
fn session_mcp_reads_other_sessions_without_writing() {
    let r = reader();
    let (socket, token) = (&r.socket, r.token.as_str());
    let logged = r.h.core.action_log(100).unwrap().len();

    let listed = mcp_request(
        socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    for name in ["list_stream_sessions", "read_session"] {
        let descriptor = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        assert_eq!(descriptor["annotations"]["readOnlyHint"], true);
    }
    assert!(
        !listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "get_metrics"),
        "ordinary agent sessions must not expose get_metrics"
    );
    let denied_metrics = tool(socket, token, "get_metrics", &json!({"days": 7}));
    assert_eq!(denied_metrics["result"]["isError"], true);

    let sessions = body(&tool(
        socket,
        token,
        "list_stream_sessions",
        &json!({"streamId": r.other}),
    ));
    assert_eq!(sessions["streamId"], r.other.to_string());
    let listed = &sessions["sessions"][0];
    assert_eq!(listed["session"]["id"], r.elsewhere.to_string());
    assert_eq!(listed["turns"], 2);
    assert!(listed["session"].get("brief").is_none(), "{listed}");
    let own = body(&tool(socket, token, "list_stream_sessions", &json!({})));
    assert_eq!(own["sessions"][0]["session"]["id"], r.session.to_string());

    let transcript = body(&tool(
        socket,
        token,
        "read_session",
        &json!({"sessionId": r.elsewhere}),
    ));
    assert_eq!(
        transcript["session"]["session"]["id"],
        r.elsewhere.to_string()
    );
    let brief = transcript["session"]["session"]["brief"].as_str().unwrap();
    assert!(brief.contains("Parser"), "{brief}");
    assert_eq!(transcript["turns"].as_array().unwrap().len(), 2);
    let items = transcript["items"].as_array().unwrap();
    assert_eq!(transcript["total"], items.len());
    assert!(transcript["nextOffset"].is_null());
    assert!(items.iter().any(|record| {
        record["item"]["type"] == "agent_message" && record["item"]["text"] == "Shipped the parser"
    }));
    let clipped = items
        .iter()
        .find(|record| record["item"]["type"] == "agent_message" && record["clipped"] == true)
        .unwrap();
    assert!(clipped["item"]["text"].as_str().unwrap().chars().count() <= 4001);

    let page = body(&tool(
        socket,
        token,
        "read_session",
        &json!({"sessionId": r.elsewhere, "offset": 1, "limit": 1}),
    ));
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0], items[1]);
    assert_eq!(page["nextOffset"], 2);

    for (name, arguments) in [
        ("read_session", json!({"sessionId": SessionId::generate()})),
        (
            "read_session",
            json!({"sessionId": r.elsewhere, "limit": 0}),
        ),
        ("list_stream_sessions", json!({"streamId": "nope"})),
        (
            "list_stream_sessions",
            json!({"streamId": StreamId::generate()}),
        ),
    ] {
        let refused = tool(socket, token, name, &arguments);
        assert_eq!(refused["result"]["isError"], true, "{name} {arguments}");
    }
    assert_eq!(r.h.core.action_log(100).unwrap().len(), logged);
}

fn extract_tool_names(listed: &Value) -> Vec<String> {
    listed
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{listed}"))
        .iter()
        .filter_map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .collect()
}

fn tool_names(socket: &Path, token: &str) -> Vec<String> {
    let listed = mcp_request(
        socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    extract_tool_names(&listed)
}

fn startup_tool_names(thread_id: &str) -> Vec<String> {
    let listed: Value = serde_json::from_str(
        &std::fs::read_to_string(
            fake_state_dir("mergetray-fake-codex").join(format!("{thread_id}.tools.json")),
        )
        .unwrap(),
    )
    .unwrap();
    extract_tool_names(&listed)
}

fn assert_scoped_tools(
    socket: &Path,
    thread_id: &str,
    token: &str,
    label: &str,
    expected: &[&str],
    omitted: &[&str],
) {
    for names in [startup_tool_names(thread_id), tool_names(socket, token)] {
        for name in expected {
            assert!(
                names.iter().any(|tool| tool == name),
                "{label} should list {name}: {names:?}"
            );
        }
        for name in omitted {
            assert!(
                !names.iter().any(|tool| tool == name),
                "{label} should not list {name}: {names:?}"
            );
        }
    }
}

#[test]
fn ordinary_and_preview_setup_sessions_expose_only_their_scoped_tools() {
    let h = harness();
    let fixture = h.register_clone("scoped-tools");
    let stream = h.create("Scoped", Some(fixture.repository), None);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Ordinary session omits specialized tools and get_metrics, and initialize reports package version.
    let (ordinary, _) = h.start_session(stream, "reply ready").unwrap();
    let ordinary_token = read_thread_token(&sessions::thread_start_params(&ordinary));
    let init = mcp_request(
        &socket,
        &ordinary_token,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "mergetray");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    let specialized = [
        "save_preview_command",
        "save_workflow_memory",
        "read_review_diff",
        "add_review_comment",
        "report_review_coverage",
        "get_metrics",
    ];
    assert_scoped_tools(
        &socket,
        &ordinary.provider_thread_id,
        &ordinary_token,
        "ordinary session",
        &["list_review_comments", "update_review_comment"],
        &specialized,
    );
    for (name, args) in [
        ("save_preview_command", json!({"command": "echo hi"})),
        (
            "save_workflow_memory",
            json!({"did": "x", "takeaway": "y", "learned": ""}),
        ),
        ("read_review_diff", json!({})),
        (
            "add_review_comment",
            json!({"path": "a.txt", "line": 1, "lineText": "x", "severity": "nit", "body": "n"}),
        ),
        (
            "report_review_coverage",
            json!({"paths": [], "complete": true}),
        ),
        ("get_metrics", json!({"days": 7})),
    ] {
        let refused = tool(&socket, &ordinary_token, name, &args);
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
    }
    let _idle = h.wait_for_state(ordinary.id, SessionState::Idle);

    // Preview setup session exposes save_preview_command (at startup and live), not review/memory tools.
    let ActionOutcome::SessionStarted { session: setup, .. } = h
        .dispatch(Action::SetUpPreview {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected preview setup session");
    };
    let setup_token = read_thread_token(&sessions::thread_start_params(&setup));
    assert_scoped_tools(
        &socket,
        &setup.provider_thread_id,
        &setup_token,
        "preview setup",
        &["save_preview_command"],
        &specialized[1..],
    );
    let listed = mcp_request(
        &socket,
        &setup_token,
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    );
    let save = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "save_preview_command")
        .unwrap();
    let servers = &save["inputSchema"]["properties"]["servers"];
    assert_eq!(
        servers["items"]["required"],
        json!(["name", "command"]),
        "{save}"
    );
    let bad_preview = tool(
        &socket,
        &setup_token,
        "save_preview_command",
        &json!({"command": "echo hi", "extra": true}),
    );
    assert_eq!(bad_preview["result"]["isError"], true);
    let _idle = h.wait_for_state(setup.id, SessionState::Idle);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test checks turning off, turning on, stream-tree scoping, and WorktreeOnly/Observation exclusions"
)]
fn cross_stream_and_automation_mcp_can_be_turned_off_and_never_reaches_restricted_sessions() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("scope-repo-a");
    let repo_b = h.register_clone("scope-repo-b");
    let root = h.create("Root", Some(repo_a.repository), None);
    let child = h.create("Child", Some(repo_a.repository), Some(root));
    let outside = h.create("Outside", Some(repo_b.repository), None);

    let (child_session, _) = h.start_session(child, "reply Child answer").unwrap();
    let _idle = h.wait_for_state(child_session.id, SessionState::Idle);
    let (outside_session, _) = h.start_session(outside, "reply Outside secret").unwrap();
    let _idle = h.wait_for_state(outside_session.id, SessionState::Idle);

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let automation_tools = [
        "list_stream_workflows",
        "list_workflows",
        "get_workflow",
        "create_workflow",
        "edit_workflow",
        "enable_workflow",
        "pause_workflow",
        "archive_workflow",
        "list_shared_nodes",
        "get_shared_node",
        "create_shared_node",
        "edit_shared_node",
        "archive_shared_node",
        "link_workflow_step_to_shared_node",
        "list_workflow_targets",
        "list_triggers",
        "get_trigger",
        "list_trigger_deliveries",
        "create_trigger",
        "edit_trigger",
        "delete_trigger",
        "save_trigger_source",
        "enable_trigger_source",
        "pause_trigger_source",
        "delete_trigger_source",
    ];

    // Default off: ordinary session sees only own stream tree and no workflow/trigger tools.
    let (session, _) = h.start_session(root, "reply Root plan").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&session));
    assert_scoped_tools(
        &socket,
        &session.provider_thread_id,
        &token,
        "default ordinary session",
        &["list_stream_sessions", "read_session"],
        &automation_tools,
    );
    let own = body(&tool(&socket, &token, "list_stream_sessions", &json!({})));
    assert_eq!(own["streamId"], root.to_string());
    let child_list = body(&tool(
        &socket,
        &token,
        "list_stream_sessions",
        &json!({"streamId": child}),
    ));
    assert_eq!(
        child_list["sessions"][0]["session"]["id"],
        child_session.id.to_string()
    );
    let child_transcript = body(&tool(
        &socket,
        &token,
        "read_session",
        &json!({"sessionId": child_session.id}),
    ));
    assert_eq!(
        child_transcript["session"]["session"]["id"],
        child_session.id.to_string()
    );
    for (name, args) in [
        ("list_stream_sessions", json!({"streamId": outside})),
        ("read_session", json!({"sessionId": outside_session.id})),
        ("list_workflows", json!({})),
        ("list_workflow_targets", json!({})),
        ("list_triggers", json!({})),
        (
            "create_workflow",
            json!({"repositoryId": repo_a.repository, "timeZone": "UTC"}),
        ),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
    }
    let denied_dispatch = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::CreateWorkflow {
                repository_id: Some(repo_a.repository),
                time_zone: "UTC".to_owned(),
            },
        )
        .unwrap_err();
    assert!(
        denied_dispatch.to_string().contains("Settings"),
        "{denied_dispatch}"
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    // Child session cannot read parent stream when toggle is off.
    let (child_reader, _) = h.start_session(child, "reply Child reader").unwrap();
    let child_token = read_thread_token(&sessions::thread_start_params(&child_reader));
    let parent_denied = tool(
        &socket,
        &child_token,
        "list_stream_sessions",
        &json!({"streamId": root}),
    );
    assert_eq!(parent_denied["result"]["isError"], true);
    let parent_read_denied = tool(
        &socket,
        &child_token,
        "read_session",
        &json!({"sessionId": session.id}),
    );
    assert_eq!(parent_read_denied["result"]["isError"], true);
    let _idle = h.wait_for_state(child_reader.id, SessionState::Idle);

    // Turn the setting back on: ordinary sessions can read across repositories and configure workflows/triggers.
    h.set_cross_stream_and_automation_mcp(true);

    let (opted_in, _) = h.start_session(root, "reply Opted in").unwrap();
    let opted_token = read_thread_token(&sessions::thread_start_params(&opted_in));
    assert_scoped_tools(
        &socket,
        &opted_in.provider_thread_id,
        &opted_token,
        "opted-in ordinary session",
        &automation_tools,
        &[],
    );
    let outside_list = body(&tool(
        &socket,
        &opted_token,
        "list_stream_sessions",
        &json!({"streamId": outside}),
    ));
    assert_eq!(
        outside_list["sessions"][0]["session"]["id"],
        outside_session.id.to_string()
    );
    let outside_transcript = body(&tool(
        &socket,
        &opted_token,
        "read_session",
        &json!({"sessionId": outside_session.id}),
    ));
    assert_eq!(
        outside_transcript["session"]["session"]["id"],
        outside_session.id.to_string()
    );
    assert!(body(&tool(&socket, &opted_token, "list_workflows", &json!({}))).is_array());
    let _idle = h.wait_for_state(opted_in.id, SessionState::Idle);

    // WorktreeOnly sessions NEVER receive cross-stream or automation MCP access even when opted in.
    let ActionOutcome::SessionStarted {
        session: worktree_only,
        ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: root,
            prompt: "reply Auto".to_owned(),
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    let auto_token = read_thread_token(&sessions::thread_start_params(&worktree_only));
    let mut worktree_only_absent = vec!["list_stream_sessions", "read_session"];
    worktree_only_absent.extend_from_slice(&automation_tools);
    assert_scoped_tools(
        &socket,
        &worktree_only.provider_thread_id,
        &auto_token,
        "WorktreeOnly session when opted in",
        &["read_context", "edit_context"],
        &worktree_only_absent,
    );
    for (name, args) in [
        ("list_stream_sessions", json!({"streamId": outside})),
        ("read_session", json!({"sessionId": outside_session.id})),
        ("list_workflows", json!({})),
        ("list_triggers", json!({})),
    ] {
        let refused = tool(&socket, &auto_token, name, &args);
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
    }
    let _idle = h.wait_for_state(worktree_only.id, SessionState::Idle);

    // Observation sessions never get a MergeTray MCP server even when opted in.
    let ActionOutcome::SessionStarted {
        session: observation,
        ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Observation {
                tools: Vec::new(),
            },
            provider: SessionProvider::Codex,
            stream_id: root,
            prompt: "reply Observe".to_owned(),
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected Observation session");
    };
    let obs_params = sessions::thread_start_params(&observation);
    assert!(
        obs_params
            .get("config")
            .and_then(|c| c.get("mcp_servers.mergetray"))
            .is_none(),
        "Observation sessions must not receive MergeTray MCP server: {obs_params}"
    );
    let _idle = h.wait_for_state(observation.id, SessionState::Idle);
}

#[test]
fn worktree_only_sessions_hide_and_refuse_history_and_configuration_mcp_tools() {
    let h = harness();
    let fixture = h.register_clone("worktree-only-mcp");
    let stream = h.create("Automatic", Some(fixture.repository), None);
    let other_stream = h.create("Other", Some(fixture.repository), None);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (other_session, _) = h.start_session(other_stream, "reply secret").unwrap();
    let _idle = h.wait_for_state(other_session.id, SessionState::Idle);

    let ActionOutcome::SessionStarted { session: auto, .. } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            provider: SessionProvider::Codex,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::WorktreeOnly,
            stream_id: stream,
            prompt: "reply done".to_owned(),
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

    let restricted = [
        "list_stream_sessions",
        "read_session",
        "list_stream_workflows",
        "list_workflows",
        "get_workflow",
        "list_workflow_targets",
        "list_triggers",
        "get_trigger",
        "list_trigger_deliveries",
        "create_workflow",
        "edit_workflow",
    ];
    assert_scoped_tools(
        &socket,
        &auto.provider_thread_id,
        &auto_token,
        "worktree_only session",
        &[
            "read_context",
            "edit_context",
            "list_review_comments",
            "update_review_comment",
        ],
        &restricted,
    );

    for (name, args) in [
        ("list_stream_sessions", json!({})),
        ("list_stream_sessions", json!({"streamId": other_stream})),
        ("read_session", json!({"sessionId": other_session.id})),
        ("list_workflow_targets", json!({})),
        ("list_stream_workflows", json!({})),
        ("list_workflows", json!({})),
        ("list_triggers", json!({})),
    ] {
        let refused = tool(&socket, &auto_token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "WorktreeOnly must refuse {name}: {refused}"
        );
    }

    // Own-stream read_context still works for WorktreeOnly.
    let context = body(&tool(&socket, &auto_token, "read_context", &json!({})));
    assert!(context.get("markdown").is_some(), "{context}");
}

#[test]
fn control_token_files_live_in_private_control_dir_not_tmpdir() {
    use std::os::unix::fs::PermissionsExt as _;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Token dir", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    let params = sessions::thread_start_params(&session);
    let token_path = PathBuf::from(
        params["config"]["mcp_servers.mergetray"]["env"]["MERGETRAY_CONTROL_TOKEN_FILE"]
            .as_str()
            .expect("expected MERGETRAY_CONTROL_TOKEN_FILE"),
    );
    let expected_dir = h
        .worktrees
        .path()
        .join("signals.control.tokens")
        .canonicalize()
        .expect("expected private socket-scoped tokens dir beside control socket");
    let canonical_token = token_path.canonicalize().unwrap();
    assert_eq!(
        canonical_token.parent(),
        Some(expected_dir.as_path()),
        "token file must live in private socket-scoped tokens dir, not TMPDIR: {}",
        canonical_token.display()
    );
    assert_eq!(
        std::fs::symlink_metadata(&expected_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::symlink_metadata(&canonical_token)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    assert!(
        !token_path.exists(),
        "control token file must be deleted when session ends"
    );
}
