//! Prove the MCP configuration boundary with persisted definitions and real dispatch.
use super::external_actions::{body, mcp_request, tool};
use super::triggers::SECRET;
use super::*;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::WorkflowRunId;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalStatus, ExecutionPolicy, SessionProvider, SessionState,
};
use mergetray_core::triggers::DeliveryStatus;
use mergetray_core::triggers::sources::http::{HttpServer, signature};
use mergetray_core::workflows::{NodeBody, WorkflowState, WorkflowTriggerSource};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one MCP session checks workflow configuration and rejects the retired catalog"
)]
fn agent_configures_and_inspects_a_workflow_through_mcp() {
    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    let fixture = h.register_clone("widgets");
    let root = h.create("Configure", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("workflow.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let call = |name, args: Value| body(&tool(&socket, token, name, &args));
    let created = call(
        "create_workflow",
        json!({"repositoryId":fixture.repository,"timeZone":"UTC"}),
    );
    let id = &created["workflow"]["definition"]["id"];
    assert_eq!(created["workflow"]["state"], "draft");
    let log_count = h.core.action_log(100).unwrap().len();
    let detail = call("get_workflow", json!({"workflowId":id}));
    assert!(!detail["problems"].as_array().unwrap().is_empty());
    assert!(
        call("list_workflows", json!({}))
            .as_array()
            .unwrap()
            .contains(&detail)
    );
    assert_eq!(h.core.action_log(100).unwrap().len(), log_count);
    let invalid = tool(&socket, token, "enable_workflow", &json!({"workflowId":id}));
    assert_eq!(invalid["result"]["isError"], true);
    assert_eq!(h.log("enable_workflow")[0].status, ActionStatus::Failed);

    let mut definition = detail["workflow"]["definition"].clone();
    definition["name"] = json!("Migrated workflow");
    definition["nodes"][0]["body"]["source"] = json!({
        "kind":"schedule","schedule":{"kind":"interval","minutes":5},"timeZone":"UTC"
    });
    definition["edges"] = json!([{"id":"next","from":"trigger","port":"next","to":"end"}]);
    let edit = json!({"expectedRevision":1,"definition":definition});
    let edited = call("edit_workflow", edit.clone());
    assert_eq!(edited["workflow"]["revision"], 2);
    let stale = tool(&socket, token, "edit_workflow", &edit);
    assert_eq!(stale["result"]["isError"], true);
    assert!(stale.to_string().contains("another editor"));
    let request_enable = || {
        let response = call("enable_workflow", json!({"workflowId":id}));
        assert_eq!(response["status"], "approval_required");
        serde_json::from_value(response["approvalId"].clone()).unwrap()
    };
    let decide = |approval_id, decision| {
        h.dispatch(Action::ResolveApproval {
            approval_id,
            decision,
        })
    };
    let declined = request_enable();
    let _declined = decide(declined, ApprovalDecision::Decline).unwrap();
    assert!(decide(declined, ApprovalDecision::Accept).is_err());
    assert_eq!(
        call("get_workflow", json!({"workflowId":id}))["workflow"]["state"],
        "draft"
    );

    let stale = request_enable();
    let mut revised = edit["definition"].clone();
    revised["name"] = json!("Revised workflow");
    let revision = call(
        "edit_workflow",
        json!({"expectedRevision":2,"definition":revised}),
    );
    assert_eq!(revision["workflow"]["revision"], 3);
    assert!(decide(stale, ApprovalDecision::Accept).is_err());
    assert_eq!(
        call("get_workflow", json!({"workflowId":id}))["workflow"]["state"],
        "draft"
    );

    let accepted = request_enable();
    let _enabled = decide(accepted, ApprovalDecision::Accept).unwrap();
    assert!(h.session(session.id).approvals.iter().any(|approval| {
        approval.id == accepted && approval.status == ApprovalStatus::Accepted
    }));
    h.clock.advance_millis(5 * 60 * 1000);
    assert_eq!(h.core.run_workflows().admitted, 1);
    let detail = call("get_workflow", json!({"workflowId":id}));
    assert_eq!(detail["problems"], json!([]));
    assert_eq!(detail["runs"][0]["workflowId"], *id);
    assert_eq!(detail["runs"][0]["revision"], 3);
    let paused = call("pause_workflow", json!({"workflowId":id}));
    assert_eq!(paused["workflow"]["state"], "paused");
    let archived = call("archive_workflow", json!({"workflowId":id}));
    assert_eq!(archived["workflow"]["state"], "archived");
    for kind in [
        "create_workflow",
        "edit_workflow",
        "pause_workflow",
        "archive_workflow",
    ] {
        let records = h.log(kind);
        assert!(records.iter().any(|r| r.status == ActionStatus::Succeeded));
        assert!(
            records
                .iter()
                .all(|r| r.actor == ActorKind::Agent && r.actor_session_id == Some(session.id))
        );
    }

    let listed = mcp_request(
        &socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let tools = listed["result"]["tools"].as_array().unwrap();
    let resolve = &tools
        .iter()
        .find(|tool| tool["name"] == "resolve_stream")
        .unwrap()["inputSchema"];
    assert!(jsonschema::is_valid(resolve, &json!({})));
    assert!(!jsonschema::is_valid(resolve, &json!({"streamId":root})));
    let schema = &tools.iter().find(|t| t["name"] == "edit_workflow").unwrap()["inputSchema"];
    // Existing example graphs exercise the shared definition contract, including incomplete drafts.
    let examples: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/workflows/examples.json")).unwrap();
    for example in examples {
        assert!(jsonschema::is_valid(
            schema,
            &json!({"expectedRevision":1,"definition":example["definition"]})
        ));
    }
    let mut misspelled = edit;
    misspelled["definition"]["nodes"][0]["body"]["source"]["timeZoon"] = json!("UTC");
    assert!(!jsonschema::is_valid(schema, &misspelled));
    for name in [
        "create_automation",
        "list_automations",
        "get_automation",
        "edit_automation",
        "enable_automation",
        "pause_automation",
        "archive_automation",
        "save_automation_memory",
        "admit_workflow_run",
        "advance_workflow_run",
        "expire_workflow_run",
        "answer_workflow_review",
        "review_workflow_run",
    ] {
        assert!(!tools.iter().any(|t| t["name"] == name));
        assert_eq!(
            tool(&socket, token, name, &json!({}))["result"]["isError"],
            true
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one configuration workflow proves MCP serialization, core persistence, attribution and redaction"
)]
fn agent_configures_a_workflow_for_a_human_created_webhook_through_mcp() {
    let mut h = harness();
    let database = h.worktrees.path().join("configuration.sqlite");
    tasks::reopen(&mut h, &database);
    h.enable_cross_stream_and_automation_mcp();
    let fixture = h.register_clone("widgets");
    let root = h.create("Configure", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "reply configure").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let http = HttpServer::start(Arc::clone(&h.core), 0).unwrap();
    let call = |name, args: Value| body(&tool(&socket, token, name, &args));
    let targets = call("list_workflow_targets", json!({}));
    assert_eq!(
        targets["repositories"][0]["repository"]["id"],
        fixture.repository.to_string()
    );
    let definition = json!({"name":"Linear AI Ready","matchRule":{"all":[
        {"kind":"equals","path":"type","equals":"Issue"},
        {"kind":"equals","path":"action","equals":"update"},
        {"kind":"item_added","path":"data.labelIds","previousPath":"updatedFrom.labelIds","value":"ready-label"}
    ]},"bindings":[{"path":"data.id","variable":"issue_id"},{"path":"url","variable":"issue_url"}]});
    let source = json!({"definition":{"kind":"http","auth":{"kind":"hmac","header":"Linear-Signature"},"deliveryId":{"kind":"header","name":"Linear-Delivery"}}});
    let trigger_id = h
        .create_trigger(
            serde_json::from_value(definition.clone()).unwrap(),
            mergetray_core::triggers::sources::TriggerSourceInput {
                secret: Some(SECRET.to_owned()),
                definition: serde_json::from_value(source["definition"].clone()).unwrap(),
                include_existing: false,
            },
        )
        .unwrap()
        .id;
    let trigger = call("get_trigger", json!({"triggerId":trigger_id}));
    let source_id = &trigger["sources"][0]["source"]["id"];
    let url = trigger["sources"][0]["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:"));
    assert!(url.ends_with(source_id.as_str().unwrap()));
    assert!(!trigger.to_string().contains(SECRET));

    // Every advertised schema is valid, and the example request fits the advertised contract.
    let listed = mcp_request(
        &socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let tools = listed["result"]["tools"].as_array().unwrap();
    for descriptor in tools {
        let _validator = jsonschema::validator_for(&descriptor["inputSchema"]).unwrap();
    }
    let schema = &tools
        .iter()
        .find(|t| t["name"] == "create_trigger")
        .unwrap()["inputSchema"];
    assert!(jsonschema::is_valid(
        schema,
        &json!({"definition":definition,"source":source})
    ));
    assert!(!jsonschema::is_valid(
        schema,
        &json!({"definition":definition,"source":{"definition":{"kind":"link"},"secret":SECRET}})
    ));
    assert!(!tools.iter().any(|t| t["name"] == "start_automation_run"));

    let created = call(
        "create_workflow",
        json!({"repositoryId": fixture.repository, "timeZone": "UTC"}),
    );
    let workflow_id = created["workflow"]["definition"]["id"].clone();
    let mut workflow = created["workflow"]["definition"].clone();
    workflow["name"] = json!("Linear issues");
    workflow["nodes"][0]["body"]["source"] = json!({"kind":"webhook", "triggerId":trigger_id});
    workflow["edges"] = json!([{"id":"next", "from":"trigger", "port":"next", "to":"end"}]);
    let _edited = call(
        "edit_workflow",
        json!({"expectedRevision":1, "definition":workflow}),
    );

    let mut renamed = definition.clone();
    renamed["name"] = json!("Linear labels");
    let _edited = call(
        "edit_trigger",
        json!({"triggerId":trigger_id,"definition":renamed}),
    );
    let retained = json!({"definition":source["definition"]});
    let _saved = call(
        "save_trigger_source",
        json!({"triggerId":trigger_id,"sourceId":source_id,"source":retained}),
    );
    let _paused = call("pause_trigger_source", json!({"sourceId":source_id}));
    let _enabled = call("enable_trigger_source", json!({"sourceId":source_id}));
    // Everything above is a draft until a person turns the workflow on.
    let _on = h
        .dispatch(Action::EnableWorkflow {
            workflow_id: serde_json::from_value(workflow_id.clone()).unwrap(),
        })
        .unwrap();
    let stored_source = h.first_source(trigger_id);
    let payload = json!({"type":"Issue","action":"update","data":{"id":"issue-123","labelIds":["ready-label"]},"updatedFrom":{"labelIds":[]},"url":"https://linear.app/example/issue/EX-1"}).to_string();
    let headers = BTreeMap::from([
        ("linear-signature".to_owned(), signature(SECRET, &payload)),
        ("linear-delivery".to_owned(), "delivery-1".to_owned()),
    ]);
    assert_eq!(
        h.deliver(&stored_source, headers, &payload).0,
        DeliveryStatus::Accepted
    );
    let evidence = call("list_trigger_deliveries", json!({"triggerId":trigger_id}));
    assert_eq!(evidence[0]["status"], "accepted");
    assert_eq!(evidence[0]["externalId"], "delivery-1");
    assert!(evidence[0]["event"].to_string().contains("issue-123"));
    assert!(!evidence.to_string().contains(SECRET));
    let _pass = h.core.run_workflows();
    let detail = call("get_workflow", json!({"workflowId":workflow_id}));
    assert_eq!(detail["runs"].as_array().unwrap().len(), 1);
    assert_eq!(
        detail["runs"][0]["triggeringEvent"]["id"],
        evidence[0]["event"]["id"]
    );
    assert_eq!(
        call("list_triggers", json!({})).as_array().unwrap().len(),
        1
    );

    let invalid = tool(
        &socket,
        token,
        "edit_trigger",
        &json!({"triggerId":trigger_id,"definition":{"name":"","matchRule":null,"bindings":[]}}),
    );
    assert_eq!(invalid["result"]["isError"], true);
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.actor_session_id, Some(session.id));
    assert_eq!(record.status, ActionStatus::Failed);
    let log = h.core.action_log(100).unwrap();
    let configured: Vec<_> = log.iter().filter(|r| r.actor == ActorKind::Agent).collect();
    assert!(
        configured
            .iter()
            .all(|r| r.actor_session_id == Some(session.id))
    );
    assert!(
        configured
            .iter()
            .any(|r| r.kind == "save_trigger_source" && r.status == ActionStatus::Succeeded)
    );
    assert!(!serde_json::to_string(&log).unwrap().contains(SECRET));
    assert_eq!(
        call("get_trigger", json!({"triggerId":trigger_id}))["trigger"]["definition"]["name"],
        "Linear labels"
    );

    let used = tool(
        &socket,
        token,
        "delete_trigger",
        &json!({"triggerId":trigger_id}),
    );
    assert_eq!(used["result"]["isError"], true);
    let _archived = call("archive_workflow", json!({"workflowId":workflow_id}));
    let github_source = json!({"definition":{"kind":"github","repositoryId":fixture.repository,
        "watch":{"kind":"issue_labeled","label":"ready"}}});
    let unused = call(
        "create_trigger",
        json!({"definition":{"name":"Unused","matchRule":null,"bindings":[]},"source":github_source}),
    );
    let added = call(
        "save_trigger_source",
        json!({"triggerId":unused["trigger"]["id"],"source":{"definition":{"kind":"github",
            "repositoryId":fixture.repository,"watch":{"kind":"release_published"}}}}),
    );
    let deleted = call(
        "delete_trigger_source",
        json!({"sourceId":added["source"]["id"]}),
    );
    assert_eq!(deleted["type"], "trigger_source_deleted");
    let deleted = call(
        "delete_trigger",
        json!({"triggerId":unused["trigger"]["id"]}),
    );
    assert_eq!(deleted["type"], "trigger_deleted");

    drop(http);
    drop(server);
    tasks::reopen(&mut h, &database);
    assert_eq!(
        h.first_source(trigger_id).definition,
        stored_source.definition
    );
    assert_eq!(h.core.trigger_deliveries(trigger_id, 20).unwrap().len(), 1);
    // Replaying the pre-restart HMAC body with a forged delivery header is still caught across restarts.
    let replayed = BTreeMap::from([
        ("linear-signature".to_owned(), signature(SECRET, &payload)),
        (
            "linear-delivery".to_owned(),
            "replayed-after-restart".to_owned(),
        ),
    ]);
    assert_eq!(
        h.deliver(&h.first_source(trigger_id), replayed, &payload).0,
        DeliveryStatus::Duplicate
    );
    // A fresh payload signed with the persisted secret is accepted after restart.
    let after_restart = json!({"type":"Issue","action":"update","data":{"id":"issue-456","labelIds":["ready-label"]},"updatedFrom":{"labelIds":[]},"url":"https://linear.app/example/issue/EX-2"}).to_string();
    let headers = BTreeMap::from([
        (
            "linear-signature".to_owned(),
            signature(SECRET, &after_restart),
        ),
        ("linear-delivery".to_owned(), "after-restart".to_owned()),
    ]);
    assert_eq!(
        h.deliver(&h.first_source(trigger_id), headers, &after_restart)
            .0,
        DeliveryStatus::Accepted
    );
}

#[test]
fn configuration_actor_policy_denies_observation_ended_and_runner_requests() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Configure", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "reply configure").unwrap();
    let actor = Actor::Agent {
        session_id: session.id,
    };
    for action in [
        Action::AdmitWorkflowRun {
            workflow_id: WorkflowId::generate(),
        },
        Action::AdvanceWorkflowRun {
            run_id: WorkflowRunId::generate(),
        },
        Action::ExpireWorkflowRun {
            run_id: WorkflowRunId::generate(),
        },
    ] {
        let error = h.core.dispatch(actor, action).unwrap_err();
        assert!(error.to_string().contains("Only the automation runner"));
        assert_eq!(
            h.core.action_log(1).unwrap()[0].actor_session_id,
            Some(session.id)
        );
    }
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let configuration = [
        Action::CreateWorkflow {
            repository_id: Some(fixture.repository),
            time_zone: "UTC".to_owned(),
        },
        Action::SetAttention {
            stream_id: root,
            change: AttentionChange::Done,
        },
    ];
    for action in &configuration {
        let error = h.core.dispatch(actor, action.clone()).unwrap_err();
        assert!(error.to_string().contains("session has ended"));
    }
    let observed = match h
        .dispatch(Action::StartSession {
            approval_level: None,
            provider: SessionProvider::Codex,
            stream_id: root,
            execution_policy: ExecutionPolicy::Observation { tools: vec![] },
            prompt: "reply observed".to_owned(),
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => session,
        other => panic!("{other:?}"),
    };
    for action in configuration {
        let error = h
            .core
            .dispatch(
                Actor::Agent {
                    session_id: observed.id,
                },
                action,
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Observation sessions cannot change")
        );
        let record = h.core.action_log(1).unwrap().remove(0);
        assert_eq!(record.status, ActionStatus::Failed);
        assert_eq!(record.actor_session_id, Some(observed.id));
    }
    assert!(h.core.list_workflows().unwrap().is_empty());
}

#[test]
fn mcp_rejects_trigger_secret_inputs() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let root = h.create("Configure", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "reply configure").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let file = h.worktrees.path().join("secret.txt");
    std::fs::write(&file, SECRET).unwrap();
    let definition = json!({"name":"Webhook","matchRule":null,"bindings":[]});
    let trigger = h
        .create_trigger(triggers::named("Existing"), triggers::link())
        .unwrap();
    let log_count = h.core.action_log(20).unwrap().len();

    for source in [
        json!({"definition":{"kind":"link"},"secretFile":file}),
        json!({"definition":{"kind":"link"},"secret":SECRET}),
    ] {
        for (name, args) in [
            (
                "create_trigger",
                json!({"definition":definition,"source":source}),
            ),
            (
                "save_trigger_source",
                json!({"triggerId":trigger.id,"source":source}),
            ),
        ] {
            let response = tool(&socket, token, name, &args);
            assert_eq!(response["result"]["isError"], true, "{name}: {response}");
            assert!(!response.to_string().contains(SECRET));
        }
    }
    assert_eq!(h.core.action_log(20).unwrap().len(), log_count);
}

/// A workflow that's on and starts from a Grafana webhook, with an agent
/// session in an active turn connected to MCP.
fn webhook_workflow_on(
    h: &Harness,
    name: &str,
) -> (
    WorkflowId,
    mergetray_core::triggers::Trigger,
    mergetray_core::ids::SessionId,
    PathBuf,
    String,
) {
    let fixture = h.register_clone(name);
    let stream = h.create("Configure", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = external_actions::read_thread_token(&params);
    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    let id = workflows::scheduled(h, fixture.repository, vec![]);
    let _paused = h
        .dispatch(Action::PauseWorkflow { workflow_id: id })
        .unwrap();
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Webhook {
            trigger_id: Some(trigger.id),
        },
        bindings: vec![],
    };
    h.edit_current(definition);
    let _on = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    let socket = h.worktrees.path().join(format!("{name}.control.sock"));
    (id, trigger, session.id, socket, token)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one agent session requests and a person approves each kind of change"
)]
fn a_person_approves_an_agents_changes_to_what_starts_a_workflow() {
    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    let (id, trigger, session_id, socket, token) = webhook_workflow_on(&h, "approved-change");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let request = |name, args: Value| {
        let response = body(&tool(&socket, &token, name, &args));
        assert_eq!(
            response["status"], "approval_required",
            "{name}: {response}"
        );
        serde_json::from_value(response["approvalId"].clone()).unwrap()
    };
    let decide = |approval_id, decision| {
        h.dispatch(Action::ResolveApproval {
            approval_id,
            decision,
        })
    };
    let status = |approval_id| {
        h.session(session_id)
            .approvals
            .into_iter()
            .find(|approval| approval.id == approval_id)
            .unwrap()
            .status
    };
    let summary = || {
        h.core
            .list_triggers()
            .unwrap()
            .into_iter()
            .find(|summary| summary.trigger.id == trigger.id)
            .unwrap()
    };
    let source = summary().sources[0].source.clone();
    let renamed = |name: &str| {
        let mut definition = json!(summary().trigger.definition);
        definition["name"] = json!(name);
        json!({"triggerId":trigger.id,"definition":definition})
    };

    // Approved individually, the trigger edit applies.
    let rename = request("edit_trigger", renamed("Renamed"));
    assert!(decide(rename, ApprovalDecision::AcceptForSession).is_err());
    assert_eq!(status(rename), ApprovalStatus::Pending);
    assert_eq!(summary().trigger.definition.name, "Grafana alerts");
    let _accepted = decide(rename, ApprovalDecision::Accept).unwrap();
    assert_eq!(status(rename), ApprovalStatus::Accepted);
    assert_eq!(summary().trigger.definition.name, "Renamed");

    // A source changes between the request and the approval.
    let stale = request("edit_trigger", renamed("Stale"));
    let _paused = h
        .dispatch(Action::PauseTriggerSource {
            source_id: source.id,
        })
        .unwrap();
    let refused = decide(stale, ApprovalDecision::Accept).unwrap_err();
    assert!(refused.to_string().contains("changed since"), "{refused}");
    assert_eq!(status(stale), ApprovalStatus::Pending);
    assert_eq!(summary().trigger.definition.name, "Renamed");
    let _declined = decide(stale, ApprovalDecision::Decline).unwrap();
    assert_eq!(status(stale), ApprovalStatus::Declined);
    assert_eq!(summary().trigger.definition.name, "Renamed");

    // Resuming a source.
    let resume = request("enable_trigger_source", json!({"sourceId":source.id}));
    assert!(!summary().sources[0].source.enabled);
    let _accepted = decide(resume, ApprovalDecision::Accept).unwrap();
    assert!(summary().sources[0].source.enabled);

    // Editing a source.
    let mut changed = json!(source.definition);
    changed["deliveryId"] = json!({"kind":"body_path","path":"fingerprint"});
    let edit_source = request(
        "save_trigger_source",
        json!({"triggerId":trigger.id,"sourceId":source.id,"source":{"definition":changed}}),
    );
    let _accepted = decide(edit_source, ApprovalDecision::Accept).unwrap();
    assert_eq!(json!(summary().sources[0].source.definition), changed);

    // A workflow that's on changes in another editor before the approval.
    let workflow = h.core.workflow(id).unwrap().workflow;
    let mut definition = json!(workflow.definition);
    definition["name"] = json!("Agent's name");
    let edit = json!({"expectedRevision":workflow.revision,"definition":definition});
    let stale = request("edit_workflow", edit.clone());
    let mut by_person = workflow.definition.clone();
    "Person's name".clone_into(&mut by_person.name);
    h.edit_current(by_person);
    assert!(decide(stale, ApprovalDecision::Accept).is_err());
    assert_eq!(status(stale), ApprovalStatus::Pending);
    assert_eq!(
        h.core.workflow(id).unwrap().workflow.definition.name,
        "Person's name"
    );
    let _declined = decide(stale, ApprovalDecision::Decline).unwrap();

    let workflow = h.core.workflow(id).unwrap().workflow;
    let mut definition = json!(workflow.definition);
    definition["name"] = json!("Agent's name");
    let edit = request(
        "edit_workflow",
        json!({"expectedRevision":workflow.revision,"definition":definition}),
    );
    let _accepted = decide(edit, ApprovalDecision::Accept).unwrap();
    let workflow = h.core.workflow(id).unwrap().workflow;
    assert_eq!(workflow.definition.name, "Agent's name");
    assert_eq!(workflow.state, WorkflowState::Enabled);

    // The agent's attempts failed for want of a person; the approvals record
    // who decided.
    for kind in [
        "edit_trigger",
        "save_trigger_source",
        "enable_trigger_source",
        "edit_workflow",
    ] {
        assert!(h.log(kind).iter().any(|record| {
            record.actor == ActorKind::Agent
                && record.actor_session_id == Some(session_id)
                && record.status == ActionStatus::Failed
        }));
    }
    let resolutions = h.log("resolve_approval");
    assert_eq!(
        resolutions
            .iter()
            .filter(|record| record.status == ActionStatus::Succeeded)
            .count(),
        6
    );
    assert_eq!(
        resolutions
            .iter()
            .filter(|record| record.status == ActionStatus::Failed)
            .count(),
        3
    );
    assert!(
        resolutions
            .iter()
            .all(|record| record.actor == ActorKind::Human)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one MCP session checks stream-workflow listing, editing, and permission boundaries"
)]
fn agent_lists_and_edits_stream_workflows_but_cannot_copy_or_create_them() {
    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    let fixture = h.register_clone("stream-workflow-mcp");
    let root = h.create("Inspect", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("stream-wf-agent.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let tools_list = mcp_request(
        &socket,
        &token,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
    );
    let names: Vec<&str> = tools_list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"list_stream_workflows"));
    assert!(!names.contains(&"copy_stream_workflow"));
    assert!(!names.contains(&"create_stream_workflow"));

    let stream_workflows = body(&tool(&socket, &token, "list_stream_workflows", &json!({})));
    let semi = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["definition"]["name"] == "Semi-automatic")
        .expect("Semi-automatic should be listed");
    let semi_id: WorkflowId = serde_json::from_value(semi["definition"]["id"].clone()).unwrap();

    // Agents cannot invoke stream workflow creation/copying.
    assert_eq!(
        tool(
            &socket,
            &token,
            "copy_stream_workflow",
            &json!({ "workflowId": semi_id })
        )["result"]["isError"],
        true
    );
    assert_eq!(
        tool(&socket, &token, "create_stream_workflow", &json!({}))["result"]["isError"],
        true
    );

    // An agent can edit an existing attached workflow draft (e.g. overriding agent/model/effort).
    let ActionOutcome::WorkflowSaved { workflow: copy } = h
        .dispatch(Action::CopyWorkflow {
            workflow_id: semi_id,
        })
        .unwrap()
    else {
        panic!("expected copied workflow");
    };
    let detail = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({ "workflowId": copy.definition.id }),
    ));
    let mut definition = detail["workflow"]["definition"].clone();
    definition["name"] = json!("Agent-edited draft");
    for node in definition["nodes"].as_array_mut().unwrap() {
        if node["body"]["kind"] == "agent_task" {
            node["body"]["provider"] = json!("codex");
            node["body"]["model"] = json!("gpt-6.2-sol");
            node["body"]["effort"] = json!("medium");
        }
    }
    let edited = body(&tool(
        &socket,
        &token,
        "edit_workflow",
        &json!({
            "expectedRevision": copy.revision,
            "definition": definition,
        }),
    ));
    assert_eq!(edited["workflow"]["revision"], 2);
    assert_eq!(
        edited["workflow"]["definition"]["name"],
        "Agent-edited draft"
    );

    // An agent cannot turn a routine draft into a stream workflow via edit_workflow.
    let routine = body(&tool(
        &socket,
        &token,
        "create_workflow",
        &json!({ "repositoryId": fixture.repository, "timeZone": "UTC" }),
    ));
    let mut disguised = semi["definition"].clone();
    disguised["id"] = routine["workflow"]["definition"]["id"].clone();
    disguised["name"] = json!("Smuggled stream workflow");
    let rejected = tool(
        &socket,
        &token,
        "edit_workflow",
        &json!({
            "expectedRevision": routine["workflow"]["revision"],
            "definition": disguised,
        }),
    );
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert!(
        !h.core
            .attached_workflows()
            .unwrap()
            .iter()
            .any(|entry| entry.definition.name == "Smuggled stream workflow")
    );

    // Stream workflows cannot be paused, and archiving one as an agent requires human approval.
    let pause_rejected = tool(
        &socket,
        &token,
        "pause_workflow",
        &json!({ "workflowId": semi_id }),
    );
    assert_eq!(
        pause_rejected["result"]["isError"], true,
        "{pause_rejected}"
    );
    assert_eq!(
        h.core.workflow(semi_id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    let archive_response = body(&tool(
        &socket,
        &token,
        "archive_workflow",
        &json!({ "workflowId": semi_id }),
    ));
    assert_eq!(archive_response["status"], "approval_required");
    assert_eq!(
        h.core.workflow(semi_id).unwrap().workflow.state,
        WorkflowState::Enabled
    );
    let approval_id = serde_json::from_value(archive_response["approvalId"].clone()).unwrap();
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    assert_eq!(
        h.core.workflow(semi_id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    // When a person approves the agent's archive request, it applies.
    let archive_copy = body(&tool(
        &socket,
        &token,
        "archive_workflow",
        &json!({ "workflowId": copy.definition.id }),
    ));
    assert_eq!(archive_copy["status"], "approval_required");
    let approval_id = serde_json::from_value(archive_copy["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    assert_eq!(
        h.core.workflow(copy.definition.id).unwrap().workflow.state,
        WorkflowState::Archived
    );
}

fn full_access_test_definition(
    id: WorkflowId,
    repository_id: RepositoryId,
    provider: Option<SessionProvider>,
    execution_policy: ExecutionPolicy,
    approval_level: Option<mergetray_core::sessions::ApprovalLevel>,
) -> mergetray_core::workflows::WorkflowDefinition {
    use mergetray_core::workflows::{
        EndOutcome, NodeBody, Schedule, WorkflowEdge, WorkflowFailurePolicy, WorkflowNode,
        WorkflowTarget, WorkflowTriggerSource,
    };

    mergetray_core::workflows::WorkflowDefinition {
        id,
        name: "Inherited check".to_owned(),
        repository_ids: vec![repository_id],
        target: WorkflowTarget::NewStream,
        failure_policy: WorkflowFailurePolicy::PauseAfterFailures,
        requires_review: false,
        overall_duration_minutes: None,
        memory_enabled: false,
        attached: None,
        nodes: vec![
            WorkflowNode {
                id: "trigger".to_owned(),
                label: "Schedule".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Trigger {
                    source: WorkflowTriggerSource::Schedule {
                        schedule: Schedule::Interval { minutes: 10 },
                        time_zone: "UTC".to_owned(),
                    },
                    bindings: Vec::new(),
                },
            },
            WorkflowNode {
                id: "work".to_owned(),
                label: "Work".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::AgentTask {
                    prompt: None,
                    task_definition_id: None,
                    instructions: "reply hi".to_owned(),
                    continue_session: None,
                    session_from: None,
                    execution_policy,
                    approval_level,
                    model: None,
                    effort: None,
                    result_schema: None,
                    outputs: Vec::new(),
                    provider,
                    purpose: None,
                },
            },
            WorkflowNode {
                id: "end".to_owned(),
                label: "Done".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::End {
                    outcome: EndOutcome::Succeeded,
                    resolve_stream: false,
                    handoff: None,
                },
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e1".to_owned(),
                from: "trigger".to_owned(),
                port: "next".to_owned(),
                to: "work".to_owned(),
            },
            WorkflowEdge {
                id: "e2".to_owned(),
                from: "work".to_owned(),
                port: "next".to_owned(),
                to: "end".to_owned(),
            },
        ],
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test checks ordinary, WorktreeOnly turned-off, and turned-on automatic Full access rules"
)]
fn workflow_full_access_checks_catch_inherited_global_defaults() {
    use mergetray_core::sessions::ApprovalLevel;
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    h.set_automatic_full_access(false);
    let fixture = h.register_clone("workflow-full-access");
    let stream = h.create("Author", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let agent = Actor::Agent {
        session_id: session.id,
    };
    let create_draft = || {
        let ActionOutcome::WorkflowSaved { workflow } = h
            .dispatch(Action::CreateWorkflow {
                repository_id: Some(fixture.repository),
                time_zone: "UTC".to_owned(),
            })
            .unwrap()
        else {
            panic!("expected WorkflowSaved");
        };
        workflow
    };
    let edit_as = |actor, wf: &mergetray_core::workflows::Workflow, provider, policy, level| {
        h.core.dispatch(
            actor,
            Action::EditWorkflow {
                expected_revision: wf.revision,
                definition: full_access_test_definition(
                    wf.definition.id,
                    fixture.repository,
                    provider,
                    policy,
                    level,
                ),
            },
        )
    };

    for preference in [
        AgentPreference::DefaultAgent {
            provider: SessionProvider::ClaudeCode,
        },
        AgentPreference::ApprovalLevel {
            provider: SessionProvider::Codex,
            level: Some(ApprovalLevel::CodexFullAccess),
        },
        AgentPreference::ApprovalLevel {
            provider: SessionProvider::Antigravity,
            level: Some(ApprovalLevel::AntigravityFullAccess),
        },
    ] {
        let _saved = h
            .dispatch(Action::SetAgentPreference { preference })
            .unwrap();
    }

    // 1. Ordinary Codex (explicit or via provider: None even when default_agent is ClaudeCode)
    //    with approval_level: None can inherit CodexFullAccess.
    let wf = create_draft();
    for provider in [Some(SessionProvider::Codex), None] {
        let err = edit_as(agent, &wf, provider, ExecutionPolicy::Ordinary, None).unwrap_err();
        assert!(
            matches!(err, CoreError::WorkflowApprovalRequired(_)),
            "expected WorkflowApprovalRequired, got {err:?}"
        );
        assert!(err.to_string().contains("Full access"), "{err}");
    }
    let _human = edit_as(Actor::Human, &wf, None, ExecutionPolicy::Ordinary, None).unwrap();
    let err = h
        .core
        .dispatch(
            agent,
            Action::EnableWorkflow {
                workflow_id: wf.definition.id,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::WorkflowApprovalRequired(_)),
        "expected WorkflowApprovalRequired, got {err:?}"
    );
    assert!(err.to_string().contains("Full access"), "{err}");

    // 2. Codex WorktreeOnly with approval_level: None does NOT inherit CodexFullAccess.
    let safe_wf = create_draft();
    let _ok = edit_as(
        agent,
        &safe_wf,
        Some(SessionProvider::Codex),
        ExecutionPolicy::WorktreeOnly,
        None,
    )
    .unwrap();

    // 3. Antigravity WorktreeOnly with approval_level: None does NOT inherit AntigravityFullAccess
    //    while allow_automatic_full_access is off.
    let agy_default_wf = create_draft();
    let _ok = edit_as(
        agent,
        &agy_default_wf,
        Some(SessionProvider::Antigravity),
        ExecutionPolicy::WorktreeOnly,
        None,
    )
    .unwrap();

    // 4. Once allow_automatic_full_access is on, Antigravity WorktreeOnly with
    //    approval_level: None inherits AntigravityFullAccess, while an explicit AntigravityAuto
    //    opt-out is still allowed.
    let mut settings = h.core.settings().unwrap();
    settings.allow_automatic_full_access = true;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let agy_wf = create_draft();
    let err = edit_as(
        agent,
        &agy_wf,
        Some(SessionProvider::Antigravity),
        ExecutionPolicy::WorktreeOnly,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(err, CoreError::WorkflowApprovalRequired(_)),
        "expected WorkflowApprovalRequired, got {err:?}"
    );
    assert!(err.to_string().contains("Full access"), "{err}");
    let _ok = edit_as(
        agent,
        &agy_wf,
        Some(SessionProvider::Antigravity),
        ExecutionPolicy::WorktreeOnly,
        Some(ApprovalLevel::AntigravityAuto),
    )
    .unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end MCP test exercises list, inspect, create, dry-run preview, edit approval, link with overrides, and archive"
)]
fn agent_manages_shared_nodes_through_mcp() {
    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    let fixture = h.register_clone("shared-nodes-mcp");
    let root = h.create("Oracle", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("shared-nodes.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let call = |name, args: Value| body(&tool(&socket, token, name, &args));

    // 1. List and inspect existing seeded shared nodes (with workflow & step references).
    let initial = call("list_shared_nodes", json!({}));
    let initial_nodes = initial.as_array().unwrap();
    assert!(!initial_nodes.is_empty());
    let first_id = initial_nodes[0]["node"]["id"].clone();
    let inspected = call("get_shared_node", json!({"nodeId": first_id}));
    assert_eq!(inspected["node"]["id"], first_id);
    if let Some(usage) = inspected["usedBy"].as_array().and_then(|u| u.first()) {
        assert!(usage["stepId"].as_str().is_some_and(|s| !s.is_empty()));
    }

    // 2. Create a new shared node directly (no approval needed).
    let settings = json!({
        "name": "Shared Open PR",
        "provider": "codex",
        "model": "gpt-5",
        "effort": "medium",
        "instructions": "Open a pull request with a clear summary.",
        "executionPolicy": {"kind": "worktree_only"},
        "outputs": []
    });
    let created = call("create_shared_node", json!({"settings": settings}));
    let node_id = created["node"]["id"].clone();
    assert_eq!(created["node"]["revision"], 1);

    // 3. Dry-run preview on an unused shared node does not persist changes.
    let mut updated_settings = settings.clone();
    updated_settings["instructions"] = json!("Open a pull request with a concise summary.");
    let preview = call(
        "edit_shared_node",
        json!({
            "nodeId": node_id,
            "expectedRevision": 1,
            "settings": updated_settings,
            "dryRun": true
        }),
    );
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["currentRevision"], 1);
    assert_eq!(preview["nextRevision"], 2);
    assert_eq!(preview["requiresApproval"], false);
    assert!(preview["changes"]["instructions"].is_object());
    assert_eq!(
        call("get_shared_node", json!({"nodeId": node_id}))["node"]["revision"],
        1
    );

    // 4. Editing an unused shared node applies immediately.
    let edited = call(
        "edit_shared_node",
        json!({
            "nodeId": node_id,
            "expectedRevision": 1,
            "settings": updated_settings
        }),
    );
    assert_eq!(edited["node"]["revision"], 2);

    // 5. Link a standalone agent step in a draft workflow, preserving agent & model overrides.
    let draft = call(
        "create_workflow",
        json!({"repositoryId": fixture.repository, "timeZone": "UTC"}),
    );
    let wf_id = draft["workflow"]["definition"]["id"].clone();
    let mut wf_def = draft["workflow"]["definition"].clone();
    wf_def["name"] = json!("Standalone routine");
    wf_def["nodes"][0]["body"]["source"] = json!({
        "kind": "schedule",
        "schedule": {"kind": "interval", "minutes": 15},
        "timeZone": "UTC"
    });
    wf_def["nodes"].as_array_mut().unwrap().push(json!({
        "id": "open_pr",
        "label": "Local Open PR",
        "body": {
            "kind": "agent_task",
            "instructions": "Old local instructions",
            "provider": "claude_code",
            "model": "sonnet",
            "effort": "high",
            "executionPolicy": {"kind": "worktree_only"},
            "outputs": []
        }
    }));
    wf_def["edges"] = json!([
        {"id": "e1", "from": "trigger", "port": "next", "to": "open_pr"},
        {"id": "e2", "from": "open_pr", "port": "next", "to": "end"}
    ]);
    let _saved_wf = call(
        "edit_workflow",
        json!({"expectedRevision": 1, "definition": wf_def}),
    );
    let linked = call(
        "link_workflow_step_to_shared_node",
        json!({
            "workflowId": wf_id,
            "expectedRevision": 2,
            "stepId": "open_pr",
            "sharedNodeId": node_id,
            "preserveOverrides": ["agent", "model"]
        }),
    );
    assert_eq!(linked["workflow"]["revision"], 3);
    // Edges are preserved.
    assert_eq!(
        linked["workflow"]["definition"]["edges"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let step = linked["workflow"]["definition"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "open_pr")
        .unwrap();
    assert_eq!(step["shared"]["nodeId"], node_id);
    assert_eq!(step["shared"]["overrides"], json!(["agent", "model"]));
    assert_eq!(step["label"], "Shared Open PR");
    assert_eq!(
        step["body"]["instructions"],
        "Open a pull request with a concise summary."
    );
    assert_eq!(step["body"]["provider"], "claude_code");
    assert_eq!(step["body"]["model"], "sonnet");

    let original = &linked["workflow"]["definition"];
    let mut full_access = original.clone();
    let agent = &mut full_access["nodes"][2]["body"];
    agent["provider"] = json!("codex");
    agent["model"] = json!("gpt-5");
    agent["approvalLevel"] = json!("codex_full_access");
    let edit_draft = |expected_revision, definition: &Value| {
        h.dispatch(Action::EditWorkflow {
            expected_revision,
            definition: serde_json::from_value(definition.clone()).unwrap(),
        })
        .unwrap()
    };
    let _changed = edit_draft(3, &full_access);
    let full_access_preview = call(
        "edit_shared_node",
        json!({
            "nodeId": node_id,
            "expectedRevision": 2,
            "settings": settings,
            "dryRun": true
        }),
    );
    assert_eq!(full_access_preview["requiresApproval"], true);
    assert_eq!(full_access_preview["usesFullAccess"], true);
    let full_access_req = call(
        "edit_shared_node",
        json!({"nodeId": node_id, "expectedRevision": 2, "settings": settings}),
    );
    assert_eq!(full_access_req["status"], "approval_required");
    assert!(
        full_access_req["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("Full access")),
        "{full_access_req}"
    );
    let full_access_approval_id =
        serde_json::from_value(full_access_req["approvalId"].clone()).unwrap();
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id: full_access_approval_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    assert_eq!(
        call("get_shared_node", json!({"nodeId": node_id}))["node"]["revision"],
        2
    );
    let _restored = edit_draft(4, original);

    // 6. Archiving is refused while the unarchived workflow references the node.
    let archive_refused = tool(
        &socket,
        token,
        "archive_shared_node",
        &json!({"nodeId": node_id}),
    );
    assert_eq!(archive_refused["result"]["isError"], true);

    // 7. Enable the workflow (via human approval), then edit the shared node -> requires approval!
    let enable_req = call("enable_workflow", json!({"workflowId": wf_id}));
    assert_eq!(enable_req["status"], "approval_required");
    let enable_approval_id = serde_json::from_value(enable_req["approvalId"].clone()).unwrap();
    let _enabled = h
        .dispatch(Action::ResolveApproval {
            approval_id: enable_approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();

    updated_settings["instructions"] = json!("Open a pull request and list tests run.");
    let enabled_preview = call(
        "edit_shared_node",
        json!({
            "nodeId": node_id,
            "expectedRevision": 2,
            "settings": updated_settings,
            "dryRun": true
        }),
    );
    assert_eq!(enabled_preview["requiresApproval"], true);
    assert_eq!(enabled_preview["affectedWorkflows"][0]["stepId"], "open_pr");

    let edit_req = call(
        "edit_shared_node",
        json!({
            "nodeId": node_id,
            "expectedRevision": 2,
            "settings": updated_settings
        }),
    );
    assert_eq!(edit_req["status"], "approval_required");
    let edit_approval_id = serde_json::from_value(edit_req["approvalId"].clone()).unwrap();
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: edit_approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let after_edit = call("get_shared_node", json!({"nodeId": node_id}));
    assert_eq!(after_edit["node"]["revision"], 3);
    assert_eq!(
        after_edit["node"]["settings"]["instructions"],
        "Open a pull request and list tests run."
    );

    // 8. Archive the workflow, then archive the shared node.
    let _archived_wf = call("archive_workflow", json!({"workflowId": wf_id}));
    let archived = call("archive_shared_node", json!({"nodeId": node_id}));
    assert!(archived["node"]["archivedAt"].is_number());
    // Active list omits archived node, while get_shared_node still returns it.
    let active_list = call("list_shared_nodes", json!({}));
    assert!(
        !active_list
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["node"]["id"] == node_id)
    );
    let inspected_archived = call("get_shared_node", json!({"nodeId": node_id}));
    assert!(inspected_archived["node"]["archivedAt"].is_number());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end Oracle MCP test verifies Semi-automatic workflow and shared-node edits with Full access require and apply on approval"
)]
fn oracle_edits_semi_automatic_workflow_with_full_access_via_human_approval() {
    use mergetray_core::sessions::{ApprovalKind, ApprovalLevel};
    use mergetray_core::settings::{AgentPreference, AlphaFeature};

    let h = harness();
    let mut settings = h.core.settings().unwrap();
    settings.alpha_features.push(AlphaFeature::Oracle);
    settings.allow_automatic_full_access = true;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    for preference in [
        AgentPreference::ApprovalLevel {
            provider: SessionProvider::Codex,
            level: Some(ApprovalLevel::CodexFullAccess),
        },
        AgentPreference::ApprovalLevel {
            provider: SessionProvider::Antigravity,
            level: Some(ApprovalLevel::AntigravityFullAccess),
        },
    ] {
        let _saved = h
            .dispatch(Action::SetAgentPreference { preference })
            .unwrap();
    }

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (session, _) = h.start_session(oracle_id, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("oracle-semi-edit.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let call = |name, args: Value| body(&tool(&socket, token, name, &args));

    // Find the shipped Semi-automatic workflow (enabled, with automatic steps, and Full access via settings).
    let stream_workflows = call("list_stream_workflows", json!({}));
    let semi = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["definition"]["name"] == "Semi-automatic")
        .expect("Semi-automatic should be listed");
    let semi_id: WorkflowId = serde_json::from_value(semi["definition"]["id"].clone()).unwrap();
    let initial_revision = semi["revision"].as_u64().unwrap();

    // Invalid edits still fail validation before creating any approval request.
    let mut invalid_def = semi["definition"].clone();
    invalid_def["edges"] = json!([]);
    let invalid_resp = tool(
        &socket,
        token,
        "edit_workflow",
        &json!({
            "expectedRevision": initial_revision,
            "definition": invalid_def,
        }),
    );
    assert_eq!(invalid_resp["result"]["isError"], true, "{invalid_resp}");
    assert!(h.session(session.id).approvals.is_empty());

    // Valid edit to Semi-automatic (turning a PR state action automatic + overriding Build's agent)
    // requests explicit human approval instead of hard-blocking.
    let mut proposed = semi["definition"].clone();
    proposed["attached"]["stateActions"][0]["automatic"] = json!(true);
    for node in proposed["nodes"].as_array_mut().unwrap() {
        if node["id"] == "build" {
            node["body"]["provider"] = json!("codex");
            node["body"]["model"] = json!("gpt-5");
        }
    }
    let edit_req = call(
        "edit_workflow",
        json!({
            "expectedRevision": initial_revision,
            "definition": proposed,
        }),
    );
    assert_eq!(edit_req["status"], "approval_required", "{edit_req}");
    assert!(
        edit_req["reason"]
            .as_str()
            .is_some_and(|r| r.contains("Semi-automatic") && r.contains("Full access")),
        "{edit_req}"
    );
    assert!(
        edit_req["summary"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.contains("Full access")),
        "{edit_req}"
    );
    assert!(
        edit_req["message"].as_str().is_some_and(|m| !m.is_empty()),
        "{edit_req}"
    );

    let approval_id = serde_json::from_value(edit_req["approvalId"].clone()).unwrap();
    let pending = h
        .session(session.id)
        .approvals
        .into_iter()
        .find(|a| a.id == approval_id)
        .expect("approval should exist on Oracle session");
    assert_eq!(pending.kind, ApprovalKind::WorkflowChange);
    assert_eq!(pending.status, ApprovalStatus::Pending);
    assert!(
        pending
            .request
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("Semi-automatic") && r.contains("Full access")),
        "{:?}",
        pending.request
    );
    assert!(
        pending
            .request
            .command
            .as_deref()
            .is_some_and(|c| !c.is_empty()),
        "expected readable change summary on approval card: {:?}",
        pending.request
    );

    // Workflow stays unchanged until the person decides.
    assert_eq!(
        u64::from(h.core.workflow(semi_id).unwrap().workflow.revision),
        initial_revision
    );

    // Declining keeps Semi-automatic unchanged.
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    assert_eq!(
        u64::from(h.core.workflow(semi_id).unwrap().workflow.revision),
        initial_revision
    );

    // Re-proposing and approving applies the edit and updates the approved revision.
    let retry_req = call(
        "edit_workflow",
        json!({
            "expectedRevision": initial_revision,
            "definition": proposed,
        }),
    );
    assert_eq!(retry_req["status"], "approval_required", "{retry_req}");
    let approval_id = serde_json::from_value(retry_req["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();

    let updated_list = call("list_stream_workflows", json!({}));
    let updated_semi = updated_list
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["definition"]["id"] == semi["definition"]["id"])
        .unwrap();
    assert_eq!(
        updated_semi["revision"].as_u64().unwrap(),
        initial_revision + 1
    );
    assert_eq!(
        updated_semi["approvedRevision"].as_u64().unwrap(),
        initial_revision + 1
    );
    assert_eq!(
        updated_semi["definition"]["attached"]["stateActions"][0]["automatic"],
        true
    );

    // Editing a shared node linked to Semi-automatic also requests approval instead of hard-blocking.
    let shared_nodes = call("list_shared_nodes", json!({}));
    let build_node = shared_nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| {
            entry["usedBy"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["workflowId"] == semi["definition"]["id"] && u["stepId"] == "build")
        })
        .expect("Build shared node used by Semi-automatic");
    let build_node_id = build_node["node"]["id"].clone();
    let build_node_rev = build_node["node"]["revision"].as_u64().unwrap();
    let mut new_settings = build_node["node"]["settings"].clone();
    new_settings["instructions"] =
        json!("Build the intent cleanly, run focused tests, and leave changes uncommitted.");

    let dry_run = call(
        "edit_shared_node",
        json!({
            "nodeId": build_node_id,
            "expectedRevision": build_node_rev,
            "settings": new_settings,
            "dryRun": true,
        }),
    );
    assert_eq!(dry_run["requiresApproval"], true, "{dry_run}");
    assert_eq!(dry_run["usesFullAccess"], true, "{dry_run}");

    let node_req = call(
        "edit_shared_node",
        json!({
            "nodeId": build_node_id,
            "expectedRevision": build_node_rev,
            "settings": new_settings,
        }),
    );
    assert_eq!(node_req["status"], "approval_required", "{node_req}");
    assert!(
        node_req["reason"]
            .as_str()
            .is_some_and(|r| r.contains("Full access")),
        "{node_req}"
    );
    let node_approval_id = serde_json::from_value(node_req["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: node_approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let after_node = call("get_shared_node", json!({"nodeId": build_node_id}));
    assert_eq!(
        after_node["node"]["revision"].as_u64().unwrap(),
        build_node_rev + 1
    );
    assert_eq!(
        after_node["node"]["settings"]["instructions"],
        "Build the intent cleanly, run focused tests, and leave changes uncommitted."
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies draft/enable Full-access approval flow and stale Full-access escalation guard"
)]
fn agent_edits_and_enables_full_access_routine_via_approval_and_catches_escalation() {
    use mergetray_core::sessions::ApprovalLevel;
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    h.enable_cross_stream_and_automation_mcp();
    h.set_automatic_full_access(false);
    let fixture = h.register_clone("full-access-routine-approval");
    let root = h.create("Author", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let params = sessions::thread_start_params(&session);
    let token = &external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("full-access-routine.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let call = |name, args: Value| body(&tool(&socket, token, name, &args));

    // 1. Draft a WorktreeOnly Antigravity routine while allow_automatic_full_access is off (no Full access yet).
    let created = call(
        "create_workflow",
        json!({"repositoryId": fixture.repository, "timeZone": "UTC"}),
    );
    let wf_id: WorkflowId =
        serde_json::from_value(created["workflow"]["definition"]["id"].clone()).unwrap();
    let def = full_access_test_definition(
        wf_id,
        fixture.repository,
        Some(SessionProvider::Antigravity),
        ExecutionPolicy::WorktreeOnly,
        None,
    );
    let drafted = call(
        "edit_workflow",
        json!({"expectedRevision": 1, "definition": def}),
    );
    assert_eq!(drafted["workflow"]["revision"], 2);

    // Propose enabling while allow_automatic_full_access is OFF (card does NOT warn about Full access).
    let enable_before = call("enable_workflow", json!({"workflowId": wf_id}));
    assert_eq!(enable_before["status"], "approval_required");
    assert!(
        !enable_before["reason"]
            .as_str()
            .is_some_and(|r| r.contains("Full access")),
        "{enable_before}"
    );
    let stale_enable_id = serde_json::from_value(enable_before["approvalId"].clone()).unwrap();

    // Now turn ON allow_automatic_full_access -> the workflow now uses Full access!
    // Accepting the earlier approval card must be refused so the person sees the Full access warning.
    let mut settings = h.core.settings().unwrap();
    settings.allow_automatic_full_access = true;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let escalated = h
        .dispatch(Action::ResolveApproval {
            approval_id: stale_enable_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap_err();
    assert!(
        escalated.to_string().contains("changed since"),
        "{escalated}"
    );
    assert_eq!(
        h.core.workflow(wf_id).unwrap().workflow.state,
        WorkflowState::Draft
    );
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id: stale_enable_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();

    // Re-requesting enable_workflow now succeeds with a Full access approval card and enables on Accept.
    let enable_after = call("enable_workflow", json!({"workflowId": wf_id}));
    assert_eq!(enable_after["status"], "approval_required");
    assert!(
        enable_after["reason"]
            .as_str()
            .is_some_and(|r| r.contains("Full access")),
        "{enable_after}"
    );
    let fresh_enable_id = serde_json::from_value(enable_after["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: fresh_enable_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    assert_eq!(
        h.core.workflow(wf_id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    // 2. Editing a Draft routine to use explicit Full access requests approval instead of failing.
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap();
    let created_draft = call(
        "create_workflow",
        json!({"repositoryId": fixture.repository, "timeZone": "UTC"}),
    );
    let draft_workflow_id: WorkflowId =
        serde_json::from_value(created_draft["workflow"]["definition"]["id"].clone()).unwrap();
    let draft_def = full_access_test_definition(
        draft_workflow_id,
        fixture.repository,
        Some(SessionProvider::Codex),
        ExecutionPolicy::Ordinary,
        Some(ApprovalLevel::CodexFullAccess),
    );
    let edit_draft_req = call(
        "edit_workflow",
        json!({"expectedRevision": 1, "definition": draft_def}),
    );
    assert_eq!(
        edit_draft_req["status"], "approval_required",
        "{edit_draft_req}"
    );
    assert!(
        edit_draft_req["reason"]
            .as_str()
            .is_some_and(|r| r.contains("Full access")),
        "{edit_draft_req}"
    );
    let edit_draft_approval_id =
        serde_json::from_value(edit_draft_req["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: edit_draft_approval_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    assert_eq!(
        h.core
            .workflow(draft_workflow_id)
            .unwrap()
            .workflow
            .revision,
        2
    );
}
