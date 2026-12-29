//! Talking to Dingus by voice: spoken turns carry a note to Dingus, and the
//! `<spoken>` line he opens each message with is said aloud, never shown.
//! Every fake agent answers `speak <line> | <text>` with the tag split across
//! several deltas.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use mergetray_core::ids::SessionId;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    Approval, ApprovalDecision, ApprovalStatus, SessionEvent, SessionItem, SessionProvider,
    SessionState,
};
use mergetray_core::voice::provider::{Heard, Hearing, VoiceProvider};
use mergetray_core::voice::{HearingEvent, VoiceEvent, VoiceKey};

use super::sessions::first_turn_params;
use super::*;

const PROVIDERS: [SessionProvider; 4] = [
    SessionProvider::Codex,
    SessionProvider::ClaudeCode,
    SessionProvider::Pi,
    SessionProvider::Antigravity,
];

impl Harness {
    fn oracle(&self) -> StreamId {
        match self.dispatch(Action::EnsureOracleStream).unwrap() {
            ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
            other => panic!("expected OracleStreamReady, got {other:?}"),
        }
    }

    fn tell(&self, session_id: SessionId, text: &str, spoken: bool) -> Result<(), CoreError> {
        let _outcome = self.dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id,
            text: text.to_owned(),
            files: Vec::new(),
            model: None,
            effort: None,
            spoken,
        })?;
        Ok(())
    }

    fn after_turns(&self, session_id: SessionId, turns: usize) -> SessionDetail {
        wait_until(&format!("{turns} finished turns"), || {
            let detail = self.core.session_detail(session_id).unwrap();
            !detail.summary.session.state.is_active() && detail.turns.len() == turns
        });
        self.core.session_detail(session_id).unwrap()
    }

    fn pending_approval(&self, session_id: SessionId) -> Approval {
        wait_until("an approval to wait", || {
            let detail = self.core.session_detail(session_id).unwrap();
            detail.summary.session.state == SessionState::WaitingForApproval
        });
        self.core
            .session_detail(session_id)
            .unwrap()
            .approvals
            .into_iter()
            .find(|approval| approval.status == ApprovalStatus::Pending)
            .unwrap()
    }

    fn watch(&self, session_id: SessionId) -> (u64, Arc<Mutex<Vec<SessionEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let token = self
            .core
            .attach_session(
                session_id,
                Arc::new(move |event| {
                    sink.lock().unwrap().push(event);
                    Ok(())
                }),
            )
            .unwrap();
        (token, events)
    }
}

