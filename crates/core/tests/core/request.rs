//! Unified `Request`/`Response` enum and `Core::handle` entry point.

use mergetray_core::ids::{SessionId, TerminalId, TriggerId};
use mergetray_core::metrics::MetricsQuery;
use mergetray_core::request::{EnvironmentProbe, Request, Response};
use mergetray_core::sessions::{ExecutionPolicy, SessionProvider};
use mergetray_core::stream_code::CodeScope;
use mergetray_core::workflows::WorkflowDefinition;
use serde_json::{Value, json};

use super::*;

fn stream_and_workflow_wire_samples(
    stream_id: StreamId,
    trigger_id: TriggerId,
    workflow_id: WorkflowId,
) -> Vec<(Request, Value)> {
    vec![
        (Request::ListStreams, json!({"method": "list_streams"})),
        (Request::Settings, json!({"method": "settings"})),
        (
            Request::DeviceIdentity,
            json!({"method": "device_identity"}),
        ),
        (
            Request::RemoteAccessState,
            json!({"method": "remote_access_state"}),
        ),
        (Request::UpdateStatus, json!({"method": "update_status"})),
        (
            Request::ListRepositories,
            json!({"method": "list_repositories"}),
        ),
        (
            Request::ListMergeMethods { stream_id },
            json!({"method": "list_merge_methods", "streamId": stream_id}),
        ),
        (
            Request::DraftPullRequest { stream_id },
            json!({"method": "draft_pull_request", "streamId": stream_id}),
        ),
        (
            Request::ListReviewers { stream_id },
            json!({"method": "list_reviewers", "streamId": stream_id}),
        ),
        (
            Request::ListPullRequests,
            json!({"method": "list_pull_requests"}),
        ),
        (Request::OracleStream, json!({"method": "oracle_stream"})),
        (
            Request::OracleChats {
                query: Some("billing".to_owned()),
                limit: 20,
                offset: 0,
            },
            json!({"method": "oracle_chats", "query": "billing", "limit": 20, "offset": 0}),
        ),
        (Request::DingusPrompt, json!({"method": "dingus_prompt"})),
        (
            Request::StreamCode {
                stream_id,
                scope: CodeScope::Branch,
            },
            json!({"method": "stream_code", "streamId": stream_id, "scope": {"type": "branch"}}),
        ),
        (
            Request::StreamDetail { stream_id },
            json!({"method": "stream_detail", "streamId": stream_id}),
        ),
        (
            Request::StreamDetailCached { stream_id },
            json!({"method": "stream_detail_cached", "streamId": stream_id}),
        ),
        (
            Request::StreamSessions {
                stream_id,
                limit: 10,
            },
            json!({"method": "stream_sessions", "streamId": stream_id, "limit": 10}),
        ),
        (
            Request::ContextHistory { stream_id },
            json!({"method": "context_history", "streamId": stream_id}),
        ),
        (Request::ListTriggers, json!({"method": "list_triggers"})),
        (
            Request::TriggerDeliveries {
                trigger_id,
                limit: 5,
            },
            json!({"method": "trigger_deliveries", "triggerId": trigger_id, "limit": 5}),
        ),
        (Request::SharedNodes, json!({"method": "shared_nodes"})),
        (
            Request::AttachedWorkflows,
            json!({"method": "attached_workflows"}),
        ),
        (Request::ListWorkflows, json!({"method": "list_workflows"})),
        (
            Request::StreamWorkflowRuns { stream_id },
            json!({"method": "stream_workflow_runs", "streamId": stream_id}),
        ),
        (
            Request::Workflow { workflow_id },
            json!({"method": "workflow", "workflowId": workflow_id}),
        ),
        (
            Request::ActionLog { limit: 25 },
            json!({"method": "action_log", "limit": 25}),
        ),
    ]
}

fn environment_and_terminal_wire_samples(
    stream_id: StreamId,
    terminal_id: TerminalId,
    repository_id: RepositoryId,
) -> Vec<(Request, Value)> {
    vec![
        (
            Request::InspectRepository {
                path: "/tmp/repo".to_owned(),
            },
            json!({"method": "inspect_repository", "path": "/tmp/repo"}),
        ),
        (
            Request::ResolveSource {
                input: "acme/app#1".to_owned(),
                repository_id: Some(repository_id),
            },
            json!({"method": "resolve_source", "input": "acme/app#1", "repositoryId": repository_id}),
        ),
        (
            Request::InspectEnvironment { stream_id },
            json!({"method": "inspect_environment", "streamId": stream_id}),
        ),
        (
            Request::StreamPreviews { stream_id },
            json!({"method": "stream_previews", "streamId": stream_id}),
        ),
        (
            Request::DetachTerminal {
                terminal_id,
                token: 7,
            },
            json!({"method": "detach_terminal", "terminalId": terminal_id, "token": 7}),
        ),
        (
            Request::WriteTerminal {
                terminal_id,
                data: "ls\n".to_owned(),
            },
            json!({"method": "write_terminal", "terminalId": terminal_id, "data": "ls\n"}),
        ),
        (
            Request::ResizeTerminal {
                terminal_id,
                rows: 40,
                cols: 120,
            },
            json!({"method": "resize_terminal", "terminalId": terminal_id, "rows": 40, "cols": 120}),
        ),
    ]
}

