//! Archiving (closing) a stream stops everything still running in it:
//! sessions, terminals, preview servers, and workflow runs. Other streams'
//! processes keep running.

use mergetray_core::domain::EnvironmentState;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::{SessionId, TerminalId};
use mergetray_core::sessions::SessionState;
use serde_json::json;

use super::external_actions::{body, read_thread_token, tool};

use super::*;

impl Harness {
    fn session_state(&self, session_id: SessionId) -> (SessionState, bool) {
        let session = self
            .core
            .session_detail(session_id)
            .unwrap()
            .summary
            .session;
        (session.state, session.ended_at.is_some())
    }

    fn terminal_running(&self, stream_id: StreamId, terminal_id: TerminalId) -> bool {
        self.terminal(stream_id, terminal_id).running
    }
}

#[test]
fn archiving_stops_the_streams_sessions_and_terminals_but_not_another_streams() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let archived = h.create("Throwaway", Some(fixture.repository), None);
    let other = h.create("Keep going", Some(fixture.repository), None);

    let (idle, _) = h.start_session(archived, "reply ready").unwrap();
    let _idle = h.wait_for_state(idle.id, SessionState::Idle);
    let (working, _) = h.start_session(archived, "hang").unwrap();
    let _working = h.wait_for_state(working.id, SessionState::Working);
    let (terminal, _) = h.open_terminal(archived);

    let (elsewhere, _) = h.start_session(other, "hang").unwrap();
    let _elsewhere = h.wait_for_state(elsewhere.id, SessionState::Working);
    let (other_terminal, _) = h.open_terminal(other);

    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: archived,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert_eq!(h.log("set_attention")[0].status, ActionStatus::Succeeded);
    assert_eq!(
        h.detail(archived).summary.effective_attention,
        Attention::Done
    );

    // The working session is interrupted and the idle one ended.
    wait_until("the working session stops", || {
        !h.session_state(working.id).0.is_active()
    });
    assert_eq!(h.session_state(idle.id), (SessionState::Idle, true));
    assert!(!h.terminal_running(archived, terminal.id));

    // With nothing left running, the worktree is retired once the
    // interrupted session has settled.
    wait_until("the worktree retires", || {
        let _pass = h.core.run_workflows();
        h.detail(archived).environment.unwrap().environment.state == EnvironmentState::Retired
    });
    // Once settled, the interrupted session is ended like the idle one.
    wait_until("the interrupted session ends", || {
        let _pass = h.core.run_workflows();
        h.session_state(working.id).1
    });

    // Nothing in the other stream was touched.
    assert_eq!(
        h.session_state(elsewhere.id),
        (SessionState::Working, false)
    );
    assert!(h.terminal_running(other, other_terminal.id));
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: elsewhere.id,
        })
        .unwrap();
}

#[test]
fn cancelling_a_stream_stops_its_sessions_too() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Abandoned", Some(fixture.repository), None);
    let (working, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(working.id, SessionState::Working);

    let _cancelled = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Cancelled,
        })
        .unwrap();
    wait_until("the session stops", || {
        !h.session_state(working.id).0.is_active()
    });
}

#[test]
fn an_agent_resolving_its_stream_ends_the_others_but_keeps_its_own_session() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Resolved", Some(fixture.repository), None);
    let (closer, _) = h.start_session(stream, "reply ready").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&closer));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let _idle = h.wait_for_state(closer.id, SessionState::Idle);
    let (working, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(working.id, SessionState::Working);

    // An agent's close stops the other sessions, as a person's does.
    let resolved = body(&tool(&socket, &token, "resolve_stream", &json!({})));
    assert_eq!(resolved["resolved"], true, "{resolved}");
    // The working session is interrupted, then ended once it settles.
    wait_until("the working session ends", || {
        let _pass = h.core.run_workflows();
        h.session_state(working.id).1
    });
    assert!(!h.session_state(working.id).0.is_active());
    assert_eq!(h.session_state(closer.id), (SessionState::Idle, false));
}

#[test]
fn automation_closing_a_stream_stops_a_working_session() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Merged while busy", Some(fixture.repository), None);
    let (working, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(working.id, SessionState::Working);

    let _done = h
        .core
        .dispatch(
            Actor::Sync,
            Action::SetAttention {
                stream_id: stream,
                change: AttentionChange::Done,
            },
        )
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Done
    );
    wait_until("the working session ends", || {
        let _pass = h.core.run_workflows();
        h.session_state(working.id).1
    });
}

#[test]
fn automation_closing_a_stream_ends_its_idle_sessions_and_closes_its_terminals() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Merged", Some(fixture.repository), None);
    let (idle, _) = h.start_session(stream, "reply ready").unwrap();
    let _idle = h.wait_for_state(idle.id, SessionState::Idle);
    let (terminal, _) = h.open_terminal(stream);

    let _done = h
        .core
        .dispatch(
            Actor::Automation,
            Action::SetAttention {
                stream_id: stream,
                change: AttentionChange::Done,
            },
        )
        .unwrap();
    assert_eq!(h.session_state(idle.id), (SessionState::Idle, true));
    assert!(!h.terminal_running(stream, terminal.id));
    assert_eq!(
        h.detail(stream).environment.unwrap().environment.state,
        EnvironmentState::Retired
    );
}