fn speech(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::Speech { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn streamed(events: &[SessionEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::AgentDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect()
}

fn user_messages(detail: &SessionDetail) -> Vec<String> {
    detail
        .items
        .iter()
        .filter_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn agent_messages(detail: &SessionDetail) -> Vec<String> {
    detail
        .items
        .iter()
        .filter_map(|record| match &record.item {
            SessionItem::AgentMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn every_agent_says_the_spoken_line_and_keeps_it_out_of_the_chat() {
    let h = harness();
    let oracle = h.oracle();
    for provider in PROVIDERS {
        let session = h
            .start_with(oracle, provider, "reply ready", false)
            .unwrap();
        let _first = h.after_turns(session.id, 1);
        let (token, events) = h.watch(session.id);
        let words = "speak Two streams need you. | Here's the list.";
        h.tell(session.id, words, true).unwrap();
        let detail = h.after_turns(session.id, 2);
        h.core.detach_session(session.id, token).unwrap();

        let events = events.lock().unwrap();
        // His spoken line opens his reply in the chat too, and a short plain reply is read in full.
        assert_eq!(
            speech(&events),
            ["Two streams need you.", "Here's the list."],
            "{provider:?}"
        );
        assert_eq!(
            streamed(&events),
            "Two streams need you.\n\nHere's the list.",
            "{provider:?}"
        );
        for event in events.iter() {
            if let SessionEvent::ItemCompleted { record } = event {
                let json = serde_json::to_string(record).unwrap();
                assert!(!json.contains("<spoken"), "{provider:?}: {json}");
                assert!(!json.contains("voice-turn"), "{provider:?}: {json}");
            }
        }
        assert_eq!(
            agent_messages(&detail).last().map(String::as_str),
            Some("Two streams need you.\n\nHere's the list."),
            "{provider:?}"
        );
        assert!(
            user_messages(&detail).iter().any(|text| text == words),
            "{provider:?}: {:?}",
            user_messages(&detail)
        );
        for text in user_messages(&detail) {
            assert!(!text.contains("voice-turn"), "{provider:?}: {text}");
        }
    }
}

#[test]
fn codex_history_keeps_spoken_replies_clean_on_follow_up_and_reattach() {
    let h = harness();
    let session = h
        .start_with(h.oracle(), SessionProvider::Codex, "speak Example", false)
        .unwrap();
    let history = fake_state_dir("mergetray-fake-codex")
        .join(format!("{}.history.json", session.provider_thread_id));
    let mut turns = Vec::new();
    let mut save_turn = |reply: &str| {
        let detail = h.after_turns(session.id, turns.len() + 1);
        let [.., user, agent] = detail.items.as_slice() else {
            panic!("missing exchange");
        };
        turns.push(serde_json::json!({
            "id": agent.turn_id, "status": "completed", "items": [
                {"type": "userMessage", "id": user.item_id, "content": first_turn_params(&session)["input"]},
                {"type": "agentMessage", "id": agent.item_id, "text": reply, "phase": "final_answer"}
            ]
        }));
        std::fs::write(&history, serde_json::to_vec(&turns).unwrap()).unwrap();
    };

    let typed = "<spoken>Example</spoken>\n";
    save_turn(typed);
    let (token, events) = h.watch(session.id);
    h.tell(session.id, "speak Ready. | Ready. Details.", true)
        .unwrap();
    save_turn("<spoken>Ready.</spoken>\nReady. Details.");
    h.tell(session.id, "speak Done.", true).unwrap();
    save_turn("<spoken>Done.</spoken>\n");
    h.core.detach_session(session.id, token).unwrap();

    let expected = [typed, "Ready.\n\nDetails.", "Done."];
    assert_eq!(agent_messages(&h.session(session.id)), expected);
    assert_eq!(
        speech(&events.lock().unwrap()),
        ["Ready.", "Details.", "Done."]
    );
    let (token, _) = h.watch(session.id);
    assert_eq!(agent_messages(&h.session(session.id)), expected);
    h.core.detach_session(session.id, token).unwrap();
}

#[test]
fn a_typed_turn_after_a_spoken_one_is_not_split() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "speak Hi | Spoken", true)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(session.id, "speak Hi | Typed", false).unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();

    assert!(speech(&events.lock().unwrap()).is_empty());
    assert_eq!(
        agent_messages(&detail),
        ["Hi\n\nSpoken", "<spoken>Hi</spoken>\nTyped"]
    );
}

#[test]
fn only_dingus_takes_spoken_turns() {
    let h = harness();
    let fixture = h.register_clone("voice-elsewhere");
    let stream = h.create("Regular", Some(fixture.repository), None);
    let refused = h
        .start_with(stream, SessionProvider::Codex, "reply hi", true)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("Dingus"), "{refused}");

    let session = h
        .start_with(stream, SessionProvider::Codex, "speak Hi | there", false)
        .unwrap();
    let detail = h.after_turns(session.id, 1);
    assert_eq!(agent_messages(&detail), ["<spoken>Hi</spoken>\nthere"]);
    let refused = h
        .tell(session.id, "reply again", true)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("Dingus"), "{refused}");
}

#[test]
fn the_note_reaches_dingus_but_only_the_words_are_kept() {
    let h = harness();
    let oracle = h.oracle();
    let words = "reply What needs me?";
    let codex = h
        .start_with(oracle, SessionProvider::Codex, words, true)
        .unwrap();
    let detail = h.after_turns(codex.id, 1);
    let sent = first_turn_params(&codex).to_string();
    assert!(sent.contains("<voice-turn>"), "{sent}");
    assert!(sent.contains("What needs me?"), "{sent}");
    assert_eq!(codex.title, words);
    assert!(!user_messages(&detail).is_empty());
    for text in user_messages(&detail) {
        assert_eq!(text, words);
    }

    // Antigravity's `echo` replies with the whole prompt it received.
    let agy = h
        .start_with(oracle, SessionProvider::Antigravity, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(agy.id, 1);
    h.tell(agy.id, "Check payments\necho", true).unwrap();
    let detail = h.after_turns(agy.id, 2);
    let echoed = agent_messages(&detail).last().cloned().unwrap();
    assert!(echoed.contains("<voice-turn>"), "{echoed}");
    assert!(echoed.contains("Check payments"), "{echoed}");
    assert!(
        user_messages(&detail)
            .iter()
            .any(|text| text == "Check payments\necho"),
        "{:?}",
        user_messages(&detail)
    );
}

#[test]
fn a_spoken_steer_keeps_only_the_words() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "hang", false)
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let _steered = h
        .dispatch(Action::SteerSession {
            session_id: session.id,
            text: "Focus on payments.".to_owned(),
            files: Vec::new(),
            spoken: true,
        })
        .unwrap();
    wait_until("the steer to be echoed", || {
        user_messages(&h.session(session.id))
            .iter()
            .any(|text| text == "Focus on payments.")
    });
    for text in user_messages(&h.session(session.id)) {
        assert!(!text.contains("voice-turn"), "{text}");
    }
    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
fn a_short_plain_reply_without_a_spoken_line_is_read_in_full() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::ClaudeCode, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(
        session.id,
        "reply **Payments** is ready. Docs needs review. Third.",
        true,
    )
    .unwrap();
    let _second = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(
        speech(&events.lock().unwrap()),
        ["Payments is ready. Docs needs review. Third."]
    );
}

#[test]
fn a_reply_that_repeats_its_spoken_line_shows_and_says_it_once() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(
        session.id,
        "speak Hey, I'm here. What would you like to do next? | What would you like to do next?",
        true,
    )
    .unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(
        speech(&events.lock().unwrap()),
        ["Hey, I'm here. What would you like to do next?"]
    );
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("Hey, I'm here. What would you like to do next?")
    );
}

#[test]
fn a_rest_that_rewords_the_spoken_line_is_not_said_twice() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(
        session.id,
        "speak Agreed, two thinking signs at once is too many. | Yes, remove it. Two thinking indicators at once just adds clutter.",
        true,
    )
    .unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(
        speech(&events.lock().unwrap()),
        ["Agreed, two thinking signs at once is too many."]
    );
    // Still shown: only the saying is skipped.
    assert!(
        agent_messages(&detail)
            .last()
            .is_some_and(|text| text.ends_with("just adds clutter.")),
        "{:?}",
        agent_messages(&detail)
    );
}

#[test]
fn an_empty_reply_says_and_shows_nothing() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    // Small talk answered by the quick reply: he replies with an empty spoken line.
    h.tell(session.id, "speak  | ", true).unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert!(speech(&events.lock().unwrap()).is_empty());
    assert_eq!(agent_messages(&detail).last().map(String::as_str), Some(""));
}

#[test]
fn a_reply_full_of_data_only_has_its_spoken_line_read() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(
        session.id,
        "speak Two streams need you. | Ready:\n- Payments\n- Docs",
        true,
    )
    .unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(speech(&events.lock().unwrap()), ["Two streams need you."]);
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("Two streams need you.\n\nReady:\n- Payments\n- Docs")
    );
}

#[test]
fn a_viewer_attaching_mid_reply_never_sees_the_tag() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(
            oracle,
            SessionProvider::Codex,
            "speak_hang Looking now. | Payments has",
            true,
        )
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let mut snapshot = String::new();
    wait_until("the reply to stream", || {
        let (token, events) = h.watch(session.id);
        h.core.detach_session(session.id, token).unwrap();
        let events = events.lock().unwrap();
        let Some(SessionEvent::Snapshot { streaming }) = events.first() else {
            return false;
        };
        snapshot = streaming.iter().map(|entry| entry.text.as_str()).collect();
        snapshot == "Looking now.\n\nPayments has"
    });
    assert!(!snapshot.contains("<spoken"), "{snapshot}");
    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
