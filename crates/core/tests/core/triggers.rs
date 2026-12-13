//! Triggers: definitions created with their first source, deliveries that
//! prove themselves through a source and are deduplicated per trigger,
//! automations that run on matched deliveries, the loopback HTTP port, and
//! the migration that turned webhook listeners into triggers.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};

use mergetray_core::ids::{TriggerId, TriggerSourceId};
use mergetray_core::triggers::sources::http::{HttpServer, signature};
use mergetray_core::triggers::sources::{
    DeliveryId, GithubWatch, HttpAuth, SourceDefinition, SourceSummary, TriggerSource,
    TriggerSourceInput,
};
use mergetray_core::triggers::{
    DeliveryStatus, MatchRule, Trigger, TriggerBinding, TriggerDefinition,
};

use super::*;

pub(super) const SECRET: &str = "a-shared-secret-of-some-length";

pub(super) fn named(name: &str) -> TriggerDefinition {
    TriggerDefinition {
        name: name.to_owned(),
        match_rule: None,
        bindings: Vec::new(),
    }
}

pub(super) fn http(auth: HttpAuth, delivery_id: DeliveryId) -> TriggerSourceInput {
    TriggerSourceInput {
        definition: SourceDefinition::Http { auth, delivery_id },
        secret: Some(SECRET.to_owned()),
        include_existing: false,
    }
}

pub(super) fn link() -> TriggerSourceInput {
    TriggerSourceInput {
        definition: SourceDefinition::Link,
        secret: Some(SECRET.to_owned()),
        include_existing: false,
    }
}

pub(super) fn github(
    repository_id: RepositoryId,
    watch: GithubWatch,
    include_existing: bool,
) -> TriggerSourceInput {
    TriggerSourceInput {
        definition: SourceDefinition::Github {
            repository_id,
            watch,
        },
        secret: None,
        include_existing,
    }
}

pub(super) fn grafana() -> TriggerDefinition {
    TriggerDefinition {
        name: "Grafana alerts".to_owned(),
        match_rule: Some(MatchRule::Equals {
            path: "status".to_owned(),
            equals: "firing".to_owned(),
        }),
        bindings: vec![TriggerBinding {
            path: "alerts[0].labels.alertname".to_owned(),
            variable: "alert_name".to_owned(),
        }],
    }
}

pub(super) fn grafana_http() -> TriggerSourceInput {
    http(
        HttpAuth::Bearer,
        DeliveryId::BodyPath {
            path: "groupKey".to_owned(),
        },
    )
}

fn github_webhooks() -> TriggerSourceInput {
    http(
        HttpAuth::Hmac {
            header: "X-Hub-Signature-256".to_owned(),
        },
        DeliveryId::Header {
            name: "X-GitHub-Delivery".to_owned(),
        },
    )
}

fn alert(group: &str, status: &str) -> String {
    serde_json::json!({
        "groupKey": group,
        "status": status,
        "alerts": [{"labels": {"alertname": "Latency"}}],
    })
    .to_string()
}

fn bearer(token: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("authorization".to_owned(), format!("Bearer {token}"))])
}