fn session_and_diagnostics_wire_samples(
    stream_id: StreamId,
    session_id: SessionId,
) -> Vec<(Request, Value)> {
    vec![
        (
            Request::SessionImage {
                session_id,
                path: "shot.png".to_owned(),
            },
            json!({"method": "session_image", "sessionId": session_id, "path": "shot.png"}),
        ),
        (
            Request::PullRequestAvatar {
                url: "https://avatars.githubusercontent.com/u/1".to_owned(),
            },
            json!({"method": "pull_request_avatar", "url": "https://avatars.githubusercontent.com/u/1"}),
        ),
        (
            Request::CommentImage {
                url: "https://example.com/a.gif".to_owned(),
            },
            json!({"method": "comment_image", "url": "https://example.com/a.gif"}),
        ),
        (
            Request::AttachedImage {
                path: "/tmp/shot.png".to_owned(),
            },
            json!({"method": "attached_image", "path": "/tmp/shot.png"}),
        ),
        (
            Request::SessionFilePath {
                session_id,
                path: "src/lib.rs".to_owned(),
            },
            json!({"method": "session_file_path", "sessionId": session_id, "path": "src/lib.rs"}),
        ),
        (
            Request::ContextImage {
                stream_id,
                path: "img.png".to_owned(),
            },
            json!({"method": "context_image", "streamId": stream_id, "path": "img.png"}),
        ),
        (
            Request::SessionDetail { session_id },
            json!({"method": "session_detail", "sessionId": session_id}),
        ),
        (
            Request::DetachSession {
                session_id,
                token: 9,
            },
            json!({"method": "detach_session", "sessionId": session_id, "token": 9}),
        ),
        (
            Request::FocusStream {
                stream_id: Some(stream_id),
            },
            json!({"method": "focus_stream", "streamId": stream_id}),
        ),
        (
            Request::ObservationTools,
            json!({"method": "observation_tools"}),
        ),
        (
            Request::ListModels {
                provider: SessionProvider::Codex,
            },
            json!({"method": "list_models", "provider": "codex"}),
        ),
        (
            Request::PromptCommands {
                stream_id,
                provider: SessionProvider::ClaudeCode,
            },
            json!({"method": "prompt_commands", "streamId": stream_id, "provider": "claude_code"}),
        ),
        (
            Request::SearchPromptFiles {
                stream_id,
                provider: SessionProvider::Codex,
                query: "main".to_owned(),
            },
            json!({"method": "search_prompt_files", "streamId": stream_id, "provider": "codex", "query": "main"}),
        ),
        (Request::Diagnostics, json!({"method": "diagnostics"})),
        (Request::AgentTools, json!({"method": "agent_tools"})),
        (Request::SetupStatus, json!({"method": "setup_status"})),
        (
            Request::RunningSetupTerminals,
            json!({"method": "running_setup_terminals"}),
        ),
        (Request::Worktrees, json!({"method": "worktrees"})),
        (
            Request::RunningTerminals,
            json!({"method": "running_terminals"}),
        ),
    ]
}

#[test]
fn request_wire_format_uses_snake_case_methods_camel_case_fields_and_denies_unknown_fields() {
    let stream_id = StreamId::generate();
    let session_id = SessionId::generate();
    let terminal_id = TerminalId::generate();
    let trigger_id = TriggerId::generate();
    let workflow_id = WorkflowId::generate();
    let repository_id = RepositoryId::generate();

    let mut samples = stream_and_workflow_wire_samples(stream_id, trigger_id, workflow_id);
    samples.extend(environment_and_terminal_wire_samples(
        stream_id,
        terminal_id,
        repository_id,
    ));
    samples.extend(session_and_diagnostics_wire_samples(stream_id, session_id));

    for (request, expected_json) in samples {
        let encoded = serde_json::to_value(&request).unwrap();
        assert_eq!(encoded, expected_json);
        let decoded: Request = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), expected_json);
    }

    // Optional fields default to None when omitted.
    let focus: Request = serde_json::from_value(json!({"method": "focus_stream"})).unwrap();
    assert!(matches!(focus, Request::FocusStream { stream_id: None }));
    let resolve: Request =
        serde_json::from_value(json!({"method": "resolve_source", "input": "foo"})).unwrap();
    assert!(matches!(
        resolve,
        Request::ResolveSource {
            repository_id: None,
            ..
        }
    ));

    // Unknown fields — including a spoofed actor on dispatch — are rejected.
    let spoofed = serde_json::from_value::<Request>(json!({
        "method": "dispatch",
        "actor": {"kind": "automation"},
        "action": {"type": "check_for_updates"}
    }));
    assert!(spoofed.is_err());

    let extra_field = serde_json::from_value::<Request>(json!({
        "method": "stream_detail",
        "streamId": stream_id,
        "unexpected": true
    }));
    assert!(extra_field.is_err());
}

