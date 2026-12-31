//! One-shot event watches: an idle coordinator is woken once, with one message,
//! when a session, stream or workflow run it named changes.

use mergetray_core::actions::AttentionChange;
use mergetray_core::domain::SnoozeScope;
use mergetray_core::events::EventPayload;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::SessionId;
use mergetray_core::pulls::ChecksState;
use mergetray_core::readiness::ReadinessCategory;
use mergetray_core::sessions::{
    ApprovalStatus, EventWatchFilter, EventWatchStatus, ExecutionPolicy, SessionItem,
    SessionProvider, SessionState,
};
use mergetray_core::time::Clock as _;
use serde_json::json;

use super::external_actions::{body, read_thread_token, tool};
use super::*;

/// An idle coordinator, and the child stream it hands work to.
struct Watching {
    h: Harness,
    root: StreamId,
    child: StreamId,
    coordinator: SessionId,
    /// Keeps the clone on disk.
    _fixture: CloneFixture,
}

fn sessions_filter(ids: &[SessionId]) -> EventWatchFilter {
    EventWatchFilter {
        session_ids: ids.to_vec(),
        ..EventWatchFilter::default()
    }
}

fn streams_filter(ids: &[StreamId]) -> EventWatchFilter {
    EventWatchFilter {
        stream_ids: ids.to_vec(),
        ..EventWatchFilter::default()
    }
}

fn watching_with(h: Harness, provider: SessionProvider) -> Watching {
    let fixture = h.register_clone("watches");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let coordinator = h
        .start_with(root, provider, "reply Delegated", false)
        .unwrap()
        .id;
    let _idle = h.wait_for_state(coordinator, SessionState::Idle);
    Watching {
        h,
        root,
        child,
        coordinator,
        _fixture: fixture,
    }
}

fn watching() -> Watching {
    watching_with(harness(), SessionProvider::Codex)
}

type Stop = fn(&Watching);

impl Watching {
    fn watch(
        &self,
        filter: EventWatchFilter,
        after: Option<i64>,
    ) -> Result<ActionOutcome, CoreError> {
        self.h.core.dispatch(
            Actor::Agent {
                session_id: self.coordinator,
            },
            Action::WatchEvents {
                session_id: self.coordinator,
                filter,
                after,
            },
        )
    }

    fn status(&self) -> Option<EventWatchStatus> {
        self.h
            .session(self.coordinator)
            .event_watch
            .map(|watch| watch.status)
    }

    /// The wake messages the coordinator has been sent.
    fn wakeups(&self) -> Vec<String> {
        self.h
            .session(self.coordinator)
            .items
            .into_iter()
            .filter_map(|record| match record.item {
                SessionItem::UserMessage { text } if text.starts_with("MergeTray: ") => Some(text),
                _ => None,
            })
            .collect()
    }

    fn pass_until_woken(&self, times: usize) -> String {
        wait_until("the coordinator to be woken and finish", || {
            let _pass = self.h.core.run_workflows();
            self.wakeups().len() == times
                && self.h.session(self.coordinator).summary.session.state == SessionState::Idle
        });
        self.wakeups().pop().unwrap()
    }

    fn finish_child(&self) -> SessionId {
        let (session, _) = self.h.start_session(self.child, "reply Built").unwrap();
        let _idle = self.h.wait_for_state(session.id, SessionState::Idle);
        session.id
    }

    fn ended_reason(&self) -> Option<String> {
        self.h
            .detail(self.root)
            .events
            .into_iter()
            .find_map(|event| match event.payload {
                EventPayload::SessionWatchEnded { reason, .. } => Some(reason),
                _ => None,
            })
    }
}

#[test]
fn an_idle_coordinator_of_any_agent_is_woken_once_when_a_child_finishes() {
    for provider in [
        SessionProvider::Codex,
        SessionProvider::ClaudeCode,
        SessionProvider::Pi,
        SessionProvider::Antigravity,
    ] {
        let w = watching_with(harness(), provider);
        let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
        let _pass = w.h.core.run_workflows();
        assert_eq!(w.status(), Some(EventWatchStatus::Armed));
        assert!(w.wakeups().is_empty());

        let worker = w.finish_child();
        let message = w.pass_until_woken(1);
        assert!(message.contains("session_turn_finished"), "{message}");
        assert!(message.contains(&worker.to_string()), "{message}");
        assert!(!message.contains("Built"), "no transcript text: {message}");

        let _another = w.finish_child();
        let _pass = w.h.core.run_workflows();
        assert_eq!(w.wakeups().len(), 1, "a watch fires once");
        assert_eq!(w.status(), None);
        let fired = w.h.log("fire_event_watch");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].status, ActionStatus::Succeeded);
    }
}

