//! The meat proxy score, from recorded actions and turns.

use mergetray_core::ids::SessionId;
use mergetray_core::meat::{MeatCut, MeatSource};
use mergetray_core::metrics::{Meat, MetricsQuery};
use mergetray_core::sessions::{ApprovalDecision, SessionState};
use mergetray_core::time::Clock as _;

use super::*;

const DAY: i64 = 24 * HOUR;
/// Midnight UTC on the day the harness's clock starts, at 08:00.
const TODAY: i64 = 1_800_000_000_000 / DAY * DAY;

fn meat_with(h: &Harness, days: u32, repository_id: Option<RepositoryId>, offset: i32) -> Meat {
    h.core
        .metrics(&MetricsQuery {
            days,
            repository_id,
            utc_offset_minutes: offset,
        })
        .unwrap()
        .meat
}

fn meat(h: &Harness, days: u32) -> Meat {
    meat_with(h, days, None, 0)
}

/// How many items a source has, after checking it scored what it should.
fn items(meat: &Meat, source: MeatSource) -> u32 {
    meat.sources
        .iter()
        .find(|tally| tally.source == source)
        .map_or(0, |tally| {
            assert_eq!(tally.points, source.points() * tally.count);
            tally.count
        })
}

/// A harness on a database file, so a test can write history into it.
struct History {
    h: Harness,
    conn: rusqlite::Connection,
    session: SessionId,
    next: u32,
}

impl History {
    fn new() -> Self {
        let mut h = harness();
        let database = h.worktrees.path().join("meat.sqlite");
        tasks::reopen(&mut h, &database);
        let conn = rusqlite::Connection::open(&database).unwrap();
        let mut history = Self {
            h,
            conn,
            session: SessionId::generate(),
            next: 0,
        };
        let stream = history.h.create("History", None, None);
        history.session = history.add_session(stream);
        history.forget_setup();
        history
    }

    /// Only what a test writes should count, not how it set things up.
    fn forget_setup(&self) {
        let _hidden = self
            .conn
            .execute("UPDATE actions SET actor = 'sync'", [])
            .unwrap();
        let _cleared = self.conn.execute("DELETE FROM session_turns", []).unwrap();
    }

    fn add_session(&self, stream: StreamId) -> SessionId {
        let (session, _) = self.h.start_session(stream, "reply hi").unwrap();
        let _idle = self.h.wait_for_state(session.id, SessionState::Idle);
        session.id
    }

    fn act(&mut self, at: i64, kind: &str, arguments: &serde_json::Value) {
        self.act_as(at, "human", kind, arguments, None);
    }

    fn act_as(
        &mut self,
        at: i64,
        actor: &str,
        kind: &str,
        arguments: &serde_json::Value,
        stream: Option<StreamId>,
    ) {
        self.next += 1;
        let _rows = self
            .conn
            .execute(
                "INSERT INTO actions (id, actor, kind, arguments_json, status, stream_id, started_at)
                 VALUES (?1, ?2, ?3, ?4, 'succeeded', ?5, ?6)",
                rusqlite::params![
                    format!("seed-{}", self.next),
                    actor,
                    kind,
                    arguments.to_string(),
                    stream,
                    at
                ],
            )
            .unwrap();
    }

    fn approve(&mut self, at: i64, times: u32) {
        for _ in 0..times {
            self.act(
                at,
                "resolve_approval",
                &serde_json::json!({"decision": "accept"}),
            );
        }
    }

    fn prompt(&mut self, at: i64, times: u32) {
        for _ in 0..times {
            self.act(
                at,
                "send_follow_up",
                &serde_json::json!({"text": "Rework the parser", "files": []}),
            );
        }
    }

    fn turn(&mut self, from: i64, to: i64, status: &str) {
        self.turn_in(self.session, from, to, status);
    }

    fn turn_in(&mut self, session: SessionId, from: i64, to: i64, status: &str) {
        self.next += 1;
        let _rows = self
            .conn
            .execute(
                "INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![session, format!("seed-{}", self.next), status, from, to],
            )
            .unwrap();
    }
}

#[test]
fn approvals_and_finished_turns_score_and_declines_dont() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Meat", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run echo one").unwrap();
    let decide = |decision| {
        let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
        let approval = waiting
            .approvals
            .iter()
            .find(|a| a.status == mergetray_core::sessions::ApprovalStatus::Pending)
            .unwrap()
            .id;
        let _resolved = h
            .dispatch(Action::ResolveApproval {
                approval_id: approval,
                decision,
            })
            .unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
    };
    decide(ApprovalDecision::Accept);
    let _sent = h.follow_up(session.id, "run echo two").unwrap();
    decide(ApprovalDecision::Decline);

    let meat = meat(&h, 1);
    assert_eq!(items(&meat, MeatSource::Prompts), 2);
    assert_eq!(items(&meat, MeatSource::Approvals), 1);
    assert_eq!(items(&meat, MeatSource::Stops), 1);
    assert_eq!(items(&meat, MeatSource::AgentSteps), 2);
    assert_eq!((meat.points, meat.count), (300, 6));
    assert_eq!(meat.score, Some(50));
    assert_eq!(meat.cut, Some(MeatCut::Sirloin));
}