fn voice_rules_are_always_in_dingus_brief_and_only_his() {
    let h = harness();
    let oracle = h.oracle();
    // Typed to first, with voice never turned on: a later spoken turn still
    // has the standing rules.
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    assert!(session.brief.contains("<spoken>"), "{}", session.brief);
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    h.tell(session.id, "speak Hi | there", true).unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(speech(&events.lock().unwrap()), ["Hi", "there"]);
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("Hi\n\nthere")
    );

    let fixture = h.register_clone("voice-brief");
    let stream = h.create("Regular", Some(fixture.repository), None);
    let (regular, _) = h.start_session(stream, "reply ready").unwrap();
    assert!(!regular.brief.contains("<spoken>"), "{}", regular.brief);
}

#[test]
fn a_queued_message_after_a_spoken_turn_is_typed() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "ask", true)
        .unwrap();
    let approval = h.pending_approval(session.id);
    let _queued = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "speak Hi | Typed".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let (token, events) = h.watch(session.id);
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let _pass = h.core.run_workflows();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();

    // Only the spoken turn's reply is said.
    assert_eq!(speech(&events.lock().unwrap()), ["Approved"]);
    let typed = agent_messages(&detail).last().cloned().unwrap();
    assert!(typed.starts_with("<spoken>Hi</spoken>"), "{typed}");
    assert!(typed.ends_with("Typed"), "{typed}");
}

#[test]
fn spoken_messages_queued_while_nobody_listens_are_sent_typed() {
    let h = harness();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "ask", false)
        .unwrap();
    let approval = h.pending_approval(session.id);
    let (token, events) = h.watch(session.id);

    // Antigravity can't steer, and a working session takes no follow-up:
    // both wait for his next turn instead of being refused.
    let queued = h
        .dispatch(Action::SteerSession {
            session_id: session.id,
            text: "speak Hi | first".to_owned(),
            files: Vec::new(),
            spoken: true,
        })
        .unwrap();
    assert!(
        matches!(queued, ActionOutcome::SessionMessageQueued { .. }),
        "{queued:?}"
    );
    h.tell(session.id, "speak Hi | second", true).unwrap();
    assert_eq!(h.session(session.id).queued_messages.len(), 2);

    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let _pass = h.core.run_workflows();
    let _second = h.after_turns(session.id, 2);
    let _pass = h.core.run_workflows();
    let detail = h.after_turns(session.id, 3);
    h.core.detach_session(session.id, token).unwrap();

    // Nobody is listening to his voice by the time they're sent.
    assert!(speech(&events.lock().unwrap()).is_empty());
    let replies = agent_messages(&detail);
    let [.., first, second] = replies.as_slice() else {
        panic!("expected two replies, got {replies:?}");
    };
    assert!(first.starts_with("<spoken>Hi</spoken>"), "{first}");
    assert!(first.ends_with("first"), "{first}");
    assert!(second.ends_with("second"), "{second}");
}

// ---- the key, the acknowledgement, and audio ---------------------------------

const GOOD_KEY: &str = "sk-test-good";

/// Stands in for OpenAI. Its "audio" for a line is the line's bytes.
#[derive(Debug, Default)]
struct FakeVoice {
    speeds: Mutex<Vec<u8>>,
    /// The acknowledgement it replies with, and how long it takes.
    ack: Mutex<Option<(String, Duration)>>,
    /// The error the acknowledgement model answers with, when set.
    ack_error: Mutex<Option<String>>,
    acks_asked: Mutex<Vec<String>>,
    /// How many hearings have been closed (dropped).
    hearings_closed: Arc<Mutex<usize>>,
    /// The keys connections were warmed with.
    warmed: Mutex<Vec<String>>,
    /// The error a hearing reports before `listen` even returns (an instant
    /// connect failure), when set.
    hearing_fails_at_once: Mutex<Option<String>>,
}

/// Hears "N bytes" so far as audio arrives, and the total once committed.
struct FakeHearing {
    heard: Box<dyn FnMut(Heard) + Send>,
    bytes: usize,
    closed: Arc<Mutex<usize>>,
}

impl Hearing for FakeHearing {
    fn append(&mut self, pcm: &[u8]) -> Result<(), String> {
        self.bytes += pcm.len();
        (self.heard)(Heard::Words(format!("{} bytes", self.bytes)));
        Ok(())
    }

    fn commit(&mut self) -> Result<(), String> {
        if self.bytes == 0 {
            (self.heard)(Heard::Failed("The buffer is empty.".to_owned()));
        } else {
            (self.heard)(Heard::Done(format!(" {} bytes ", self.bytes)));
        }
        Ok(())
    }
}

impl Drop for FakeHearing {
    fn drop(&mut self) {
        *self.closed.lock().unwrap() += 1;
    }
}

impl FakeVoice {
    /// Sorts what's said as a request and reacts with `line`.
    fn acknowledges(&self, line: &str, delay: Duration) {
        self.replies("request", Some(line), delay);
    }

    /// Answers the acknowledgement call with this kind and line, after `delay`.
    fn replies(&self, kind: &str, line: Option<&str>, delay: Duration) {
        let reply = serde_json::json!({ "kind": kind, "line": line }).to_string();
        *self.ack.lock().unwrap() = Some((reply, delay));
    }
}

impl VoiceProvider for FakeVoice {
    fn warm(&self, key: &str) {
        self.warmed.lock().unwrap().push(key.to_owned());
    }

    fn check_key(&self, key: &str) -> Result<(), String> {
        if key == GOOD_KEY {
            Ok(())
        } else {
            Err("Incorrect API key provided.".to_owned())
        }
    }