#[test]
fn core_handle_dispatches_as_human_and_enforces_actor_policy() {
    let h = harness();

    let created = h
        .core
        .handle(Request::Dispatch {
            action: Box::new(Action::CreateStream {
                title: "Via handle".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            }),
        })
        .unwrap();
    let stream_id = match &created {
        Response::ActionOutcome(outcome) => match outcome.as_ref() {
            ActionOutcome::StreamCreated { stream } => stream.id,
            other => panic!("unexpected outcome: {other:?}"),
        },
        other => panic!("unexpected response: {other:?}"),
    };
    let bare = created.to_result_value().unwrap();
    assert_eq!(bare["type"], "stream_created");
    assert_eq!(bare["stream"]["id"], json!(stream_id));

    let denied = h.core.handle(Request::Dispatch {
        action: Box::new(Action::AdmitWorkflowRun {
            workflow_id: WorkflowId::generate(),
        }),
    });
    assert!(denied.is_err());

    let Response::ActionLog(records) = h.core.handle(Request::ActionLog { limit: 10 }).unwrap()
    else {
        panic!("expected action log response");
    };
    assert!(
        records.iter().any(|entry| entry.kind == "create_stream"
            && entry.actor == ActorKind::Human
            && entry.status == ActionStatus::Succeeded),
        "{records:?}"
    );
    assert!(
        records
            .iter()
            .any(|entry| entry.kind == "admit_workflow_run"
                && entry.actor == ActorKind::Human
                && entry.status == ActionStatus::Failed),
        "{records:?}"
    );
}

fn core_query_requests(
    repository: RepositoryId,
    clone_path: String,
    stream_id: StreamId,
    session_id: SessionId,
    terminal_id: TerminalId,
    workflow_definition: WorkflowDefinition,
) -> Vec<Request> {
    let workflow_id = workflow_definition.id;
    vec![
        Request::Settings,
        Request::DeviceIdentity,
        Request::RemoteAccessState,
        Request::UpdateStatus,
        Request::ListRepositories,
        Request::ListMergeMethods { stream_id },
        Request::ListReviewers { stream_id },
        Request::ListPullRequests,
        Request::ListStreams,
        Request::OracleStream,
        Request::OracleChats {
            query: None,
            limit: 20,
            offset: 0,
        },
        Request::DingusPrompt,
        Request::StreamCode {
            stream_id,
            scope: CodeScope::Branch,
        },
        Request::StreamDetail { stream_id },
        Request::StreamDetailCached { stream_id },
        Request::StreamSessions {
            stream_id,
            limit: 10,
        },
        Request::ContextHistory { stream_id },
        Request::ListTriggers,
        Request::SharedNodes,
        Request::AttachedWorkflows,
        Request::ListWorkflows,
        Request::StreamWorkflowRuns { stream_id },
        Request::Workflow { workflow_id },
        Request::ValidateWorkflow {
            definition: Box::new(workflow_definition),
        },
        Request::ActionLog { limit: 10 },
        Request::Metrics {
            query: MetricsQuery {
                days: 7,
                repository_id: None,
                utc_offset_minutes: 0,
                grain: None,
            },
        },
        Request::InspectRepository { path: clone_path },
        Request::ResolveSource {
            input: "#42".to_owned(),
            repository_id: Some(repository),
        },
        Request::StreamPreviews { stream_id },
        Request::WriteTerminal {
            terminal_id,
            data: String::new(),
        },
        Request::ResizeTerminal {
            terminal_id,
            rows: 30,
            cols: 100,
        },
        Request::DetachTerminal {
            terminal_id,
            token: 0,
        },
        Request::SessionFilePath {
            session_id,
            path: "hello.txt".to_owned(),
        },
        Request::SessionDetail { session_id },
        Request::DetachSession {
            session_id,
            token: 0,
        },
        Request::FocusStream {
            stream_id: Some(stream_id),
        },
        Request::FocusStream { stream_id: None },
        Request::ObservationTools,
        Request::ListModels {
            provider: SessionProvider::Codex,
        },
        Request::PromptCommands {
            stream_id,
            provider: SessionProvider::Codex,
        },
        Request::SearchPromptFiles {
            stream_id,
            provider: SessionProvider::Codex,
            query: "hello".to_owned(),
        },
        Request::Diagnostics,
        Request::AgentTools,
        Request::SetupStatus,
        Request::RunningSetupTerminals,
        Request::Worktrees,
        Request::RunningTerminals,
    ]
}

