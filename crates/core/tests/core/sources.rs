//! GitHub sources of a trigger, polled through the fake GitHub, each new
//! item delivered as `ReceiveExternalEvent` by the source, with a body in
//! the shape of GitHub's webhook payload and the variables it provides.

use std::collections::BTreeMap;

use mergetray_core::ids::{TriggerId, TriggerSourceId};
use mergetray_core::time::{Clock as _, Timestamp};
use mergetray_core::triggers::sources::runner::{POLL_INTERVAL_MILLIS, SourcesPass};
use mergetray_core::triggers::sources::{
    CLOCK_ALLOWANCE_MILLIS, GithubWatch, PollStatus, TriggerSource, TriggerSourceInput,
    WorkflowConclusion,
};
use mergetray_core::triggers::{DeliveryStatus, MatchRule, Trigger, TriggerDefinition};
use serde_json::{Value, json};

use super::triggers::{github, named};
use super::*;

const SECOND: i64 = 1000;
const ISSUE_EVENTS: &str = "repos/acme/widgets/issues/events?per_page=100";

fn iso(at: Timestamp) -> String {
    jiff::Timestamp::from_millisecond(at.as_millis())
        .unwrap()
        .to_string()
}

/// Open issues only; GitHub's own filter (the label) does the rest.
fn open_issues() -> TriggerDefinition {
    TriggerDefinition {
        match_rule: Some(MatchRule::Equals {
            path: "issue.state".to_owned(),
            equals: "open".to_owned(),
        }),
        ..named("GitHub issues")
    }
}

fn issue(number: u64, title: &str, state: &str) -> Value {
    json!({
        "number": number,
        "title": title,
        "state": state,
        "html_url": format!("https://github.com/acme/widgets/issues/{number}"),
        "labels": [{"name": "bug"}],
    })
}

fn labeled(id: u64, label: &str, issue: &Value, at: Timestamp) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "label": {"name": label},
        "issue": issue,
        "created_at": iso(at),
    })
}

fn bug_label() -> GithubWatch {
    GithubWatch::IssueLabeled {
        label: "bug".to_owned(),
    }
}

fn bugs(repository_id: RepositoryId) -> TriggerSourceInput {
    github(repository_id, bug_label(), false)
}

impl Harness {
    /// A trigger fed by one GitHub source, and that source.
    fn github_trigger(&self, source: TriggerSourceInput) -> (Trigger, TriggerSource) {
        let trigger = self.create_trigger(open_issues(), source).unwrap();
        let source = self.first_source(trigger.id);
        (trigger, source)
    }

    fn poll_status(&self, source_id: TriggerSourceId) -> PollStatus {
        self.core
            .list_triggers()
            .unwrap()
            .into_iter()
            .flat_map(|summary| summary.sources)
            .find(|summary| summary.source.id == source_id)
            .unwrap()
            .source
            .poll
            .unwrap()
    }

    fn github_api(&self, path: &str, value: Value) {
        let _previous = self
            .github
            .api
            .lock()
            .unwrap()
            .insert(path.to_owned(), Ok(value));
    }

    fn github_api_fails(&self, path: &str, stderr: &str) {
        let _previous = self
            .github
            .api
            .lock()
            .unwrap()
            .insert(path.to_owned(), Err(stderr.to_owned()));
    }

    /// Each recorded delivery's body and bound values, by its identity.
    fn delivered(
        &self,
        trigger_id: TriggerId,
    ) -> BTreeMap<String, (Value, BTreeMap<String, String>)> {
        self.core
            .trigger_deliveries(trigger_id, 50)
            .unwrap()
            .into_iter()
            .filter_map(|delivery| match delivery.event.map(|event| event.payload) {
                Some(EventPayload::ExternalEventReceived {
                    payload, bindings, ..
                }) => Some((delivery.external_id.unwrap(), (payload, bindings))),
                _ => None,
            })
            .collect()
    }