    fn listen(
        &self,
        _key: &str,
        mut heard: Box<dyn FnMut(Heard) + Send>,
    ) -> Result<Box<dyn Hearing>, String> {
        if let Some(detail) = self.hearing_fails_at_once.lock().unwrap().clone() {
            heard(Heard::Failed(detail));
        }
        Ok(Box::new(FakeHearing {
            heard,
            bytes: 0,
            closed: Arc::clone(&self.hearings_closed),
        }))
    }

    fn respond(
        &self,
        _key: &str,
        _instructions: &str,
        input: &str,
        _schema: &serde_json::Value,
    ) -> Result<String, String> {
        self.acks_asked.lock().unwrap().push(input.to_owned());
        if let Some(error) = self.ack_error.lock().unwrap().clone() {
            return Err(error);
        }
        let (reply, delay) = self.ack.lock().unwrap().clone().unwrap_or((
            r#"{"kind":"request","line":null}"#.to_owned(),
            Duration::ZERO,
        ));
        std::thread::sleep(delay);
        Ok(reply)
    }

    fn speak(
        &self,
        _key: &str,
        _voice: &str,
        speed_percent: u8,
        text: &str,
        _cancelled: &dyn Fn() -> bool,
        audio: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), String> {
        self.speeds.lock().unwrap().push(speed_percent);
        let _listening = audio(text.as_bytes());
        Ok(())
    }
}

fn voiced() -> (Harness, Arc<FakeVoice>) {
    let mut h = harness();
    let voice = Arc::new(FakeVoice::default());
    h.core = Arc::new(
        Core::open_in_memory(CoreDeps {
            voice: Some(voice.clone()),
            ..deps(h.github.clone(), h.clock.clone(), h.worktrees.path())
        })
        .unwrap(),
    );
    (h, voice)
}

fn listen(h: &Harness, session_id: SessionId) -> (u64, Arc<Mutex<Vec<VoiceEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let token = h
        .core
        .attach_voice(
            session_id,
            Arc::new(move |event: VoiceEvent| {
                sink.lock().unwrap().push(event);
                Ok(())
            }),
        )
        .unwrap();
    (token, events)
}

/// The lines said so far, in the order their audio arrived.
fn heard(events: &[VoiceEvent]) -> Vec<String> {
    let mut lines: Vec<(u32, String)> = Vec::new();
    for event in events {
        if let VoiceEvent::Audio { seq, pcm } = event {
            let text = String::from_utf8(BASE64.decode(pcm).unwrap()).unwrap();
            match lines.last_mut() {
                Some((last, said)) if *last == *seq => said.push_str(&text),
                _ => lines.push((*seq, text)),
            }
        }
    }
    lines.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn the_key_is_checked_kept_and_never_logged() {
    let (h, _voice) = voiced();
    assert_eq!(h.core.voice_status().unwrap().key, VoiceKey::Missing);

    let refused = h
        .dispatch(Action::SetOpenAiKey {
            key: "sk-test-bad".to_owned(),
        })
        .unwrap_err()
        .to_string();
    assert_eq!(refused, "Incorrect API key provided.");
    assert_eq!(h.core.voice_status().unwrap().key, VoiceKey::Missing);

    let saved = h
        .dispatch(Action::SetOpenAiKey {
            key: format!("  {GOOD_KEY}\n"),
        })
        .unwrap();
    let ActionOutcome::VoiceKeyChanged { status } = saved else {
        panic!("expected VoiceKeyChanged, got {saved:?}");
    };
    assert_eq!(status.key, VoiceKey::Saved);
    assert_eq!(h.core.voice_status().unwrap().key, VoiceKey::Saved);

    let log = serde_json::to_string(&h.core.action_log(50).unwrap()).unwrap();
    assert!(log.contains("[redacted]"), "{log}");
    assert!(!log.contains("sk-test"), "{log}");

    let cleared = h.dispatch(Action::ClearOpenAiKey).unwrap();
    assert!(matches!(
        cleared,
        ActionOutcome::VoiceKeyChanged { status } if status.key == VoiceKey::Missing
    ));
}

#[test]
fn without_a_key_typed_chat_works_and_voice_says_why() {
    let (h, _voice) = voiced();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let missing = h
        .core
        .attach_voice(session.id, Arc::new(|_event: VoiceEvent| Ok(())))
        .unwrap_err()
        .to_string();
    assert!(missing.contains("OpenAI API key"), "{missing}");
    h.tell(session.id, "reply still here", false).unwrap();
    let detail = h.after_turns(session.id, 2);
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("still here")
    );
    let refused = h
        .core
        .listen(Arc::new(|_event: HearingEvent| Ok(())))
        .unwrap_err();
    assert!(refused.to_string().contains("OpenAI API key"), "{refused}");
}

#[test]
fn a_spoken_turn_is_acknowledged_then_said_in_order() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    voice.acknowledges("\"On it.\"", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(&h, session.id);
    let sink: mergetray_core::voice::VoiceSink = Arc::new(|_| Ok(()));
    h.core.voice_sample("ballad", &sink).unwrap();
    let mut settings = h.core.settings().unwrap();
    settings.oracle = Some(
        serde_json::from_value(serde_json::json!({
            "provider": "codex", "voice": { "voice": "nova", "speedPercent": 150 }
        }))
        .unwrap(),
    );
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    assert_eq!(h.core.voice_status().unwrap().voice, "ballad");
    h.core.voice_sample("ballad", &sink).unwrap();
    h.tell(
        session.id,
        "speak Two streams need you. | Here's the list.",
        true,
    )
    .unwrap();
    let _second = h.after_turns(session.id, 2);
    wait_until("every line to be said", || {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, VoiceEvent::LineDone { .. }))
            .count()
            == 3
    });
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(
        heard(&events.lock().unwrap()),
        ["On it.", "Two streams need you.", "Here's the list."]
    );
    assert_eq!(*voice.speeds.lock().unwrap(), [100, 150, 150, 150, 150]);
    // The acknowledgement is kept in the chat, in the turn it acknowledged.
    let detail = h.session(session.id);
    let second = detail.turns.last().unwrap().turn_id.clone();
    assert!(
        detail.items.iter().any(|record| record.turn_id == second
            && matches!(&record.item, SessionItem::Acknowledgement { text } if text == "On it.")),
        "{:?}",
        detail.items
    );
}