impl Harness {
    pub(super) fn create_trigger(
        &self,
        definition: TriggerDefinition,
        source: TriggerSourceInput,
    ) -> Result<Trigger, CoreError> {
        match self.dispatch(Action::CreateTrigger { definition, source })? {
            ActionOutcome::TriggerSaved { trigger } => Ok(*trigger),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn edit_trigger(
        &self,
        trigger_id: TriggerId,
        definition: TriggerDefinition,
    ) -> Result<Trigger, CoreError> {
        match self.dispatch(Action::EditTrigger {
            trigger_id,
            definition,
        })? {
            ActionOutcome::TriggerSaved { trigger } => Ok(*trigger),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn source_action(&self, action: Action) -> Result<TriggerSource, CoreError> {
        match self.dispatch(action)? {
            ActionOutcome::TriggerSourceSaved { source }
            | ActionOutcome::TriggerSourceDeleted { source } => Ok(*source),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn save_source(
        &self,
        trigger_id: TriggerId,
        source_id: Option<TriggerSourceId>,
        source: TriggerSourceInput,
    ) -> Result<TriggerSource, CoreError> {
        self.source_action(Action::SaveTriggerSource {
            trigger_id,
            source_id,
            source,
        })
    }

    pub(super) fn sources_of(&self, trigger_id: TriggerId) -> Vec<SourceSummary> {
        self.core
            .list_triggers()
            .unwrap()
            .into_iter()
            .find(|summary| summary.trigger.id == trigger_id)
            .unwrap()
            .sources
    }

    /// The trigger's oldest source.
    pub(super) fn first_source(&self, trigger_id: TriggerId) -> TriggerSource {
        self.sources_of(trigger_id).remove(0).source
    }

    /// A delivery through a source that presents a secret.
    pub(super) fn deliver(
        &self,
        source: &TriggerSource,
        headers: BTreeMap<String, String>,
        body: &str,
    ) -> (DeliveryStatus, Option<String>) {
        match self
            .core
            .dispatch(
                Actor::External {
                    trigger_id: source.trigger_id,
                    source_id: source.id,
                },
                Action::ReceiveExternalEvent {
                    trigger_id: source.trigger_id,
                    source_id: source.id,
                    headers,
                    body: body.to_owned(),
                    external_id: None,
                },
            )
            .unwrap()
        {
            ActionOutcome::ExternalEventReceived { status, detail, .. } => (status, detail),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn outcome_kinds(&self) -> Vec<String> {
        self.core
            .action_log(100)
            .unwrap()
            .into_iter()
            .filter_map(|record| record.outcome)
            .filter_map(|outcome| {
                outcome
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .collect()
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario covers validation, atomic creation, logging, the actor policy, and deletion"
)]
fn triggers_are_created_with_their_first_source_checked_and_logged() {
    let h = harness();
    let mut no_secret = grafana_http();
    no_secret.secret = None;
    let missing = h.create_trigger(grafana(), no_secret).unwrap_err();
    assert!(missing.to_string().contains("needs a secret"), "{missing}");
    let mut short = grafana_http();
    short.secret = Some("short".to_owned());
    let short = h.create_trigger(grafana(), short).unwrap_err();
    assert!(short.to_string().contains("16"), "{short}");
    let mut shadowing = grafana();
    shadowing.bindings[0].variable = "pr_title".to_owned();
    assert!(h.create_trigger(shadowing, grafana_http()).is_err());
    let mut no_path = grafana();
    no_path.match_rule = Some(MatchRule::Equals {
        path: "$.".to_owned(),
        equals: "firing".to_owned(),
    });
    assert!(h.create_trigger(no_path, grafana_http()).is_err());
    // A bad source leaves no trigger behind.
    let unregistered = github(
        RepositoryId::generate(),
        GithubWatch::ReleasePublished,
        false,
    );
    let error = h
        .create_trigger(named("Releases"), unregistered)
        .unwrap_err();
    assert!(
        error.to_string().contains("registered repository"),
        "{error}"
    );
    assert!(h.core.list_triggers().unwrap().is_empty());

    let trigger = h.create_trigger(grafana(), grafana_http()).unwrap();
    assert_eq!(trigger.definition, grafana());
    let summary = &h.core.list_triggers().unwrap()[0];
    assert_eq!(summary.sources.len(), 1);
    let source = &summary.sources[0];
    assert_eq!(source.description, "Webhook");
    assert_eq!(source.url, None, "no loopback server in this test");
    assert_eq!(source.source.poll, None, "MergeTray doesn't poll HTTP");
    assert_eq!(
        summary
            .variables
            .iter()
            .map(|v| v.name.as_str())
            .collect::<Vec<_>>(),
        ["alert_name"]
    );

    let mut renamed = grafana();
    renamed.name = "  Grafana  ".to_owned();
    let edited = h.edit_trigger(trigger.id, renamed).unwrap();
    assert_eq!(edited.definition.name, "Grafana");

    let created = h.log("create_trigger");
    assert_eq!(created.len(), 6);
    assert!(
        created
            .iter()
            .all(|record| record.actor == ActorKind::Human)
    );
    assert!(created.iter().any(|record| {
        record.status == ActionStatus::Succeeded
            && record.arguments["source"]["secret"] == "[redacted]"
    }));
    assert!(
        h.core
            .action_log(100)
            .unwrap()
            .iter()
            .all(|record| !record.arguments.to_string().contains(SECRET)),
        "secrets stay out of the action log"
    );
    assert_eq!(h.log("edit_trigger")[0].status, ActionStatus::Succeeded);
    assert!(h.outcome_kinds().iter().any(|kind| kind == "trigger_saved"));

    // A trigger's sources deliver only for themselves, and only deliver.
    let source = source.source.clone();
    let other = h.create_trigger(named("Other"), link()).unwrap();
    let other_source = h.first_source(other.id);
    let receive = Action::ReceiveExternalEvent {
        trigger_id: trigger.id,
        source_id: source.id,
        headers: bearer(SECRET),
        body: alert("g2", "firing"),
        external_id: None,
    };
    assert!(h.dispatch(receive.clone()).is_err(), "not a person");
    let elsewhere = h
        .core
        .dispatch(
            Actor::External {
                trigger_id: other.id,
                source_id: other_source.id,
            },
            receive.clone(),
        )
        .unwrap_err();
    assert!(elsewhere.to_string().contains("own source"), "{elsewhere}");
    let mismatched = h.core.dispatch(
        Actor::External {
            trigger_id: other.id,
            source_id: source.id,
        },
        Action::ReceiveExternalEvent {
            trigger_id: other.id,
            source_id: source.id,
            headers: bearer(SECRET),
            body: "{}".to_owned(),
            external_id: None,
        },
    );
    assert!(
        mismatched
            .unwrap_err()
            .to_string()
            .contains("another trigger")
    );
    assert!(
        h.core
            .dispatch(
                Actor::External {
                    trigger_id: trigger.id,
                    source_id: source.id,
                },
                Action::DeleteTrigger {
                    trigger_id: trigger.id
                }
            )
            .is_err()
    );

    // Deleting a trigger takes its sources with it.
    let deleted = h
        .dispatch(Action::DeleteTrigger {
            trigger_id: other.id,
        })
        .unwrap();
    assert!(matches!(deleted, ActionOutcome::TriggerDeleted { .. }));
    let remaining = h.core.list_triggers().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].trigger.id, trigger.id);
    let gone = h
        .dispatch(Action::PauseTriggerSource {
            source_id: other_source.id,
        })
        .unwrap_err();
    assert!(gone.to_string().contains("does not exist"), "{gone}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one delivery history covers proof, dedupe, matching, the list, and the action log"
)]
fn http_deliveries_authenticate_deduplicate_and_match() {
    let h = harness();
    let mut labels = named("GitHub labels");
    labels.match_rule = Some(MatchRule::Equals {
        path: "action".to_owned(),
        equals: "labeled".to_owned(),
    });
    let trigger = h.create_trigger(labels, github_webhooks()).unwrap();
    let source = h.first_source(trigger.id);
    let labeled = r#"{"action":"labeled","label":{"name":"bug"}}"#;
    let headers = |delivery: &str, signature: &str| {
        BTreeMap::from([
            ("x-github-delivery".to_owned(), delivery.to_owned()),
            ("x-hub-signature-256".to_owned(), signature.to_owned()),
        ])
    };
    let signed = format!("sha256={}", signature(SECRET, labeled));

    let (status, detail) = h.deliver(
        &source,
        headers("d-1", &signature("wrong secret!!!!!!", labeled)),
        labeled,
    );
    assert_eq!(status, DeliveryStatus::Rejected);
    assert!(detail.unwrap().contains("doesn't match"));
    let (status, detail) = h.deliver(&source, BTreeMap::new(), labeled);
    assert_eq!(status, DeliveryStatus::Rejected);
    assert!(detail.unwrap().contains("missing"));

    assert_eq!(
        h.deliver(&source, headers("d-1", &signed), labeled).0,
        DeliveryStatus::Accepted
    );
    assert_eq!(
        h.deliver(&source, headers("d-1", &signed), labeled).0,
        DeliveryStatus::Duplicate,
        "a repeat is reported, not an error"
    );
    let opened = r#"{"action":"opened"}"#;
    let (status, _) = h.deliver(&source, headers("d-2", &signature(SECRET, opened)), opened);
    assert_eq!(status, DeliveryStatus::Unmatched);

    let deliveries = h.core.trigger_deliveries(trigger.id, 20).unwrap();
    let statuses: Vec<_> = deliveries.iter().map(|delivery| delivery.status).collect();
    assert_eq!(
        statuses,
        [
            Some(DeliveryStatus::Unmatched),
            Some(DeliveryStatus::Duplicate),
            Some(DeliveryStatus::Accepted),
            Some(DeliveryStatus::Rejected),
            Some(DeliveryStatus::Rejected),
        ]
    );
    let accepted = &deliveries[2];
    assert_eq!(accepted.external_id.as_deref(), Some("d-1"));
    assert_eq!(accepted.source_id, Some(source.id));
    let Some(EventPayload::ExternalEventReceived {
        matched,
        payload,
        source_id,
        ..
    }) = accepted.event.as_ref().map(|event| &event.payload)
    else {
        panic!("accepted deliveries are recorded");
    };
    assert!(*matched);
    assert_eq!(*source_id, source.id);
    assert_eq!(payload["label"]["name"], "bug");
    assert!(matches!(
        deliveries[0].event.as_ref().map(|event| &event.payload),
        Some(EventPayload::ExternalEventReceived { matched: false, .. })
    ));
    assert!(deliveries[1].event.is_none() && deliveries[3].event.is_none());

    let receipts = h.log("receive_external_event");
    assert_eq!(receipts.len(), 5);
    for record in receipts {
        assert_eq!(record.actor, ActorKind::External);
        assert_eq!(record.actor_trigger_id, Some(trigger.id));
        assert_eq!(record.actor_source_id, Some(source.id));
        assert_eq!(record.status, ActionStatus::Succeeded);
        let arguments = record.arguments.to_string();
        assert!(!arguments.contains("labeled") && !arguments.contains("sha256="));
    }

    // Without the configured identity, the body's hash dedupes.
    let hashed = h
        .create_trigger(
            grafana(),
            http(
                HttpAuth::Bearer,
                DeliveryId::Header {
                    name: "X-Missing".to_owned(),
                },
            ),
        )
        .unwrap();
    let hashed = h.first_source(hashed.id);
    let body = alert("g", "firing");
    assert_eq!(
        h.deliver(&hashed, bearer(SECRET), &body).0,
        DeliveryStatus::Accepted
    );
    assert_eq!(
        h.deliver(&hashed, bearer(SECRET), &body).0,
        DeliveryStatus::Duplicate
    );
    assert_eq!(
        h.deliver(&hashed, bearer("not-the-secret-at-all"), &body).0,
        DeliveryStatus::Rejected
    );
}

fn post(address: std::net::SocketAddr, path: &str, headers: &[(&str, &str)], body: &str) -> String {
    let headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    request(
        address,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn request(address: std::net::SocketAddr, text: &str) -> String {
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream.write_all(text.as_bytes()).unwrap();
    let mut response = String::new();
    let _read = stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn the_loopback_port_accepts_deliveries_for_http_sources() {
    let h = harness();
    let trigger = h.create_trigger(grafana(), grafana_http()).unwrap();
    let source = h.first_source(trigger.id);
    let link_source = h.save_source(trigger.id, None, link()).unwrap();
    let server = HttpServer::start(h.core.clone(), 0).unwrap();
    let address = server.address();
    assert!(address.ip().is_loopback());
    let sources = h.sources_of(trigger.id);
    assert_eq!(
        sources[0].url.as_deref(),
        Some(format!("http://{address}/hooks/{}", source.id).as_str())
    );
    assert_eq!(sources[1].url, None, "only HTTP sources have a URL");

    let auth = format!("Bearer {SECRET}");
    let path = format!("/hooks/{}", source.id);
    let accepted = post(
        address,
        &path,
        &[("Authorization", &auth)],
        &alert("g1", "firing"),
    );
    assert!(accepted.starts_with("HTTP/1.1 200"), "{accepted}");
    assert!(accepted.contains(r#""status":"accepted""#), "{accepted}");
    let duplicate = post(
        address,
        &path,
        &[("Authorization", &auth)],
        &alert("g1", "firing"),
    );
    assert!(duplicate.contains(r#""status":"duplicate""#), "{duplicate}");
    let rejected = post(
        address,
        &path,
        &[("Authorization", "Bearer not-the-secret-at-all")],
        &alert("g2", "firing"),
    );
    assert!(rejected.starts_with("HTTP/1.1 401"), "{rejected}");
    let unknown = post(
        address,
        &format!("/hooks/{}", TriggerSourceId::generate()),
        &[("Authorization", &auth)],
        "{}",
    );
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
    // Only HTTP sources are on the port; a link source isn't, token or not.
    let not_http = post(
        address,
        &format!("/hooks/{}", link_source.id),
        &[("Authorization", &auth)],
        &alert("g3", "firing"),
    );
    assert!(not_http.starts_with("HTTP/1.1 404"), "{not_http}");
    assert!(post(address, "/elsewhere", &[], "{}").starts_with("HTTP/1.1 404"));
    drop(server);
    assert_eq!(h.sources_of(trigger.id)[0].url, None);
    let restarted = rebind(&h, address.port());
    assert_eq!(restarted.address(), address);
    assert!(
        post(
            address,
            &path,
            &[("Authorization", &auth)],
            &alert("g4", "firing")
        )
        .contains(r#""status":"accepted""#)
    );
}

#[test]
fn http_server_caps_concurrent_connections() {
    let h = harness();
    let trigger = h.create_trigger(grafana(), grafana_http()).unwrap();
    let source = h.first_source(trigger.id);
    let server = HttpServer::start(h.core.clone(), 0).unwrap();
    let address = server.address();

    let mut held = Vec::new();
    for _ in 0..32 {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream.write_all(b"POST /hooks/").unwrap();
        held.push(stream);
    }

    let mut saturated = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let mut probe = std::net::TcpStream::connect(address).unwrap();
        probe
            .set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
        let _written = probe.write_all(
            format!(
                "POST /hooks/{} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {SECRET}\r\nContent-Length: 2\r\n\r\n{{}}",
                source.id
            )
            .as_bytes(),
        );
        let mut response = String::new();
        if probe.read_to_string(&mut response).is_ok() && response.starts_with("HTTP/1.1 503") {
            saturated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        saturated,
        "expected excess HTTP connection to fail with 503 Service Unavailable"
    );

    held.clear();
    let payload = format!(
        "POST /hooks/{} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {SECRET}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
        source.id
    );
    wait_until("HTTP server accepts again", || {
        let Ok(mut stream) = std::net::TcpStream::connect(address) else {
            return false;
        };
        let _timeout = stream.set_read_timeout(Some(Duration::from_millis(250)));
        if stream.write_all(payload.as_bytes()).is_err() {
            return false;
        }
        let mut response = String::new();
        stream.read_to_string(&mut response).is_ok() && response.starts_with("HTTP/1.1 200")
    });
}
/// Takes back a port this test just released. A parallel test asking the OS for
/// any free port can briefly be given it.
fn rebind(h: &Harness, port: u16) -> HttpServer {
    let mut server = None;
    wait_until("the released port", || {
        match HttpServer::start(h.core.clone(), port) {
            Ok(started) => server = Some(started),
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse),
        }
        server.is_some()
    });
    server.unwrap()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one delivery scenario covers collection transitions, scope, persistence, dedupe, and bound automation admission"
)]
fn collection_additions_filter_deliveries() {
    let h = harness();
    // Paths verified against Linear's IssueWebhookPayload and webhook docs.
    let configured: TriggerDefinition = serde_json::from_value(serde_json::json!({
        "name": "Ready issues",
        "matchRule": {"all": [
            {"kind": "equals", "path": "type", "equals": "Issue"},
            {"kind": "equals", "path": "action", "equals": "update"},
            {"kind": "equals", "path": "organizationId", "equals": "workspace-id"},
            {"kind": "equals", "path": "data.teamId", "equals": "team-id"},
            {"kind": "item_added", "path": "data.labelIds",
             "previousPath": "updatedFrom.labelIds", "value": "ready-id"}
        ]},
        "bindings": [
            {"path": "data.id", "variable": "issue_id"},
            {"path": "url", "variable": "issue_url"}
        ]
    }))
    .unwrap();
    let trigger = h
        .create_trigger(
            configured.clone(),
            http(
                HttpAuth::Hmac {
                    header: "Linear-Signature".to_owned(),
                },
                DeliveryId::Header {
                    name: "Linear-Delivery".to_owned(),
                },
            ),
        )
        .unwrap();
    assert_eq!(
        h.core.list_triggers().unwrap()[0].trigger.definition,
        configured
    );
    let source = h.first_source(trigger.id);
    let payload = serde_json::json!({
        "type": "Issue", "action": "update", "organizationId": "workspace-id",
        "data": {"id": "issue-id", "teamId": "team-id", "labelIds": ["other-id", "ready-id"]},
        "updatedFrom": {"labelIds": ["other-id"]},
        "url": "https://linear.app/example/issue/EX-1"
    });
    let deliver = |name: &str, payload: &serde_json::Value| {
        let body = payload.to_string();
        h.deliver(
            &source,
            BTreeMap::from([
                ("linear-signature".to_owned(), signature(SECRET, &body)),
                ("linear-delivery".to_owned(), name.to_owned()),
            ]),
            &body,
        )
        .0
    };
    // Every negative keeps all other conditions valid, so the intended guard
    // must reject it. Missing history cannot prove a transition.
    for (name, path, replacement) in [
        (
            "unrelated edit",
            "/updatedFrom",
            serde_json::json!({"title": "old"}),
        ),
        (
            "already present",
            "/updatedFrom/labelIds",
            serde_json::json!(["ready-id", "other-id"]),
        ),
        (
            "another label added",
            "/data/labelIds",
            serde_json::json!(["other-id", "new-id"]),
        ),
        (
            "no addition",
            "/data/labelIds",
            serde_json::json!(["other-id"]),
        ),
        (
            "missing current",
            "/data",
            serde_json::json!({"id": "issue-id", "teamId": "team-id"}),
        ),
        (
            "null previous",
            "/updatedFrom/labelIds",
            serde_json::Value::Null,
        ),
        (
            "scalar previous",
            "/updatedFrom/labelIds",
            serde_json::json!("other-id"),
        ),
        ("null current", "/data/labelIds", serde_json::Value::Null),
        (
            "scalar current",
            "/data/labelIds",
            serde_json::json!("ready-id"),
        ),
        ("created", "/action", serde_json::json!("create")),
        ("deleted", "/action", serde_json::json!("remove")),
        ("label entity", "/type", serde_json::json!("IssueLabel")),
        (
            "other workspace",
            "/organizationId",
            serde_json::json!("another-workspace"),
        ),
        (
            "other team",
            "/data/teamId",
            serde_json::json!("another-team"),
        ),
        (
            "name instead of ID",
            "/data/labelIds",
            serde_json::json!(["other-id", "AI Ready"]),
        ),
    ] {
        let mut changed = payload.clone();
        *changed.pointer_mut(path).unwrap() = replacement;
        assert_eq!(deliver(name, &changed), DeliveryStatus::Unmatched, "{name}");
    }
    let mut already_ready = payload.clone();
    already_ready["updatedFrom"]["labelIds"] = serde_json::json!(["other-id", "ready-id"]);
    already_ready["data"]["labelIds"] = serde_json::json!(["ready-id", "other-id", "new-id"]);
    assert_eq!(
        deliver("other addition while ready", &already_ready),
        DeliveryStatus::Unmatched
    );
    already_ready["data"]["labelIds"] = serde_json::json!(["other-id"]);
    assert_eq!(
        deliver("removal", &already_ready),
        DeliveryStatus::Unmatched
    );
    assert_eq!(h.core.run_workflows().admitted, 0);
    assert_eq!(deliver("added", &payload), DeliveryStatus::Accepted);
    assert_eq!(deliver("added", &payload), DeliveryStatus::Duplicate);
    let mut first_label = payload;
    first_label["updatedFrom"]["labelIds"] = serde_json::json!([]);
    first_label["data"]["labelIds"] = serde_json::json!(["ready-id"]);
    assert_eq!(
        deliver("first label", &first_label),
        DeliveryStatus::Accepted
    );
}

#[test]
fn hmac_header_delivery_id_prevents_body_replay_with_forged_headers() {
    let h = harness();
    let mut labels = named("GitHub labels");
    labels.match_rule = Some(MatchRule::Equals {
        path: "action".to_owned(),
        equals: "labeled".to_owned(),
    });
    let trigger = h.create_trigger(labels, github_webhooks()).unwrap();
    let source = h.first_source(trigger.id);
    let body = r#"{"action":"labeled","label":{"name":"bug"}}"#;
    let sig = format!("sha256={}", signature(SECRET, body));
    let headers = |delivery: Option<&str>| {
        let mut map = BTreeMap::from([("x-hub-signature-256".to_owned(), sig.clone())]);
        if let Some(delivery) = delivery {
            let _prev = map.insert("x-github-delivery".to_owned(), delivery.to_owned());
        }
        map
    };

    assert_eq!(
        h.deliver(&source, headers(Some("d-1")), body).0,
        DeliveryStatus::Accepted
    );
    // Replaying the signed body with a forged delivery ID header must be deduplicated.
    assert_eq!(
        h.deliver(&source, headers(Some("forged-2")), body).0,
        DeliveryStatus::Duplicate
    );
    // Replaying the signed body with no delivery ID header must also be deduplicated.
    assert_eq!(
        h.deliver(&source, headers(None), body).0,
        DeliveryStatus::Duplicate
    );

    // Conversely, a signed body first delivered without the header cannot be replayed
    // by adding a forged delivery ID header later.
    let body2 = r#"{"action":"labeled","label":{"name":"security"}}"#;
    let sig2 = format!("sha256={}", signature(SECRET, body2));
    assert_eq!(
        h.deliver(
            &source,
            BTreeMap::from([("x-hub-signature-256".to_owned(), sig2.clone())]),
            body2,
        )
        .0,
        DeliveryStatus::Accepted
    );
    assert_eq!(
        h.deliver(
            &source,
            BTreeMap::from([
                ("x-hub-signature-256".to_owned(), sig2),
                (
                    "x-github-delivery".to_owned(),
                    "forged-after-hash".to_owned()
                ),
            ]),
            body2,
        )
        .0,
        DeliveryStatus::Duplicate
    );

    // A genuinely different signed body with a new header is accepted.
    let body3 = r#"{"action":"labeled","label":{"name":"enhancement"}}"#;
    let sig3 = format!("sha256={}", signature(SECRET, body3));
    assert_eq!(
        h.deliver(
            &source,
            BTreeMap::from([
                ("x-hub-signature-256".to_owned(), sig3),
                ("x-github-delivery".to_owned(), "d-3".to_owned()),
            ]),
            body3,
        )
        .0,
        DeliveryStatus::Accepted
    );
}

#[test]
fn unauthenticated_http_requests_do_not_write_actions_and_chunked_encoding_works() {
    let h = harness();
    let trigger = h
        .create_trigger(named("GitHub"), github_webhooks())
        .unwrap();
    let source = h.first_source(trigger.id);
    let server = HttpServer::start(h.core.clone(), 0).unwrap();
    let address = server.address();
    let path = format!("/hooks/{}", source.id);
    let body = r#"{"action":"labeled","number":42}"#;

    // Repeated unauthenticated and badly signed HTTP requests must return 401
    // without inserting rows into the `actions` table.
    for _ in 0..5 {
        let missing = post(address, &path, &[], body);
        assert!(missing.starts_with("HTTP/1.1 401"), "{missing}");
        let bad_sig = post(
            address,
            &path,
            &[
                ("X-Hub-Signature-256", "sha256=deadbeef"),
                ("X-GitHub-Delivery", "forged"),
            ],
            body,
        );
        assert!(bad_sig.starts_with("HTTP/1.1 401"), "{bad_sig}");
    }
    assert!(
        h.log("receive_external_event").is_empty(),
        "unauthenticated HTTP requests must not write rows to actions"
    );

    // Valid chunked Transfer-Encoding request succeeds (not 411) and authenticates over the decoded body.
    let sig = format!("sha256={}", signature(SECRET, body));
    let (first, second) = body.split_at(12);
    let chunked_request = format!(
        "POST {path} HTTP/1.1\r\n\
         Host: localhost\r\n\
         Transfer-Encoding: chunked\r\n\
         X-Hub-Signature-256: {sig}\r\n\
         X-GitHub-Delivery: chunked-1\r\n\
         \r\n\
         {:x}\r\n{first}\r\n\
         {:x}\r\n{second}\r\n\
         0\r\n\r\n",
        first.len(),
        second.len()
    );
    let accepted = request(address, &chunked_request);
    assert!(accepted.starts_with("HTTP/1.1 200"), "{accepted}");
    assert!(accepted.contains(r#""status":"accepted""#), "{accepted}");
    assert_eq!(h.log("receive_external_event").len(), 1);

    // Replaying the same signed chunked body with a different X-GitHub-Delivery header is deduplicated.
    let replayed = request(
        address,
        &chunked_request.replace("chunked-1", "forged-chunked-2"),
    );
    assert!(replayed.starts_with("HTTP/1.1 200"), "{replayed}");
    assert!(replayed.contains(r#""status":"duplicate""#), "{replayed}");
}
