//! The Hands-off score and what's worth automating, from recorded steps and
//! approvals.

use mergetray_core::automation_score::{MeatCut, Suggestion};
use mergetray_core::ids::SessionId;
use mergetray_core::metrics::Metrics;
use mergetray_core::sessions::SessionState;
use mergetray_core::time::Clock as _;
use mergetray_core::workflows::attached::{StreamStep, StreamStepStatus as Status};

use super::*;

/// A harness on a database file, so a test can write history into it.
struct History {
    h: Harness,
    conn: rusqlite::Connection,
    repository: RepositoryId,
    _fixture: CloneFixture,
    next: u32,
}

impl History {
    fn new() -> Self {
        let mut h = harness();
        let database = h.worktrees.path().join("automation.sqlite");
        tasks::reopen(&mut h, &database);
        let conn = rusqlite::Connection::open(&database).unwrap();
        let fixture = h.register_clone("widgets");
        Self {
            repository: fixture.repository,
            h,
            conn,
            _fixture: fixture,
            next: 0,
        }
    }

    fn metrics(&self) -> Metrics {
        metrics::metrics(&self.h, 7, None)
    }

    fn stream(&mut self) -> StreamId {
        self.next += 1;
        let title = format!("Stream {}", self.next);
        self.h.create(&title, Some(self.repository), None)
    }

    /// Records steps on the stream's run, each a minute long.
    fn record(&self, stream: StreamId, steps: &[(&str, bool, Status)]) {
        let now = self.h.clock.now();
        self.record_lasting(stream, steps, now.plus_millis(60_000));
    }

    fn record_lasting(
        &self,
        stream: StreamId,
        steps: &[(&str, bool, Status)],
        finished_at: Timestamp,
    ) {
        let mut run = self.h.core.stream_runs(stream).unwrap().remove(0);
        for (node, automatic, status) in steps {
            run.steps.push(StreamStep {
                node_id: (*node).to_owned(),
                visit: 1,
                status: *status,
                automatic: *automatic,
                session_id: None,
                previous_turn_id: None,
                port: None,
                findings: Vec::new(),
                detail: None,
                started_at: self.h.clock.now(),
                finished_at: Some(finished_at),
            });
        }
        let updated = self
            .conn
            .execute(
                "UPDATE stream_runs SET run_json = ?2 WHERE id = ?1",
                rusqlite::params![run.id, serde_json::to_string(&run).unwrap()],
            )
            .unwrap();
        assert_eq!(updated, 1);
    }

    /// Runs `node` in this many new streams.
    fn streams(&mut self, count: u32, node: &str, automatic: bool, status: Status) {
        for _ in 0..count {
            let stream = self.stream();
            self.record(stream, &[(node, automatic, status)]);
        }
    }

    fn session(&mut self) -> SessionId {
        let stream = self.stream();
        let (session, _) = self.h.start_session(stream, "reply hi").unwrap();
        let _idle = self.h.wait_for_state(session.id, SessionState::Idle);
        session.id
    }

    fn answer(&mut self, session: SessionId, command: &str, status: &str, count: u32) {
        for _ in 0..count {
            self.next += 1;
            let _rows = self
                .conn
                .execute(
                    "INSERT INTO approvals (id, session_id, turn_id, kind, rpc_request_id,
                         connection_generation, request_json, status, created_at, resolved_at)
                     VALUES (?1, ?2, 'turn', 'command', ?1, 0, ?3, ?4, ?5, ?5)",
                    rusqlite::params![
                        format!("seed-{}", self.next),
                        session,
                        serde_json::json!({"command": command}).to_string(),
                        status,
                        self.h.clock.now(),
                    ],
                )
                .unwrap();
        }
    }
}

fn only_step(metrics: &Metrics) -> (String, Action, Vec<String>) {
    match metrics.suggestions.as_slice() {
        [
            Suggestion::Step {
                id,
                accept,
                effects,
                ..
            },
        ] => (id.clone(), (**accept).clone(), effects.clone()),
        other => panic!("expected one step suggestion, got {other:?}"),
    }
}