#[test]
fn a_failed_acknowledgement_never_stops_his_reply() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    *voice.ack_error.lock().unwrap() =
        Some("The model `gpt-4.1-nano` has been deprecated.".to_owned());
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(&h, session.id);
    h.tell(session.id, "speak Here you go. | Details.", true)
        .unwrap();
    let _second = h.after_turns(session.id, 2);
    wait_until("the reply to be said", || {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, VoiceEvent::LineDone { .. }))
            .count()
            == 2
    });
    h.core.detach_voice(session.id, token).unwrap();
    let events = events.lock().unwrap();
    // OpenAI's own message shows, as a warning: it doesn't end the conversation.
    assert!(
        events.iter().any(|event| matches!(
            event,
            VoiceEvent::Warning { detail } if detail == "The model `gpt-4.1-nano` has been deprecated."
        )),
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, VoiceEvent::Error { .. })),
        "{events:?}"
    );
    assert_eq!(heard(&events), ["Here you go.", "Details."]);
}

/// Waits until `lines` lines have been said in full.
fn wait_for_lines(events: &Mutex<Vec<VoiceEvent>>, lines: usize) {
    wait_until(&format!("{lines} lines to be said"), || {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, VoiceEvent::LineDone { .. }))
            .count()
            == lines
    });
}

fn save_key(h: &Harness) {
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
}

fn spoken_steer(
    h: &Harness,
    session_id: SessionId,
    text: &str,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::SteerSession {
        session_id,
        text: text.to_owned(),
        files: Vec::new(),
        spoken: true,
    })
}

#[test]
fn a_spoken_steer_after_his_turn_ended_starts_the_next_turn() {
    let (h, voice) = voiced();
    save_key(&h);
    voice.acknowledges("On it.", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(&h, session.id);
    // The interface last saw him working; he has finished since.
    let _sent = spoken_steer(&h, session.id, "speak Sure. | Done.").unwrap();
    let _second = h.after_turns(session.id, 2);
    wait_for_lines(&events, 3);
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(heard(&events.lock().unwrap()), ["On it.", "Sure.", "Done."]);
}

#[test]
fn a_spoken_steer_whose_turn_ends_while_he_reacts_starts_the_next_turn() {
    let (h, voice) = voiced();
    save_key(&h);
    voice.acknowledges("On it.", Duration::from_millis(1000));
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "hang", false)
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let (token, events) = listen(&h, session.id);
    let core = Arc::clone(&h.core);
    let session_id = session.id;
    let ending = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _stopped = core
            .dispatch(Actor::Human, Action::InterruptSession { session_id })
            .unwrap();
        wait_until("his turn to end", || {
            !core
                .session_detail(session_id)
                .unwrap()
                .summary
                .session
                .state
                .is_active()
        });
    });
    let _sent = spoken_steer(&h, session.id, "speak Sure. | Done.").unwrap();
    ending.join().unwrap();
    let _second = h.after_turns(session.id, 2);
    wait_for_lines(&events, 3);
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(heard(&events.lock().unwrap()), ["On it.", "Sure.", "Done."]);
}

#[test]
fn a_spoken_message_to_antigravity_goes_where_it_fits_once_he_has_reacted() {
    let (h, voice) = voiced();
    save_key(&h);
    voice.acknowledges("On it.", Duration::from_millis(1000));
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "ask", false)
        .unwrap();
    let approval = h.pending_approval(session.id);
    let (token, events) = listen(&h, session.id);
    let core = Arc::clone(&h.core);
    let session_id = session.id;
    let ending = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _approved = core
            .dispatch(
                Actor::Human,
                Action::ResolveApproval {
                    approval_id: approval.id,
                    decision: ApprovalDecision::Accept,
                },
            )
            .unwrap();
        wait_until("his turn to end", || {
            !core
                .session_detail(session_id)
                .unwrap()
                .summary
                .session
                .state
                .is_active()
        });
    });
    // The interface saw him working, so it asked for a queue. His turn ends
    // during the reaction, and where it goes is read only once the reaction
    // is back: a new turn, not the queue.
    let sent = spoken_steer(&h, session.id, "speak Sure. | Done.").unwrap();
    ending.join().unwrap();
    assert!(
        !matches!(sent, ActionOutcome::SessionMessageQueued { .. }),
        "{sent:?}"
    );
    assert!(h.session(session.id).queued_messages.is_empty());
    let _second = h.after_turns(session.id, 2);
    wait_for_lines(&events, 3);
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(heard(&events.lock().unwrap()), ["On it.", "Sure.", "Done."]);
}

#[test]
fn no_reaction_is_said_for_a_turn_that_is_refused() {
    let (h, voice) = voiced();
    save_key(&h);
    voice.acknowledges("On it.", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(&h, session.id);
    let refused = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: session.id,
            text: "Look at this".to_owned(),
            files: vec!["/no/such/file.png".to_owned()],
            model: None,
            effort: None,
            spoken: true,
        })
        .unwrap_err()
        .to_string();
    assert!(refused.contains("File is missing"), "{refused}");
    // Asked for, but never said or kept: there's no turn to react to.
    assert_eq!(voice.acks_asked.lock().unwrap().len(), 1);
    std::thread::sleep(Duration::from_millis(100));
    h.core.detach_voice(session.id, token).unwrap();
    assert!(heard(&events.lock().unwrap()).is_empty());
    assert!(
        !h.session(session.id)
            .items
            .iter()
            .any(|record| matches!(record.item, SessionItem::Acknowledgement { .. }))
    );
}