    /// Moves the clock to the next poll and runs a pass.
    fn poll_after(&self, millis: i64) -> SourcesPass {
        self.clock.advance_millis(millis);
        self.core.poll_sources()
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one poll history covers the body shape, variables, cursor, dedupe, actor, and match"
)]
fn a_github_source_delivers_new_items_once_and_advances_its_cursor() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let start = h.clock.now();
    let old = issue(1, "Old crash", "open");
    let crash = issue(2, "Crash on start", "open");
    let pull = json!({"number": 3, "title": "Fix", "state": "open", "pull_request": {"url": "x"}});
    h.github_api(
        ISSUE_EVENTS,
        json!([
            labeled(13, "bug", &pull, start.plus_millis(20 * SECOND)),
            labeled(12, "docs", &crash, start.plus_millis(15 * SECOND)),
            labeled(11, "Bug", &crash, start.plus_millis(10 * SECOND)),
            labeled(10, "bug", &old, start.plus_millis(-HOUR)),
        ]),
    );

    let (trigger, source) = h.github_trigger(bugs(fixture.repository));
    assert!(source.enabled);
    assert_eq!(
        source.poll.as_ref().unwrap().cursor,
        Some(start.plus_millis(-CLOCK_ALLOWANCE_MILLIS)),
        "starts from about now"
    );

    let pass = h.poll_after(30 * SECOND);
    assert_eq!((pass.polled, pass.delivered, pass.failed), (1, 1, 0));
    let deliveries = h.core.trigger_deliveries(trigger.id, 10).unwrap();
    assert_eq!(
        deliveries.len(),
        1,
        "history and pull requests are left out"
    );
    let delivery = &deliveries[0];
    assert_eq!(delivery.status, Some(DeliveryStatus::Accepted));
    assert_eq!(
        delivery.external_id.as_deref(),
        Some("issue:acme/widgets#2:labeled:bug")
    );
    assert_eq!(delivery.source_id, Some(source.id));
    let Some(EventPayload::ExternalEventReceived {
        payload, bindings, ..
    }) = delivery.event.as_ref().map(|event| &event.payload)
    else {
        panic!("the delivery is recorded");
    };
    // The body has the shape of GitHub's `issues` webhook payload.
    assert_eq!(payload["action"], "labeled");
    assert_eq!(payload["issue"], crash);
    assert_eq!(payload["label"]["name"], "Bug");
    assert_eq!(payload["repository"]["full_name"], "acme/widgets");
    // The source fills in its variables; the trigger binds nothing.
    assert_eq!(bindings["issue_title"], "Crash on start");
    assert_eq!(bindings["issue_number"], "2");
    assert_eq!(
        bindings["issue_url"],
        "https://github.com/acme/widgets/issues/2"
    );
    assert_eq!(bindings["label"], "Bug");
    assert_eq!(bindings["repository"], "acme/widgets");

    let polled = h.poll_status(source.id);
    assert_eq!(polled.cursor, Some(start.plus_millis(10 * SECOND)));
    assert_eq!(polled.last_delivered, 1);
    assert_eq!(polled.last_error, None);
    assert_eq!(polled.last_polled_at, Some(h.clock.now()));
    assert_eq!(
        polled.next_poll_at,
        h.clock.now().plus_millis(POLL_INTERVAL_MILLIS)
    );

    // Not due yet, then a repeat poll and a relabel deliver nothing new.
    assert_eq!(h.core.poll_sources().polled, 0);
    let mut events = h.github.api.lock().unwrap()[ISSUE_EVENTS].clone().unwrap();
    events.as_array_mut().unwrap().insert(
        0,
        labeled(14, "bug", &crash, start.plus_millis(40 * SECOND)),
    );
    h.github_api(ISSUE_EVENTS, events);
    let pass = h.poll_after(POLL_INTERVAL_MILLIS);
    assert_eq!((pass.polled, pass.delivered), (1, 0));
    assert_eq!(h.core.trigger_deliveries(trigger.id, 10).unwrap().len(), 1);
    assert_eq!(
        h.poll_status(source.id).cursor,
        Some(start.plus_millis(40 * SECOND))
    );

    // Each delivery is an action by the source, for its trigger.
    let receipts = h.log("receive_external_event");
    assert_eq!(receipts.len(), 1, "repeats aren't dispatched again");
    let receipt = &receipts[0];
    assert_eq!(receipt.actor, ActorKind::Source);
    assert_eq!(receipt.actor_source_id, Some(source.id));
    assert_eq!(receipt.actor_trigger_id, Some(trigger.id));
    assert_eq!(
        receipt.arguments["externalId"],
        "issue:acme/widgets#2:labeled:bug"
    );
    assert!(!receipt.arguments.to_string().contains("Crash on start"));

    // A new issue, closed: recorded, but it doesn't match the trigger's rule.
    let closed = issue(5, "Already fixed", "closed");
    let mut events = h.github.api.lock().unwrap()[ISSUE_EVENTS].clone().unwrap();
    events.as_array_mut().unwrap().insert(
        0,
        labeled(15, "bug", &closed, start.plus_millis(90 * SECOND)),
    );
    h.github_api(ISSUE_EVENTS, events);
    let pass = h.poll_after(POLL_INTERVAL_MILLIS);
    assert_eq!(pass.delivered, 1);
    let latest = &h.core.trigger_deliveries(trigger.id, 10).unwrap()[0];
    assert_eq!(latest.status, Some(DeliveryStatus::Unmatched));
    assert_eq!(
        latest.external_id.as_deref(),
        Some("issue:acme/widgets#5:labeled:bug")
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "three kinds of GitHub fixtures and their bodies are checked in one pass"
)]
fn deployments_workflow_runs_and_releases_become_deliveries() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let start = h.clock.now();
    let at = |seconds: i64| iso(start.plus_millis(seconds * SECOND));

    let deployment = json!({"id": 41, "environment": "production", "sha": "abc", "ref": "main", "updated_at": at(30), "created_at": at(5)});
    // 43 is among the newest, so it's read though its updated_at is old;
    // 40 isn't, and is skipped.
    let quiet = json!({"id": 44, "environment": "production", "updated_at": at(1)});
    let old_update = json!({"id": 43, "environment": "production", "updated_at": at(-3600)});
    let stale = json!({"id": 40, "environment": "production", "updated_at": at(-3600)});
    h.github_api(
        "repos/acme/widgets/deployments?environment=production&per_page=10",
        json!([deployment, quiet, old_update, stale]),
    );
    // A repeated state is a new status, delivered again.
    h.github_api(
        "repos/acme/widgets/deployments/41/statuses?per_page=30",
        json!([
            {"id": 903, "state": "failure", "environment": "production", "created_at": at(30)},
            {"id": 902, "state": "in_progress", "environment": "production", "created_at": at(20)},
            {"id": 901, "state": "failure", "environment": "production", "created_at": at(10)},
        ]),
    );
    h.github_api(
        "repos/acme/widgets/deployments/44/statuses?per_page=30",
        json!([]),
    );
    h.github_api(
        "repos/acme/widgets/deployments/43/statuses?per_page=30",
        json!([{"id": 931, "state": "success", "environment": "production", "created_at": at(20)}]),
    );
    h.github_api(
        "repos/acme/widgets/actions/runs?status=completed&per_page=50",
        json!({"total_count": 3, "workflow_runs": [
            {"id": 77, "run_attempt": 2, "name": "CI", "path": ".github/workflows/ci.yml", "conclusion": "failure", "html_url": "https://github.com/acme/widgets/actions/runs/77", "updated_at": at(20)},
            {"id": 78, "run_attempt": 1, "name": "CI", "path": ".github/workflows/ci.yml", "conclusion": "success", "updated_at": at(25)},
            {"id": 79, "run_attempt": 1, "name": "Lint", "path": ".github/workflows/lint.yml", "conclusion": "failure", "updated_at": at(25)},
        ]}),
    );
    h.github_api(
        "repos/acme/widgets/releases?per_page=30",
        json!([
            {"id": 501, "tag_name": "v2.0.0", "draft": true, "published_at": null},
            {"id": 500, "tag_name": "v1.9.0", "draft": false, "published_at": at(15)},
        ]),
    );

    let trigger = h
        .create_trigger(
            named("Delivery"),
            github(
                fixture.repository,
                GithubWatch::DeploymentStatus {
                    environment: "production".to_owned(),
                },
                false,
            ),
        )
        .unwrap();
    for watch in [
        GithubWatch::WorkflowRun {
            workflow: "ci.yml".to_owned(),
            conclusion: Some(WorkflowConclusion::Failure),
        },
        GithubWatch::ReleasePublished,
    ] {
        let _source = h
            .save_source(trigger.id, None, github(fixture.repository, watch, false))
            .unwrap();
    }
    let descriptions: Vec<String> = h
        .sources_of(trigger.id)
        .into_iter()
        .map(|summary| summary.description)
        .collect();
    assert_eq!(
        descriptions,
        [
            "GitHub acme/widgets: deployment statuses in production",
            "GitHub acme/widgets: ci.yml runs that end in failure",
            "GitHub acme/widgets: published releases",
        ]
    );
    let pass = h.poll_after(60 * SECOND);
    assert_eq!((pass.polled, pass.delivered, pass.failed), (3, 6, 0));
    assert!(
        !h.github
            .api_reads
            .lock()
            .unwrap()
            .iter()
            .any(|path| path.contains("deployments/40/")),
        "older deployments unchanged since the cursor aren't read"
    );

    let delivered = h.delivered(trigger.id);
    assert_eq!(
        delivered.keys().collect::<Vec<_>>(),
        [
            "deployment:41:status:901",
            "deployment:41:status:902",
            "deployment:41:status:903",
            "deployment:43:status:931",
            "release:500",
            "workflow_run:77:2",
        ]
    );
    let (status, bound) = &delivered["deployment:41:status:903"];
    assert_eq!(status["action"], "created");
    assert_eq!(status["deployment"]["sha"], "abc");
    assert_eq!(status["deployment_status"]["state"], "failure");
    assert_eq!(bound["environment"], "production");
    assert_eq!(bound["deployment_state"], "failure");
    assert_eq!(bound["deployment_ref"], "main");
    let (release, bound) = &delivered["release:500"];
    assert_eq!(release["release"]["tag_name"], "v1.9.0");
    assert_eq!(bound["release_tag"], "v1.9.0");
    let (run, bound) = &delivered["workflow_run:77:2"];
    assert_eq!(run["workflow_run"]["conclusion"], "failure");
    assert_eq!(bound["run_conclusion"], "failure");
    assert_eq!(
        bound["run_url"],
        "https://github.com/acme/widgets/actions/runs/77"
    );
}