#[test]
fn reviews_started_by_hand_are_suggested_and_switching_workflows_accepts() {
    let mut history = History::new();
    history.streams(4, "review", false, Status::Succeeded);
    let before = history.metrics();
    assert!(before.suggestions.is_empty());
    assert_eq!(
        (before.hands_off.by_hand, before.hands_off.score),
        (0, None)
    );

    history.streams(1, "review", false, Status::Failed);
    let (_, accept, effects) = only_step(&history.metrics());
    assert!(matches!(accept, Action::SetRepositoryWorkflow { .. }));
    assert!(effects[0].contains("Semi-automatic instead of Manual"));
    assert!(effects[1].contains("Agent review"), "{effects:?}");
    assert!(effects[1].contains("Build"), "names the other steps too");
    let _accepted = history.h.dispatch(accept).unwrap();

    // Accepting doesn't rewrite the past: what counted by hand still does.
    let after = history.metrics();
    assert!(after.suggestions.is_empty());
    assert_eq!(after.hands_off.by_hand, 5);
    assert_eq!(after.hands_off.cut, Some(MeatCut::Shank));
    let next = history.stream();
    let run = history.h.core.stream_runs(next).unwrap().remove(0);
    assert_eq!(run.definition.name, "Semi-automatic");
}

#[test]
fn a_step_in_another_workflow_is_edited_to_start_itself() {
    let mut history = History::new();
    // Semi-automatic also stops here, so switching wouldn't help.
    let stream = history.stream();
    let manual = history.h.core.stream_runs(stream).unwrap().remove(0);
    let workflow = manual.workflow_id;
    let _copied = history
        .conn
        .execute(
            "UPDATE workflow_approvals SET definition_json =
                 json_set(definition_json, '$.attached.nodes.review.automatic', json('false'))
             WHERE json_extract(definition_json, '$.name') = 'Semi-automatic'",
            [],
        )
        .unwrap();
    history.streams(5, "review", false, Status::Succeeded);
    let (_, accept, effects) = only_step(&history.metrics());
    assert!(effects[0].contains("Agent review starts on its own"));
    let Action::EditWorkflow { definition, .. } = &accept else {
        panic!("expected EditWorkflow, got {accept:?}");
    };
    assert_eq!(definition.id, workflow);
    let _accepted = history.h.dispatch(accept).unwrap();
    assert!(history.metrics().suggestions.is_empty());

    let next = history.stream();
    let run = history.h.core.stream_runs(next).unwrap().remove(0);
    assert!(run.definition.attached.unwrap().nodes["review"].automatic);
}

#[test]
fn dismissing_hides_a_suggestion_and_takes_its_step_out_of_the_score() {
    let mut history = History::new();
    history.streams(5, "review", false, Status::Succeeded);
    let metrics = history.metrics();
    assert_eq!(metrics.hands_off.score, Some(0));
    let (id, _, _) = only_step(&metrics);

    let dismiss = |suggestion_id: &str| Action::DismissSuggestion {
        suggestion_id: suggestion_id.to_owned(),
    };
    let missing = history.h.dispatch(dismiss("step:none")).unwrap_err();
    assert!(matches!(missing, CoreError::Invalid(_)));
    assert_eq!(history.metrics().suggestions.len(), 1);
    let _dismissed = history.h.dispatch(dismiss(&id)).unwrap();

    let after = history.metrics();
    assert!(after.suggestions.is_empty());
    assert_eq!((after.hands_off.by_hand, after.hands_off.score), (0, None));
    assert!(history.h.dispatch(dismiss(&id)).is_err());
    let mut statuses: Vec<_> = history
        .h
        .log("dismiss_suggestion")
        .into_iter()
        .map(|record| record.status == ActionStatus::Succeeded)
        .collect();
    statuses.sort_unstable();
    assert_eq!(statuses, [false, false, true]);

    let by_agent = history.h.core.dispatch(
        Actor::Agent {
            session_id: SessionId::generate(),
        },
        dismiss(&id),
    );
    assert!(by_agent.is_err(), "only a person can dismiss");
}