#[test]
fn failures_and_approvals_wake_the_coordinator_and_leave_the_approval_to_the_person() {
    let w = watching();
    let (failing, _) = w.h.start_session(w.child, "hang").unwrap();
    let _working = w.h.wait_for_state(failing.id, SessionState::Working);
    let _armed = w.watch(sessions_filter(&[failing.id]), None).unwrap();
    let _stopped =
        w.h.dispatch(Action::InterruptSession {
            session_id: failing.id,
        })
        .unwrap();
    let _stopped = w.h.wait_for_state(failing.id, SessionState::Interrupted);
    let _again = w.h.follow_up(failing.id, "fail").unwrap();
    let _failed = w.h.wait_for_state(failing.id, SessionState::Failed);
    let message = w.pass_until_woken(1);
    // Everything found in one pass shares a message.
    assert!(message.contains("interrupted"), "{message}");
    assert!(message.contains("failed"), "{message}");

    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    let (asking, _) = w.h.start_session(w.child, "run echo hi").unwrap();
    let _waiting =
        w.h.wait_for_state(asking.id, SessionState::WaitingForApproval);
    let message = w.pass_until_woken(2);
    assert!(message.contains("approval_requested"), "{message}");
    assert!(message.contains("waiting on a person"), "{message}");
    assert_eq!(
        w.h.session(asking.id).approvals[0].status,
        ApprovalStatus::Pending
    );
}

#[test]
fn work_that_finished_around_registration_is_never_missed() {
    let w = watching();
    let socket = w.h.worktrees.path().join("watches.control.sock");
    let _server = ControlServer::start(Arc::clone(&w.h.core), socket.clone()).unwrap();
    let token = read_thread_token(&sessions::thread_start_params(
        &w.h.session(w.coordinator).summary.session,
    ));
    let cursor = body(&tool(&socket, &token, "list_events", &json!({})))["latestCursor"].clone();
    let worker = w.finish_child();

    // Finished before registering: its state says so, and nothing fires.
    let watch = body(&tool(
        &socket,
        &token,
        "watch_events",
        &json!({"sessionIds": [worker]}),
    ));
    assert_eq!(watch["targets"][0]["state"], "idle", "{watch}");
    assert_eq!(watch["wakeupsLeft"], 10);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));

    let listed = body(&tool(&socket, &token, "list_event_watches", &json!({})));
    assert_eq!(listed["watches"][0]["status"], "armed");
    assert_eq!(listed["watches"][0]["sessionIds"], json!([worker]));
    let _cancelled = body(&tool(&socket, &token, "cancel_event_watch", &json!({})));
    assert_eq!(w.status(), None);

    // Finished between reading a cursor and registering from it.
    let _watch = body(&tool(
        &socket,
        &token,
        "watch_events",
        &json!({"sessionIds": [worker], "after": cursor}),
    ));
    let _message = w.pass_until_woken(1);
}

#[test]
fn a_busy_coordinator_is_woken_after_its_turn_and_never_by_its_own_events() {
    let w = watching();
    let _busy = w.h.follow_up(w.coordinator, "run echo busy").unwrap();
    let waiting =
        w.h.wait_for_state(w.coordinator, SessionState::WaitingForApproval);
    // Its own stream too, whose only events are its own.
    let _armed = w.watch(streams_filter(&[w.root, w.child]), None).unwrap();
    let worker = w.finish_child();
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));

    let _approved =
        w.h.dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals[0].id,
            decision: mergetray_core::sessions::ApprovalDecision::Accept,
        })
        .unwrap();
    let message = w.pass_until_woken(1);
    assert!(message.contains(&worker.to_string()), "{message}");

    let _armed = w.watch(streams_filter(&[w.root]), None).unwrap();
    let _turn = w.h.follow_up(w.coordinator, "reply Own turn").unwrap();
    let _idle = w.h.wait_for_state(w.coordinator, SessionState::Idle);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));
}