#[test]
fn gh_failures_are_recorded_on_the_source_and_back_off() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    h.github_api_fails(ISSUE_EVENTS, "HTTP 502: Bad Gateway");
    let (_trigger, source) = h.github_trigger(bugs(fixture.repository));
    let first = source.poll.unwrap();

    let pass = h.core.poll_sources();
    assert_eq!((pass.polled, pass.failed), (1, 1));
    let failed = h.poll_status(source.id);
    let error = failed.last_error.clone().unwrap();
    assert!(error.contains("HTTP 502: Bad Gateway"), "{error}");
    assert_eq!(failed.failures, 1);
    assert_eq!(failed.cursor, first.cursor);
    assert_eq!(
        failed.next_poll_at,
        h.clock.now().plus_millis(2 * POLL_INTERVAL_MILLIS)
    );

    // Not retried at the usual interval; the second failure waits longer.
    assert_eq!(h.poll_after(POLL_INTERVAL_MILLIS).polled, 0);
    assert_eq!(h.poll_after(POLL_INTERVAL_MILLIS).failed, 1);
    assert_eq!(h.poll_status(source.id).failures, 2);
    assert_eq!(
        h.poll_status(source.id).next_poll_at,
        h.clock.now().plus_millis(4 * POLL_INTERVAL_MILLIS)
    );

    // A missing repository or object is a failure too, with gh's words.
    let _previous = h.github.api.lock().unwrap().remove(ISSUE_EVENTS);
    assert_eq!(h.poll_after(4 * POLL_INTERVAL_MILLIS).failed, 1);
    let error = h.poll_status(source.id).last_error.unwrap();
    assert!(error.contains("HTTP 404"), "{error}");

    // Recovery clears the error and the backoff.
    h.github_api(ISSUE_EVENTS, json!([]));
    let pass = h.poll_after(8 * POLL_INTERVAL_MILLIS);
    assert_eq!((pass.polled, pass.failed), (1, 0));
    let recovered = h.poll_status(source.id);
    assert_eq!(recovered.last_error, None);
    assert_eq!(recovered.failures, 0);
    assert!(
        h.log("receive_external_event").is_empty(),
        "failed polls deliver nothing"
    );
}

#[test]
fn malformed_github_items_fail_the_poll_without_advancing_the_cursor() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let (trigger, source) = h.github_trigger(github(
        fixture.repository,
        GithubWatch::ReleasePublished,
        false,
    ));
    let path = "repos/acme/widgets/releases?per_page=30";
    h.github_api(
        path,
        json!([{"id": 1, "draft": false, "published_at": iso(h.clock.now())}, {"id": 2, "draft": false}]),
    );

    let pass = h.poll_after(SECOND);
    assert_eq!((pass.delivered, pass.failed), (0, 1));
    let failed = h.poll_status(source.id);
    assert_eq!(failed.cursor, source.poll.unwrap().cursor);
    assert!(failed.last_error.unwrap().contains("published_at"));
    assert!(h.delivered(trigger.id).is_empty());
}
