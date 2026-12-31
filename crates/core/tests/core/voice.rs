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
use mergetray_core::voice::spoken::MORE_DETAIL_CUE;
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
    // Nothing to add: he replies with an empty spoken line.
    h.tell(session.id, "speak  | ", true).unwrap();
    let detail = h.after_turns(session.id, 2);
    h.core.detach_session(session.id, token).unwrap();
    assert!(speech(&events.lock().unwrap()).is_empty());
    assert_eq!(agent_messages(&detail).last().map(String::as_str), Some(""));
}

#[test]
fn a_reply_with_details_left_on_screen_ends_with_an_audible_cue() {
    let (h, _voice) = voiced();
    save_key(&h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = h.watch(session.id);
    let (voice_token, voice_events) = listen(&h, session.id);

    h.tell(
        session.id,
        "speak Two streams need you. | Ready:\n- Payments\n- Docs",
        true,
    )
    .unwrap();
    let detail = h.after_turns(session.id, 2);
    wait_for_lines(&voice_events, 2);
    assert_eq!(
        speech(&events.lock().unwrap()),
        ["Two streams need you.", MORE_DETAIL_CUE]
    );
    assert_eq!(
        heard(&voice_events.lock().unwrap()),
        ["Two streams need you.", MORE_DETAIL_CUE]
    );
    // The cue is spoken only; the chat keeps just the reply.
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some("Two streams need you.\n\nReady:\n- Payments\n- Docs")
    );

    // A long untagged reply reads its opening sentences, then cues the listener.
    let long_reply = format!(
        "Payments is ready. Docs needs review. {}",
        "More detail here. ".repeat(40).trim_end()
    );
    h.tell(session.id, &format!("reply {long_reply}"), true)
        .unwrap();
    let detail = h.after_turns(session.id, 3);
    wait_for_lines(&voice_events, 4);
    h.core.detach_voice(session.id, voice_token).unwrap();
    h.core.detach_session(session.id, token).unwrap();
    assert_eq!(
        speech(&events.lock().unwrap()),
        [
            "Two streams need you.",
            MORE_DETAIL_CUE,
            "Payments is ready. Docs needs review.",
            MORE_DETAIL_CUE,
        ]
    );
    assert_eq!(
        heard(&voice_events.lock().unwrap()),
        [
            "Two streams need you.",
            MORE_DETAIL_CUE,
            "Payments is ready. Docs needs review.",
            MORE_DETAIL_CUE,
        ]
    );
    assert_eq!(
        agent_messages(&detail).last().map(String::as_str),
        Some(long_reply.as_str())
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

// ---- the key, and audio ------------------------------------------------------

const GOOD_KEY: &str = "sk-test-good";

/// Stands in for OpenAI. Its "audio" for a line is the line's bytes.
#[derive(Debug, Default)]
struct FakeVoice {
    speeds: Mutex<Vec<u8>>,
    /// How many hearings have been closed (dropped).
    hearings_closed: Arc<Mutex<usize>>,
    /// The error a hearing reports before `listen` even returns (an instant
    /// connect failure), when set.
    hearing_fails_at_once: Mutex<Option<String>>,
    /// Lines starting "Hold" that were stopped while still being said.
    cut_off: Mutex<Vec<String>>,
}

/// How long a line starting "Hold" keeps being said unless it's stopped.
const HOLD: Duration = Duration::from_secs(5);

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

impl VoiceProvider for FakeVoice {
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

    fn speak(
        &self,
        _key: &str,
        _voice: &str,
        speed_percent: u8,
        text: &str,
        cancelled: &dyn Fn() -> bool,
        audio: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), String> {
        self.speeds.lock().unwrap().push(speed_percent);
        if text.starts_with("Hold") {
            let started = Instant::now();
            while started.elapsed() < HOLD {
                if cancelled() {
                    self.cut_off.lock().unwrap().push(text.to_owned());
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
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
fn a_spoken_turn_is_said_in_order_with_nothing_before_his_reply() {
    let (h, voice) = voiced();
    let _saved = h
        .dispatch(Action::SetOpenAiKey {
            key: GOOD_KEY.to_owned(),
        })
        .unwrap();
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
            == 2
    });
    h.core.detach_voice(session.id, token).unwrap();
    // Only his reply is said: the interface plays its own sound once it has heard them.
    assert_eq!(
        heard(&events.lock().unwrap()),
        ["Two streams need you.", "Here's the list."]
    );
    assert_eq!(*voice.speeds.lock().unwrap(), [100, 150, 150, 150]);
    // The chat holds only what was said to him and what he said back.
    let detail = h.session(session.id);
    let second = detail.turns.last().unwrap().turn_id.clone();
    let kept: Vec<&SessionItem> = detail
        .items
        .iter()
        .filter(|record| record.turn_id == second)
        .map(|record| &record.item)
        .collect();
    assert!(
        kept.iter().all(|item| matches!(
            item,
            SessionItem::UserMessage { .. } | SessionItem::AgentMessage { .. }
        )),
        "{kept:?}"
    );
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
    let (h, _voice) = voiced();
    save_key(&h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(&h, session.id);
    // The interface last saw him working; he has finished since.
    let _sent = spoken_steer(&h, session.id, "speak Sure. | Done.").unwrap();
    let _second = h.after_turns(session.id, 2);
    wait_for_lines(&events, 2);
    h.core.detach_voice(session.id, token).unwrap();
    assert_eq!(heard(&events.lock().unwrap()), ["Sure.", "Done."]);
}

/// A Dingus session someone listens to, still saying the line "Hold on."
/// from his last spoken reply.
fn still_talking(h: &Harness) -> (SessionId, u64, Arc<Mutex<Vec<VoiceEvent>>>) {
    save_key(h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Codex, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    let (token, events) = listen(h, session.id);
    h.tell(session.id, "speak Hold on. | Still here.", true)
        .unwrap();
    let _second = h.after_turns(session.id, 2);
    (session.id, token, events)
}

#[test]
fn a_taken_spoken_follow_up_stops_what_he_was_saying() {
    let (h, voice) = voiced();
    let (session_id, token, events) = still_talking(&h);
    h.tell(session_id, "speak Next. | Done.", true).unwrap();
    let _third = h.after_turns(session_id, 3);
    wait_for_lines(&events, 2);
    h.core.detach_voice(session_id, token).unwrap();
    assert_eq!(*voice.cut_off.lock().unwrap(), ["Hold on."]);
    assert_eq!(heard(&events.lock().unwrap()), ["Next.", "Done."]);
}

#[test]
fn a_taken_spoken_steer_stops_what_he_was_saying() {
    let (h, voice) = voiced();
    let (session_id, token, events) = still_talking(&h);
    // A typed turn leaves him talking.
    h.tell(session_id, "hang", false).unwrap();
    let _working = h.wait_for_state(session_id, SessionState::Working);
    assert!(voice.cut_off.lock().unwrap().is_empty());
    let _steered = spoken_steer(&h, session_id, "Focus on payments.").unwrap();
    wait_until("the steer to be echoed", || {
        user_messages(&h.session(session_id))
            .iter()
            .any(|text| text == "Focus on payments.")
    });
    // Steered into the running turn, not queued for the next.
    assert_eq!(h.session(session_id).turns.len(), 3);
    assert!(h.session(session_id).queued_messages.is_empty());
    wait_until("his line to be cut off", || {
        !voice.cut_off.lock().unwrap().is_empty()
    });
    let _stopped = h.dispatch(Action::InterruptSession { session_id });
    h.core.detach_voice(session_id, token).unwrap();
    assert_eq!(*voice.cut_off.lock().unwrap(), ["Hold on."]);
    assert!(heard(&events.lock().unwrap()).is_empty());
}

#[test]
fn nothing_is_said_for_a_spoken_turn_that_is_refused() {
    let (h, _voice) = voiced();
    save_key(&h);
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
    std::thread::sleep(Duration::from_millis(100));
    h.core.detach_voice(session.id, token).unwrap();
    assert!(heard(&events.lock().unwrap()).is_empty());
    assert_eq!(h.session(session.id).turns.len(), 1);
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

/// What Dingus received for spoken `words` (their last line `echo`).
fn echoed(h: &Harness, words: &str) -> String {
    save_key(h);
    let oracle = h.oracle();
    let session = h
        .start_with(oracle, SessionProvider::Antigravity, "reply ready", false)
        .unwrap();
    let _first = h.after_turns(session.id, 1);
    h.tell(session.id, words, true).unwrap();
    let detail = h.after_turns(session.id, 2);
    agent_messages(&detail).last().cloned().unwrap()
}

#[test]
fn a_spoken_turn_reaches_dingus_with_only_the_note_and_their_words() {
    for words in ["Check payments", "Hey there.", "Can you hear me?"] {
        let (h, _voice) = voiced();
        let note = echoed(&h, &format!("{words}\necho"));
        assert!(note.starts_with("<voice-turn>"), "{note}");
        assert!(
            note.ends_with(&format!("</voice-turn>\n{words}\necho")),
            "{note}"
        );
        // Nothing is said for him first, so there's nothing for him to carry on from.
        assert!(!note.contains("already said"), "{note}");
    }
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