#[test]
fn default_kinds_skip_pull_request_changes_that_do_not_matter() {
    let w = watching();
    let pr = w.h.open_pr(w.child, "Child change").unwrap();
    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    let change = |checks| {
        w.h.github
            .update_pull_request(pr.snapshot.number, |snapshot| {
                snapshot.checks.state = checks;
            });
        let _refreshed =
            w.h.dispatch(Action::RefreshPullRequest {
                pull_request_id: pr.id,
            })
            .unwrap();
    };
    change(ChecksState::Passing);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));
    change(ChecksState::Failing);
    let message = w.pass_until_woken(1);
    assert!(message.contains("checks_failed"), "{message}");
}

#[test]
fn a_restart_while_armed_or_before_sending_still_wakes_once() {
    let mut h = harness();
    let database = h.worktrees.path().join("watches.sqlite");
    tasks::reopen(&mut h, &database);
    let mut w = watching_with(h, SessionProvider::Codex);
    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    tasks::reopen(&mut w.h, &database);
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));

    let _worker = w.finish_child();
    let _fired =
        w.h.core
            .dispatch(
                Actor::Automation,
                Action::FireEventWatch {
                    session_id: w.coordinator,
                },
            )
            .unwrap();
    tasks::reopen(&mut w.h, &database);
    let _message = w.pass_until_woken(1);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.wakeups().len(), 1);
}

#[test]
fn interrupting_ending_closing_or_cancelling_prevents_the_wakeup() {
    let stops: [(&str, Stop); 4] = [
        ("interrupted", |w| {
            let _busy = w.h.follow_up(w.coordinator, "hang").unwrap();
            let _working = w.h.wait_for_state(w.coordinator, SessionState::Working);
            let _stopped =
                w.h.dispatch(Action::InterruptSession {
                    session_id: w.coordinator,
                })
                .unwrap();
            let _stopped = w.h.wait_for_state(w.coordinator, SessionState::Interrupted);
        }),
        ("ended", |w| {
            let _ended =
                w.h.dispatch(Action::EndSession {
                    session_id: w.coordinator,
                })
                .unwrap();
        }),
        ("closed", |w| {
            let _done =
                w.h.dispatch(Action::SetAttention {
                    stream_id: w.child,
                    change: AttentionChange::Cancelled,
                })
                .unwrap();
            // Closed by its own agent, whose session stays open.
            let _closed =
                w.h.core
                    .dispatch(
                        Actor::Agent {
                            session_id: w.coordinator,
                        },
                        Action::SetAttention {
                            stream_id: w.root,
                            change: AttentionChange::Cancelled,
                        },
                    )
                    .unwrap();
        }),
        ("wait was cancelled", |w| {
            let _cancelled =
                w.h.dispatch(Action::CancelEventWatch {
                    session_id: w.coordinator,
                })
                .unwrap();
        }),
    ];
    for (reason, stop) in stops {
        let w = watching();
        let other = w.h.create("Elsewhere", None, None);
        let _armed = w.watch(streams_filter(&[other]), None).unwrap();
        stop(&w);
        assert_eq!(w.status(), None, "{reason}");
        let recorded = w.ended_reason().unwrap();
        assert!(recorded.contains(reason), "{recorded}");
    }

    // A wakeup that fired but wasn't sent goes too.
    let w = watching();
    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    let _worker = w.finish_child();
    let _fired =
        w.h.core
            .dispatch(
                Actor::Automation,
                Action::FireEventWatch {
                    session_id: w.coordinator,
                },
            )
            .unwrap();
    assert_eq!(w.h.session(w.coordinator).queued_messages.len(), 1);
    let _ended =
        w.h.dispatch(Action::EndSession {
            session_id: w.coordinator,
        })
        .unwrap();
    assert!(w.h.session(w.coordinator).queued_messages.is_empty());
}