#[test]
fn an_answer_scores_though_its_log_entry_is_redacted() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Ask", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "ask").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForInput);
    let _answered = h
        .dispatch(Action::AnswerSessionQuestion {
            approval_id: waiting.approvals[0].id,
            answers: std::collections::BTreeMap::from([(
                "choice".to_owned(),
                vec!["Simple".to_owned()],
            )]),
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let meat = meat(&h, 1);
    assert_eq!(items(&meat, MeatSource::Answers), 1);
    assert_eq!(meat.score, None, "three items are too few to grade");
    assert_eq!(meat.cut, None);
}

#[test]
fn only_what_a_person_did_scores() {
    let mut history = History::new();
    let accept = serde_json::json!({"decision": "accept"});
    for actor in ["agent", "automation", "sync"] {
        history.act_as(TODAY, actor, "resolve_approval", &accept, None);
        history.act_as(
            TODAY,
            actor,
            "merge_pull_request",
            &serde_json::json!({}),
            None,
        );
    }
    history.act(TODAY, "set_sources_read", &serde_json::json!({}));
    history.act(TODAY, "suggest_session_follow_up", &serde_json::json!({}));
    history.act(TODAY, "accept_context_edits", &serde_json::json!({}));
    history.act(TODAY, "a_kind_from_long_ago", &serde_json::json!({}));
    history.turn(TODAY, TODAY + 1, "failed");
    history.turn(TODAY, TODAY + 1, "interrupted");
    assert!(
        history
            .h
            .follow_up(SessionId::generate(), "continue")
            .is_err()
    );
    let failed = meat(&history.h, 7);
    assert_eq!((failed.points, failed.count), (0, 0));
    assert!(failed.sources.is_empty());

    history.act(TODAY, "merge_pull_request", &serde_json::json!({}));
    let merged = meat(&history.h, 7);
    assert_eq!((merged.points, merged.count), (50, 1));
}

#[test]
fn a_queued_message_counts_once() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Queue", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run echo one").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
    let _queued = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "keep going".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _resolved = h
        .dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals[0].id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _pass = h.core.run_workflows();
    wait_until("the queued message to run", || {
        let detail = h.session(session.id);
        detail.queued_messages.is_empty()
            && detail.summary.session.state == SessionState::Idle
            && items(&meat(&h, 1), MeatSource::AgentSteps) == 2
    });
    assert_eq!(h.log("send_queued_message").len(), 1);
    let meat = meat(&h, 1);
    assert_eq!(items(&meat, MeatSource::KeepGoing), 1);
    assert_eq!(meat.count, 5, "{:?}", meat.sources);
}

#[test]
fn context_autosaves_count_once_an_hour_for_each_stream() {
    let h = harness();
    let first = h.create("First", None, None);
    let second = h.create("Second", None, None);
    let edit = |stream: StreamId, text: &str| {
        let _saved = h
            .dispatch(Action::EditContext {
                stream_id: stream,
                base_revision: h.detail(stream).context.revision,
                markdown: text.to_owned(),
                reason: String::new(),
            })
            .unwrap();
    };
    for text in ["Dra", "Draft", "Draft one"] {
        edit(first, text);
    }
    edit(second, "Another");
    assert_eq!(items(&meat(&h, 1), MeatSource::Context), 2);
    h.clock.advance_millis(HOUR);
    edit(first, "Draft two");
    assert_eq!(items(&meat(&h, 1), MeatSource::Context), 3);
}

#[test]
fn longer_periods_add_points_rather_than_average_hours() {
    let mut history = History::new();
    history.approve(TODAY, 1);
    history.prompt(TODAY + HOUR, 4);
    for days in [1, 7, 90, 365] {
        let meat = meat(&history.h, days);
        assert_eq!(meat.score, Some(20), "{days} days");
        assert_eq!(meat.cut, Some(MeatCut::Chuck));
        let row = meat.rows.last().unwrap();
        assert_eq!(row.hours.len(), 24);
        assert_eq!((row.hours[0].points, row.hours[0].count), (100, 1));
        assert_eq!((row.hours[1].points, row.hours[1].count), (0, 4));
    }
    assert_eq!(meat(&history.h, 1).rows.len(), 1);
    assert_eq!(meat(&history.h, 30).rows.len(), 30);
    assert_eq!(meat(&history.h, 90).rows.len(), 13);

    let metrics = metrics::metrics(&history.h, 1, None);
    assert_eq!((metrics.bucket_hours, metrics.series.len()), (1, 24));
    assert_eq!(metrics::metrics(&history.h, 7, None).bucket_hours, 24);
    assert_eq!(metrics::metrics(&history.h, 90, None).bucket_hours, 168);
}