#[test]
fn a_spoken_message_while_antigravity_works_waits_and_is_answered_aloud() {
    let (h, _voice) = voiced();
    save_key(&h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "ask", false)
        .unwrap();
    let approval = h.pending_approval(session.id);
    let (token, events) = listen(&h, session.id);
    // Antigravity can't be steered: it waits for his next turn, with only the words shown.
    let queued = spoken_steer(&h, session.id, "speak Sure. | Queued.").unwrap();
    assert!(
        matches!(queued, ActionOutcome::SessionMessageQueued { .. }),
        "{queued:?}"
    );
    let waiting = h.session(session.id).queued_messages;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].text, "speak Sure. | Queued.");

    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let _pass = h.core.run_workflows();
    let detail = h.after_turns(session.id, 2);
    wait_for_lines(&events, 2);
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(heard(&events.lock().unwrap()), ["Sure.", "Queued."]);
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("Sure.\n\nQueued.")
    );
    assert!(
        user_messages(&detail)
            .iter()
            .any(|text| text == "speak Sure. | Queued."),
        "{:?}",
        user_messages(&detail)
    );
}

#[test]
fn starting_the_mic_warms_the_connection_to_openai() {
    let (h, voice) = voiced();
    // Without a key there's nothing to warm, and nothing goes wrong.
    h.core.warm_voice();
    std::thread::sleep(Duration::from_millis(50));
    assert!(voice.warmed.lock().unwrap().is_empty());

    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    h.core.warm_voice();
    wait_until("the connection to be warmed", || {
        voice.warmed.lock().unwrap().as_slice() == [GOOD_KEY]
    });
}

/// What Dingus received for a spoken turn, from Antigravity's `echo`.
fn echoed_note(h: &Harness, voice: &FakeVoice, ack: &str, delay: Duration) -> String {
    voice.acknowledges(ack, delay);
    echoed(h, "Check payments\necho", |_| {})
}

/// What Dingus received for spoken `words` (their last line `echo`), after
/// `before` runs once his session is ready.
fn echoed(h: &Harness, words: &str, before: impl FnOnce(SessionId)) -> String {
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    before(session.id);
    h.tell(session.id, words, true).unwrap();
    let detail = h.after_turns(session.id, 2);
    agent_messages(&detail).last().cloned().unwrap()
}

#[test]
fn an_acknowledgement_in_time_goes_in_the_note() {
    let (h, voice) = voiced();
    let echoed = echoed_note(&h, &voice, "On it.", Duration::ZERO);
    assert!(
        echoed.contains("already said aloud for you: \"On it.\""),
        "{echoed}"
    );
}

#[test]
fn an_acknowledgement_at_a_real_speed_is_still_said() {
    // Measured from OpenAI: about 0.7 to 1.1 s even on a warm connection.
    let (h, voice) = voiced();
    let echoed = echoed_note(&h, &voice, "On it.", Duration::from_millis(1000));
    assert!(
        echoed.contains("already said aloud for you: \"On it.\""),
        "{echoed}"
    );
}

#[test]
fn a_late_acknowledgement_is_dropped() {
    let (h, voice) = voiced();
    let echoed = echoed_note(&h, &voice, "Let me look.", Duration::from_millis(2500));
    assert!(echoed.contains("<voice-turn>"), "{echoed}");
    assert!(!echoed.contains("already said aloud"), "{echoed}");
}

#[test]
fn small_talk_gets_a_real_reply_that_dingus_carries_on_from() {
    let (h, voice) = voiced();
    voice.replies(
        "small_talk",
        Some("Hey! Not much, what's up?"),
        Duration::ZERO,
    );
    let note = echoed(&h, "Yo Dingus, what's going on my G?\necho", |_| {});
    assert!(
        note.contains("already said aloud for you: \"Hey! Not much, what's up?\""),
        "{note}"
    );
    assert!(note.contains("reply with only <spoken></spoken>"), "{note}");
}

#[test]
fn navigation_and_stop_say_nothing_first() {
    for kind in ["navigation", "stop"] {
        let (h, voice) = voiced();
        voice.replies(kind, None, Duration::ZERO);
        let note = echoed(&h, "Take me to the payments stream.\necho", |_| {});
        assert!(note.contains("<voice-turn>"), "{kind}: {note}");
        assert!(!note.contains("already said aloud"), "{kind}: {note}");
    }
}

#[test]
fn a_request_that_opens_with_a_greeting_still_goes_to_the_model() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    voice.acknowledges("Checking.", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let words = [
        "Hey, check the payments stream.",
        "Morning, what's failing on CI?",
        "Thanks, now open the PR.",
    ];
    for (turn, said) in words.iter().enumerate() {
        let _first = h.after_turns(session.id, turn + 1);
        h.tell(session.id, said, true).unwrap();
    }
    let _done = h.after_turns(session.id, words.len() + 1);
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), words.len(), "{asked:?}");
    for (input, said) in asked.iter().zip(words) {
        assert!(
            input.ends_with(&format!("Latest message:\n{said}")),
            "expected latest message {said:?} in {input:?}"
        );
    }
    // Later turns include earlier messages from the conversation.
    assert!(
        asked[1].contains("User: Hey, check the payments stream."),
        "{}",
        asked[1]
    );
    assert!(
        asked[2].contains("User: Morning, what's failing on CI?"),
        "{}",
        asked[2]
    );
}

#[test]
fn an_acknowledgement_started_on_the_live_words_is_used_when_they_match() {
    let (h, voice) = voiced();
    voice.acknowledges("Checking payments.", Duration::ZERO);
    let note = echoed(&h, "Check payments\necho", |session_id| {
        h.core.prepare_ack(session_id, "Check payments");
    });
    assert!(note.contains("\"Checking payments.\""), "{note}");
    // Asked once, on the live words, ahead of the turn, with conversation context.
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("User: reply ready"), "{}", asked[0]);
    assert!(asked[0].contains("Dingus: ready"), "{}", asked[0]);
    assert!(
        asked[0].ends_with("Latest message:\nCheck payments"),
        "{}",
        asked[0]
    );
}