#[test]
fn a_snooze_holds_the_wakeup_until_it_ends() {
    let w = watching();
    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    let snooze = |millis: i64| {
        let _snoozed =
            w.h.dispatch(Action::SetAttention {
                stream_id: w.root,
                change: AttentionChange::Snoozed {
                    until: Some(w.h.clock.now().plus_millis(millis)),
                    scope: Some(SnoozeScope::Stream),
                },
            })
            .unwrap();
    };
    let (worker, _) = w.h.start_session(w.child, "hang").unwrap();
    // Codex can accept the turn before its start notification wakes the parent.
    wait_until("the child's turn to start", || {
        w.h.session(worker.id).turns.len() == 1
    });
    snooze(60_000);
    let _stopped =
        w.h.dispatch(Action::InterruptSession {
            session_id: worker.id,
        })
        .unwrap();
    let _stopped = w.h.wait_for_state(worker.id, SessionState::Interrupted);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), Some(EventWatchStatus::Armed));
    w.h.clock.advance_millis(60_001);
    let _message = w.pass_until_woken(1);

    // Snoozed between firing and sending.
    let _armed = w.watch(streams_filter(&[w.child]), None).unwrap();
    let _worker = w.finish_child();
    let _fired =
        w.h.core
            .dispatch(
                Actor::Automation,
                Action::FireEventWatch {
                    session_id: w.coordinator,
                },
            )
            .unwrap();
    snooze(60_000);
    // The runner may have selected the session just before the snooze.
    assert!(
        w.h.core
            .dispatch(
                Actor::Automation,
                Action::SendQueuedMessage {
                    session_id: w.coordinator,
                    message_id: None,
                }
            )
            .is_err()
    );
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.wakeups().len(), 1);
    w.h.clock.advance_millis(60_001);
    let _message = w.pass_until_woken(2);
}

#[test]
fn ten_wakeups_without_a_person_stop_the_loop_until_they_send_a_message() {
    let w = watching();
    let worker = w.finish_child();
    let again = || {
        let _armed = w.watch(sessions_filter(&[worker]), None).unwrap();
        let _turn = w.h.follow_up(worker, "reply Again").unwrap();
        wait_until("the worker's next turn", || {
            w.h.session(worker).summary.session.state == SessionState::Idle
        });
    };
    for count in 1..=10 {
        again();
        let _message = w.pass_until_woken(count);
    }
    again();
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.wakeups().len(), 10);
    let stopped = w.h.session(w.coordinator).event_watch.unwrap();
    assert_eq!(stopped.status, EventWatchStatus::Stopped);
    assert!(stopped.reason.unwrap().contains("10 wakeups"));
    assert_eq!(
        w.h.detail(w.root).summary.readiness.category,
        ReadinessCategory::NeedsYou
    );

    let _person = w.h.follow_up(w.coordinator, "reply Carry on").unwrap();
    let _idle = w.h.wait_for_state(w.coordinator, SessionState::Idle);
    assert_eq!(w.status(), None);
    again();
    let _message = w.pass_until_woken(11);
}

#[test]
fn watches_check_their_targets_and_session_when_set_and_again_before_firing() {
    let w = watching();
    let outside = w.h.create("Outside", None, None);
    let set_reads = |allow| {
        w.h.update_settings(|settings| settings.allow_cross_stream_reads_mcp = allow);
    };
    set_reads(false);
    let refused = |filter: EventWatchFilter, why: &str| {
        let error = w.watch(filter, None).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
        assert_eq!(w.h.log("watch_events")[0].status, ActionStatus::Failed);
    };
    refused(streams_filter(&[outside]), "own stream tree");
    refused(sessions_filter(&[w.coordinator]), "itself");
    refused(EventWatchFilter::default(), "between 1 and 20");
    refused(streams_filter(&[w.child; 21]), "between 1 and 20");
    assert!(
        w.h.dispatch(Action::WatchEvents {
            session_id: w.coordinator,
            filter: streams_filter(&[w.child]),
            after: None,
        })
        .is_err(),
        "only the session itself can watch"
    );
    assert!(
        w.h.dispatch(Action::FireEventWatch {
            session_id: w.coordinator,
        })
        .is_err(),
        "only the runner fires a watch"
    );

    set_reads(true);
    let _armed = w.watch(streams_filter(&[outside]), None).unwrap();
    let ActionOutcome::SessionStarted {
        session: limited, ..
    } =
        w.h.dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: w.child,
            prompt: "reply Limited".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    assert!(
        w.h.core
            .dispatch(
                Actor::Agent {
                    session_id: limited.id
                },
                Action::WatchEvents {
                    session_id: limited.id,
                    filter: streams_filter(&[w.child]),
                    after: None,
                },
            )
            .is_err()
    );

    set_reads(false);
    let _pass = w.h.core.run_workflows();
    assert_eq!(w.status(), None);
    assert!(w.ended_reason().unwrap().contains("own stream tree"));
}