#[test]
fn core_handle_routes_all_queries_and_round_trips_responses() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream_id = h.create("Request coverage", Some(fixture.repository), None);
    let env = h.environment(stream_id);
    std::fs::write(Path::new(&env.path).join("hello.txt"), "hi\n").unwrap();
    let _sha = commit(Path::new(&env.path), "Add hello");

    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            stream_id,
            provider: SessionProvider::Codex,
            execution_policy: ExecutionPolicy::Ordinary,
            prompt: "reply ready".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let ActionOutcome::TerminalOpened { terminal, .. } = h
        .dispatch(Action::OpenTerminal {
            stream_id,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    else {
        panic!("expected TerminalOpened");
    };

    // InspectEnvironment probes git and reports git_changed; StreamDetailCached reflects it.
    let probe_first = h
        .core
        .handle(Request::InspectEnvironment { stream_id })
        .unwrap();
    let Response::EnvironmentInspection(ref first_probe) = probe_first else {
        panic!("expected EnvironmentInspection, got {probe_first:?}");
    };
    assert!(first_probe.inspection.is_some());
    assert!(first_probe.git_changed);
    assert_eq!(
        probe_first.to_result_value().unwrap(),
        serde_json::to_value(&first_probe.inspection).unwrap()
    );
    let round_tripped: Response =
        serde_json::from_value(serde_json::to_value(&probe_first).unwrap()).unwrap();
    assert!(matches!(
        round_tripped,
        Response::EnvironmentInspection(probe) if probe.git_changed && probe.inspection.is_some()
    ));

    let Response::EnvironmentInspection(second_probe) = h
        .core
        .handle(Request::InspectEnvironment { stream_id })
        .unwrap()
    else {
        panic!("expected EnvironmentInspection");
    };
    assert!(!second_probe.git_changed);

    let _pr = h.open_pr(stream_id, "Request coverage").unwrap();
    h.github.add_issue(
        &IssueRef {
            repo: RepoRef::new("acme", "widgets").unwrap(),
            number: 42,
        },
        "Request test issue",
    );

    let Response::AttachedWorkflows(workflows) = h.core.handle(Request::AttachedWorkflows).unwrap()
    else {
        panic!("expected AttachedWorkflows");
    };
    let workflow_definition = workflows.first().unwrap().definition.clone();

    let requests = core_query_requests(
        fixture.repository,
        fixture.clone.to_string_lossy().into_owned(),
        stream_id,
        session.id,
        terminal.id,
        workflow_definition,
    );
    for request in requests {
        let response = h
            .core
            .handle(request.clone())
            .unwrap_or_else(|error| panic!("request {request:?} failed: {error}"));
        let wire = serde_json::to_value(&response).unwrap();
        let decoded: Response = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
        let _bare = response.to_result_value().unwrap();
    }

    assert_eq!(Response::Unit.to_result_value().unwrap(), Value::Null);
    let empty_probe = Response::EnvironmentInspection(Box::new(EnvironmentProbe {
        inspection: None,
        git_changed: false,
    }));
    assert_eq!(empty_probe.to_result_value().unwrap(), Value::Null);
}

#[test]
fn core_handle_propagates_errors_for_missing_records_and_invalid_assets() {
    let h = harness();
    let stream_id = h.create("Errors", None, None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            stream_id,
            provider: SessionProvider::Codex,
            execution_policy: ExecutionPolicy::Ordinary,
            prompt: "reply ok".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };

    assert!(matches!(
        h.core.handle(Request::StreamDetail {
            stream_id: StreamId::generate(),
        }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        h.core.handle(Request::TriggerDeliveries {
            trigger_id: TriggerId::generate(),
            limit: 5,
        }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        h.core.handle(Request::DraftPullRequest {
            stream_id: StreamId::generate(),
        }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(
        h.core
            .handle(Request::SessionImage {
                session_id: session.id,
                path: "missing.png".to_owned(),
            })
            .is_err()
    );
    assert!(
        h.core
            .handle(Request::ContextImage {
                stream_id,
                path: "missing.png".to_owned(),
            })
            .is_err()
    );
    assert!(
        h.core
            .handle(Request::PullRequestAvatar {
                url: "https://example.invalid/avatar.png".to_owned(),
            })
            .is_err()
    );
    assert!(
        h.core
            .handle(Request::CommentImage {
                url: "https://127.0.0.1/a.gif".to_owned(),
            })
            .is_err()
    );
}