#[test]
fn a_step_counts_once_a_stream_and_only_if_it_finished() {
    let mut history = History::new();
    for _ in 0..5 {
        let stream = history.stream();
        let round = ("review", true, Status::Succeeded);
        history.record(stream, &[round, round, round]);
    }
    history.streams(2, "review", true, Status::Failed);
    history.streams(2, "review", true, Status::Interrupted);
    let graded = history.metrics().hands_off;
    assert_eq!((graded.automatic, graded.by_hand), (5, 0));
    assert_eq!((graded.score, graded.level), (Some(100), Some(12)));
    assert!(graded.a5);
}

#[test]
fn builds_outside_the_workflow_and_planning_are_left_out() {
    let mut history = History::new();
    for _ in 0..6 {
        let stream = history.stream();
        let now = history.h.clock.now();
        history.record_lasting(
            stream,
            &[
                ("planning", false, Status::Succeeded),
                ("build", false, Status::Succeeded),
            ],
            now,
        );
    }
    let metrics = history.metrics();
    assert!(metrics.suggestions.is_empty());
    assert_eq!(metrics.hands_off.score, None);
}

#[test]
fn a_day_of_only_prompts_has_no_score() {
    let mut history = History::new();
    let session = history.session();
    for _ in 0..6 {
        let _sent = history.h.follow_up(session, "reply softer").unwrap();
        let _idle = history.h.wait_for_state(session, SessionState::Idle);
    }
    let metrics = history.metrics();
    assert_eq!(metrics.hands_off.score, None);
    assert!(metrics.suggestions.is_empty());
}

#[test]
fn skipping_a_step_in_one_stream_of_ten_stops_the_suggestion() {
    let mut history = History::new();
    history.streams(9, "review", false, Status::Succeeded);
    assert_eq!(history.metrics().suggestions.len(), 1);
    history.streams(1, "review", false, Status::Skipped);
    assert!(history.metrics().suggestions.is_empty());
}

#[test]
fn a_command_always_approved_is_suggested_until_one_decline() {
    let mut history = History::new();
    let sessions = [history.session(), history.session(), history.session()];
    for session in sessions {
        history.answer(session, "pnpm test --run", "accepted", 4);
        history.answer(session, "git push", "accepted", 9);
    }
    assert_eq!(
        history.metrics().suggestions,
        [Suggestion::Command {
            id: "command:pnpm test".to_owned(),
            command: "pnpm test".to_owned(),
            approvals: 12,
            sessions: 3,
        }]
    );
    history.answer(sessions[0], "pnpm test", "declined", 1);
    assert!(history.metrics().suggestions.is_empty());
}

#[test]
fn the_repository_filter_and_the_oracle_are_respected() {
    let mut history = History::new();
    history.streams(5, "review", false, Status::Succeeded);
    let gadgets = history.h.register_clone("gadgets");
    let elsewhere = metrics::metrics(&history.h, 7, Some(gadgets.repository));
    assert!(elsewhere.suggestions.is_empty());
    assert_eq!(elsewhere.hands_off.by_hand, 0);
    let here = metrics::metrics(&history.h, 7, Some(history.repository));
    assert_eq!(here.suggestions.len(), 1);
    assert_eq!(here.hands_off.by_hand, 5);

    let _oracle = history
        .conn
        .execute(
            "UPDATE streams SET origin = 'oracle', repository_id = NULL WHERE id =
                 (SELECT id FROM streams WHERE origin != 'oracle' LIMIT 1)",
            [],
        )
        .unwrap();
    let without = history.metrics();
    assert!(without.suggestions.is_empty(), "four streams are too few");
    assert_eq!(without.hands_off.by_hand, 0);
}

#[test]
fn today_is_shown_by_the_hour() {
    let history = History::new();
    let today = metrics::metrics(&history.h, 1, None);
    assert_eq!((today.bucket_hours, today.series.len()), (1, 24));
    assert_eq!(metrics::metrics(&history.h, 7, None).bucket_hours, 24);
    assert_eq!(metrics::metrics(&history.h, 90, None).bucket_hours, 168);
}