#[test]
fn an_acknowledgement_for_other_words_is_asked_again() {
    let (h, voice) = voiced();
    voice.acknowledges("Checking payments.", Duration::ZERO);
    let _note = echoed(&h, "Check payments\necho", |session_id| {
        h.core.prepare_ack(session_id, "Take me to the settings");
        wait_until("the early reaction to be asked for", || {
            !voice.acks_asked.lock().unwrap().is_empty()
        });
    });
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[0].ends_with("Latest message:\nTake me to the settings"),
        "{}",
        asked[0]
    );
    assert!(
        asked[1].ends_with("Latest message:\nCheck payments\necho"),
        "{}",
        asked[1]
    );
}

#[test]
fn talking_again_cancels_the_early_acknowledgement() {
    let (h, voice) = voiced();
    voice.acknowledges("Checking payments.", Duration::ZERO);
    let _note = echoed(&h, "Check payments\necho", |session_id| {
        h.core.prepare_ack(session_id, "Check payments");
        wait_until("the early reaction to be asked for", || {
            !voice.acks_asked.lock().unwrap().is_empty()
        });
        h.core.cancel_ack();
    });
    // The cancelled answer isn't used; the turn asks for its own.
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[0].ends_with("Latest message:\nCheck payments"),
        "{}",
        asked[0]
    );
    assert!(
        asked[1].ends_with("Latest message:\nCheck payments\necho"),
        "{}",
        asked[1]
    );
}

#[test]
fn an_early_small_talk_reply_is_not_used_for_words_that_went_on() {
    // "Thanks" is small talk, but one more word can make it a request, and small talk
    // keeps Dingus quiet: only a reply to exactly those words will do.
    let (h, voice) = voiced();
    voice.replies("small_talk", Some("Anytime!"), Duration::ZERO);
    let _note = echoed(&h, "Thanks\necho", |session_id| {
        h.core.prepare_ack(session_id, "Thanks");
        wait_until("the early reaction to be asked for", || {
            !voice.acks_asked.lock().unwrap().is_empty()
        });
        voice.acknowledges("Hmm, okay.", Duration::ZERO);
    });
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[0].ends_with("Latest message:\nThanks"),
        "{}",
        asked[0]
    );
    assert!(
        asked[1].ends_with("Latest message:\nThanks\necho"),
        "{}",
        asked[1]
    );
}

#[test]
fn quick_reactions_include_recent_conversation_and_small_talk_replies_without_filler() {
    let (h, voice) = voiced();
    save_key(&h);
    let oracle = h.oracle();
    let session = h
        .start_with(
            oracle,
            SessionProvider::Codex,
            "reply Want me to check Payments CI?",
            false,
        )
        .unwrap();
    let _first = h.after_turns(session.id, 1);

    // Turn 2: normal request whose acknowledgement is followed by Dingus's real reply.
    voice.acknowledges("Checking Payments CI.", Duration::ZERO);
    h.tell(
        session.id,
        "speak CI is green. | CI is green. Anything else?",
        true,
    )
    .unwrap();
    let _second = h.after_turns(session.id, 2);

    // Turn 3: small talk answered solely by the quick reaction (empty agent reply).
    voice.replies("small_talk", Some("Anytime! What next?"), Duration::ZERO);
    h.tell(session.id, "speak  | ", true).unwrap();
    let _third = h.after_turns(session.id, 3);

    // Turn 4: follow-up sees Dingus's real reply from turn 2 (not its filler ack) and
    // Dingus's small-talk reply from turn 3.
    voice.acknowledges("Checking Auth.", Duration::ZERO);
    h.tell(session.id, "reply Checking Auth.", true).unwrap();
    let _fourth = h.after_turns(session.id, 4);

    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(
        asked[0].contains("Dingus: Want me to check Payments CI?"),
        "{}",
        asked[0]
    );
    assert!(asked[2].contains("Dingus: CI is green."), "{}", asked[2]);
    assert!(
        !asked[2].contains("Checking Payments CI."),
        "filler ack should be omitted once Dingus replied: {}",
        asked[2]
    );
    assert!(
        asked[2].contains("Dingus: Anytime! What next?"),
        "small-talk reply should remain in context: {}",
        asked[2]
    );
}

#[test]
fn quick_reaction_while_steering_includes_live_streaming_text() {
    let (h, voice) = voiced();
    save_key(&h);
    voice.acknowledges("Focusing on Auth.", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(
            oracle,
            SessionProvider::Codex,
            "speak_hang Looking at Payments. | Checking Auth next",
            true,
        )
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    wait_until("streaming text to arrive", || {
        let (token, events) = h.watch(session.id);
        h.core.detach_session(session.id, token).unwrap();
        events.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                SessionEvent::Snapshot { streaming }
                    if streaming
                        .iter()
                        .any(|entry| entry.text.contains("Checking Auth next"))
            )
        })
    });

    let _steered = spoken_steer(&h, session.id, "Just check Auth.").unwrap();
    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });

    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("Dingus: Looking at Payments. Checking Auth next"),
        "{}",
        asked[0]
    );
    assert!(
        asked[0].ends_with("Latest message:\nJust check Auth."),
        "{}",
        asked[0]
    );
}

#[test]
fn an_early_acknowledgement_for_another_session_is_not_reused() {
    let (h, voice) = voiced();
    save_key(&h);
    let oracle = h.oracle();
    let first = h
        .start_with(
            oracle,
            SessionProvider::Antigravity,
            "reply Payments",
            false,
        )
        .unwrap();
    let _done = h.after_turns(first.id, 1);
    let second = h
        .start_with(oracle, SessionProvider::Antigravity, "reply Auth", false)
        .unwrap();
    let _done = h.after_turns(second.id, 1);

    voice.acknowledges("Checking Payments.", Duration::ZERO);
    h.core.prepare_ack(first.id, "Yeah, go ahead");
    wait_until("the early reaction for first session", || {
        !voice.acks_asked.lock().unwrap().is_empty()
    });
    voice.acknowledges("Checking Auth.", Duration::ZERO);
    h.tell(second.id, "Yeah, go ahead\necho", true).unwrap();
    let detail = h.after_turns(second.id, 2);
    let note = agent_messages(&detail).last().cloned().unwrap();
    assert!(note.contains("\"Checking Auth.\""), "{note}");
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].contains("Dingus: Payments"), "{}", asked[0]);
    assert!(asked[1].contains("Dingus: Auth"), "{}", asked[1]);
}