#[test]
fn days_start_at_local_midnight() {
    let mut history = History::new();
    history.approve(TODAY - HOUR, 5);
    assert_eq!(meat(&history.h, 1).count, 0);
    // Two and a half hours east, that was already half past one today.
    let east = meat_with(&history.h, 1, None, 150);
    assert_eq!(east.count, 5);
    assert_eq!(east.rows[0].hours[1].count, 5);
}

#[test]
fn one_repository_scores_only_its_own_work() {
    let mut history = History::new();
    let widgets = history.h.register_clone("widgets");
    let gadgets = history.h.register_clone("gadgets");
    let stream = history.h.create("Widgets", Some(widgets.repository), None);
    let session = history.add_session(stream);
    history.forget_setup();
    let merge = serde_json::json!({});
    history.act_as(TODAY, "human", "merge_pull_request", &merge, Some(stream));
    history.turn_in(session, TODAY, TODAY + 1, "completed");
    history.approve(TODAY, 1);
    let count = |repository| meat_with(&history.h, 7, repository, 0).count;
    assert_eq!(count(None), 3);
    assert_eq!(count(Some(widgets.repository)), 2);
    assert_eq!(count(Some(gadgets.repository)), 0);

    // Continuing a run is logged without its stream.
    let run: String = history
        .conn
        .query_row(
            "SELECT id FROM stream_runs WHERE stream_id = ?1",
            [stream],
            |row| row.get(0),
        )
        .unwrap();
    history.act(
        TODAY,
        "continue_stream_run",
        &serde_json::json!({"runId": run, "visit": 1, "choice": {"kind": "start"}}),
    );
    let count = |repository| meat_with(&history.h, 7, repository, 0).count;
    assert_eq!(count(Some(widgets.repository)), 3);
    assert_eq!(count(Some(gadgets.repository)), 0);
}

#[test]
fn pod_hours_are_finished_hours_no_person_touched() {
    let mut history = History::new();
    let night = TODAY - DAY;
    // 01:30 to 05:10 touches five hours; a terminal at 03:20 rules one out.
    history.turn(
        night + 3 * HOUR / 2,
        night + 5 * HOUR + HOUR / 6,
        "completed",
    );
    history.turn(night + 2 * HOUR, night + 3 * HOUR, "completed");
    history.act(
        night + 3 * HOUR + HOUR / 3,
        "open_terminal",
        &serde_json::json!({}),
    );
    // What the app did by itself doesn't.
    history.act(night + 4 * HOUR, "set_sources_read", &serde_json::json!({}));
    // Closed at the next launch: a shut laptop, not a night of work.
    history.turn(night + 10 * HOUR, night + 20 * HOUR, "interrupted");
    let meat_now = meat(&history.h, 7);
    assert_eq!(meat_now.pod_hours, 4);
    let yesterday = &meat_now.rows[5].hours;
    assert_eq!(yesterday[3].pod_hours, 0);
    assert_eq!(yesterday[4].pod_hours, 1);
    assert_eq!(
        meat_now.count, 2,
        "pod hours are a label; the turns are what score"
    );

    // The hour that's still going isn't one yet.
    let now = history.h.clock.now().as_millis();
    history.turn(now, now, "completed");
    assert_eq!(meat(&history.h, 7).pod_hours, 4);
    history.h.clock.advance_millis(HOUR);
    assert_eq!(meat(&history.h, 7).pod_hours, 5);
}

#[test]
fn talking_to_the_oracle_rules_out_a_pod_hour_without_scoring() {
    let mut history = History::new();
    let oracle = match history.h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let night = TODAY - DAY;
    history.turn(night + HOUR, night + 3 * HOUR, "completed");
    assert_eq!(meat(&history.h, 7).pod_hours, 2);

    history.act_as(
        night + HOUR + HOUR / 2,
        "human",
        "send_follow_up",
        &serde_json::json!({"text": "keep going", "files": []}),
        Some(oracle),
    );
    let after = meat(&history.h, 7);
    assert_eq!(after.pod_hours, 1);
    assert_eq!((after.points, after.count), (100, 1), "only the turn");
}

#[test]
fn the_streak_is_the_same_in_every_range() {
    let mut history = History::new();
    for day in 1..=10 {
        history.approve(TODAY - day * DAY, 5);
    }
    // Agents alone keep a streak going, and an unfinished low day doesn't end it.
    for step in 0..5 {
        history.turn(
            TODAY - 11 * DAY + step,
            TODAY - 11 * DAY + step + 1,
            "completed",
        );
    }
    history.prompt(TODAY, 5);
    for days in [1, 7, 30, 365] {
        let streak = meat(&history.h, days).streak;
        assert_eq!((streak.days, streak.level, streak.a5), (11, 11, true));
    }
    history.h.clock.advance_millis(DAY);
    assert_eq!(meat(&history.h, 7).streak.days, 0);
}