#[test]
fn prepare_ack_never_includes_context_from_non_dingus_sessions() {
    let (h, voice) = voiced();
    save_key(&h);
    let fixture = h.register_clone("voice-non-dingus-ack");
    let stream = h.create("Regular", Some(fixture.repository), None);
    let (regular, _) = h
        .start_session(stream, "reply secret regular session text")
        .unwrap();
    let _done = h.after_turns(regular.id, 1);

    h.core.prepare_ack(regular.id, "Check payments");
    wait_until("the reaction to be asked", || {
        !voice.acks_asked.lock().unwrap().is_empty()
    });
    let asked = voice.acks_asked.lock().unwrap();
    assert_eq!(asked.as_slice(), ["Check payments"]);
}

/// The quick reactions kept in the chat after `words` are said to him.
fn reactions(h: &Harness, words: &str) -> Vec<String> {
    save_key(h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    h.tell(session.id, words, true).unwrap();
    h.after_turns(session.id, 2)
        .items
        .iter()
        .filter_map(|record| match &record.item {
            SessionItem::Acknowledgement { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_reaction_is_kept_even_when_the_turn_ends_at_once() {
    let (h, voice) = voiced();
    voice.acknowledges("Checking payments.", Duration::ZERO);
    // His turn is over before the core gets to keep the reaction.
    assert_eq!(
        reactions(&h, "answer_late with payments"),
        ["Checking payments."]
    );
}

#[test]
fn when_the_model_is_late_a_greeting_still_gets_a_hello() {
    let (h, voice) = voiced();
    voice.replies(
        "small_talk",
        Some("Hey there!"),
        Duration::from_millis(2500),
    );
    assert_eq!(reactions(&h, "Hey there."), ["Hey!"]);
}

#[test]
fn when_the_model_fails_a_mic_check_still_gets_an_answer() {
    let (h, voice) = voiced();
    *voice.ack_error.lock().unwrap() = Some("Rate limit reached.".to_owned());
    assert_eq!(reactions(&h, "Can you hear me?"), ["Loud and clear."]);
}

#[test]
fn when_the_model_fails_a_request_still_reaches_dingus() {
    let (h, voice) = voiced();
    *voice.ack_error.lock().unwrap() = Some("Rate limit reached.".to_owned());
    let note = echoed(&h, "Thanks, run the testing workflow.\necho", |_| {});
    assert!(note.contains("<voice-turn>"), "{note}");
    assert!(!note.contains("already said aloud"), "{note}");
}

#[test]
fn stop_wait_and_no_are_not_acknowledged() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    voice.acknowledges("On it.", Duration::ZERO);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    for words in ["Stop.", "wait", "No"] {
        // The fake agent doesn't know these; only the acknowledgement matters.
        let _sent = h.tell(session.id, words, true);
        wait_until("the turn to settle", || {
            !h.core
                .session_detail(session.id)
                .unwrap()
                .summary
                .session
                .state
                .is_active()
        });
    }
    assert!(voice.acks_asked.lock().unwrap().is_empty());
}

fn hear(h: &Harness) -> (u64, Arc<Mutex<Vec<HearingEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let token = h
        .core
        .listen(Arc::new(move |event: HearingEvent| {
            sink.lock().unwrap().push(event);
            Ok(())
        }))
        .unwrap();
    (token, events)
}

#[test]
fn listening_streams_audio_and_hears_the_words_once_committed() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    let (token, events) = hear(&h);
    h.core
        .hear_audio(token, &BASE64.encode([0_u8; 10]))
        .unwrap();
    h.core.hear_audio(token, &BASE64.encode([0_u8; 6])).unwrap();
    assert!(h.core.hear_audio(token, "not base64!").is_err());
    h.core.end_listening(token, true).unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        [
            HearingEvent::Words {
                text: "10 bytes".to_owned()
            },
            HearingEvent::Words {
                text: "16 bytes".to_owned()
            },
            HearingEvent::Heard {
                text: "16 bytes".to_owned()
            },
        ]
    );
    // Heard, so the stream is closed; late audio goes nowhere.
    assert_eq!(*voice.hearings_closed.lock().unwrap(), 1);
    h.core.hear_audio(token, &BASE64.encode([0_u8; 2])).unwrap();
    assert_eq!(events.lock().unwrap().len(), 3);
}

#[test]
fn ending_without_committing_closes_the_stream_and_hears_nothing() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    let (token, events) = hear(&h);
    h.core.hear_audio(token, &BASE64.encode([0_u8; 4])).unwrap();
    h.core.end_listening(token, false).unwrap();
    assert_eq!(*voice.hearings_closed.lock().unwrap(), 1);
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, HearingEvent::Heard { .. }))
    );
}

#[test]
fn a_failed_hearing_says_why_and_closes() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    let (token, events) = hear(&h);
    h.core.end_listening(token, true).unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        [HearingEvent::Error {
            detail: "The buffer is empty.".to_owned()
        }]
    );
    assert_eq!(*voice.hearings_closed.lock().unwrap(), 1);
}

#[test]
fn a_hearing_that_fails_before_it_opens_is_closed_too() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
    *voice.hearing_fails_at_once.lock().unwrap() = Some("Couldn't reach OpenAI.".to_owned());
    let (token, events) = hear(&h);
    assert_eq!(
        *events.lock().unwrap(),
        [HearingEvent::Error {
            detail: "Couldn't reach OpenAI.".to_owned()
        }]
    );
    // Not left open until the app quits: closed as soon as it's handed over.
    assert_eq!(*voice.hearings_closed.lock().unwrap(), 1);
    h.core.hear_audio(token, &BASE64.encode([0_u8; 2])).unwrap();
    h.core.end_listening(token, true).unwrap();
    assert_eq!(events.lock().unwrap().len(), 1);
}
