//! Talking to Dingus by voice. Spoken turns are ordinary Oracle turns: the
//! person's words carry a short note ([`note`]), and Dingus opens each message
//! with one `<spoken>…</spoken>` line that is said aloud and kept out of the
//! chat ([`spoken`]).
//!
//! Audio never touches stored state. While the person talks, the interface
//! streams their audio to a live hearing ([`Core::listen`]) and gets their
//! words back, then sends them as a spoken turn. A listener ([`Core::attach_voice`]) hears each line Dingus
//! says, as audio, in order ([`queue`]). The OpenAI key stays in the Keychain
//! ([`key`]); the speech service sits behind [`provider::VoiceProvider`].

mod hearing;
pub mod key;
pub mod note;
pub mod provider;
mod queue;
pub mod spoken;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{ActionOutcome, Actor};
use crate::error::CoreError;
use crate::ids::{ActionId, SessionId};
use crate::sessions::{
    SessionEvent, SessionProvider, SessionSink, SessionState, TurnOptions, ViewerGone, store,
};

pub use self::hearing::{HearingEvent, HearingSink};
use self::provider::VoiceProvider;
use self::queue::SpeechQueue;

/// OpenAI's voices, in the order Settings offers them.
pub const VOICES: &[&str] = &[
    "ballad", "alloy", "ash", "coral", "echo", "cedar", "marin", "sage", "shimmer", "verse",
];
/// The voice used until the person picks one.
pub const DEFAULT_VOICE: &str = "ballad";
/// What a voice sample says.
pub const SAMPLE_LINE: &str = "Hi, I'm Dingus. Ask me what needs you, and I'll tell you.";

/// Whether an OpenAI key is saved. The key itself never leaves the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VoiceKey {
    Missing,
    Saved,
}

/// What Settings and the mic button need to know about Dingus's voice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VoiceStatus {
    pub key: VoiceKey,
    /// Whether this build can speak and listen at all.
    pub available: bool,
    /// The voice he speaks in.
    pub voice: String,
    pub voices: Vec<String>,
}

/// What a voice listener receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum VoiceEvent {
    /// Mono 16-bit little-endian PCM at 24 kHz, base64, for line `seq`.
    Audio { seq: u32, pcm: String },
    /// Line `seq` has been said in full.
    LineDone { seq: u32 },
    /// The speech service's own message. Nothing more of that line is said.
    Error { detail: String },
}

/// Receives voice events for one listener. Must not block.
pub type VoiceSink = Arc<dyn Fn(VoiceEvent) -> Result<(), ViewerGone> + Send + Sync>;

#[derive(Debug)]
struct Listener {
    token: u64,
    queue: Arc<SpeechQueue>,
}

/// Who is listening to each Dingus session.
#[derive(Debug, Default)]
pub(crate) struct Voices {
    listeners: Mutex<HashMap<SessionId, Vec<Listener>>>,
    hearings: hearing::Hearings,
}

impl Voices {
    fn each(&self, session_id: SessionId, mut act: impl FnMut(&Listener)) {
        if let Ok(listeners) = self.listeners.lock()
            && let Some(listeners) = listeners.get(&session_id)
        {
            for listener in listeners {
                act(listener);
            }
        }
    }

    /// Stops what's being said to `session_id`.
    pub(crate) fn cancel(&self, session_id: SessionId) {
        self.each(session_id, |listener| listener.queue.cancel());
    }

    /// Whether anyone is listening to what Dingus says in `session_id`.
    pub(crate) fn is_listening(&self, session_id: SessionId) -> bool {
        self.listeners
            .lock()
            .is_ok_and(|listeners| listeners.contains_key(&session_id))
    }

    fn add(&self, session_id: SessionId, listener: Listener) -> Result<(), CoreError> {
        self.listeners
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .entry(session_id)
            .or_default()
            .push(listener);
        Ok(())
    }

    fn remove(&self, session_id: SessionId, token: u64) -> Option<Listener> {
        let mut listeners = self.listeners.lock().ok()?;
        let list = listeners.get_mut(&session_id)?;
        let index = list.iter().position(|listener| listener.token == token)?;
        let removed = list.remove(index);
        if list.is_empty() {
            let _empty = listeners.remove(&session_id);
        }
        Some(removed)
    }

    /// Stops everyone, when the app quits.
    pub(crate) fn stop_all(&self) {
        if let Ok(mut listeners) = self.listeners.lock() {
            for listener in listeners.values().flatten() {
                listener.queue.stop();
            }
            listeners.clear();
        }
        self.hearings.close_all();
    }
}

fn speech_settings(conn: &rusqlite::Connection) -> Result<(String, u8), CoreError> {
    let oracle: Option<crate::settings::OracleConfig> =
        conn.query_row("SELECT oracle FROM settings WHERE id = 1", [], |row| {
            crate::db::optional_json_column(row, 0)
        })?;
    let config = oracle.and_then(|oracle| oracle.voice).unwrap_or_default();
    let voice = config
        .voice
        .filter(|voice| VOICES.contains(&voice.as_str()))
        .unwrap_or_else(|| DEFAULT_VOICE.to_owned());
    Ok((voice, config.speed_percent))
}

impl Core {
    fn voice_provider(&self) -> Result<&Arc<dyn VoiceProvider>, CoreError> {
        self.deps
            .voice
            .as_ref()
            .ok_or_else(|| CoreError::invalid("Voice isn't available in this build."))
    }

    fn openai_key(&self) -> Result<String, CoreError> {
        self.deps
            .secrets
            .read()?
            .ok_or_else(|| CoreError::invalid("Add an OpenAI API key to talk to Dingus."))
    }

    pub fn voice_status(&self) -> Result<VoiceStatus, CoreError> {
        let saved = self.deps.secrets.read()?.is_some();
        Ok(VoiceStatus {
            key: if saved {
                VoiceKey::Saved
            } else {
                VoiceKey::Missing
            },
            available: self.deps.voice.is_some(),
            voice: speech_settings(&*self.lock()?)?.0,
            voices: VOICES.iter().map(|&voice| voice.to_owned()).collect(),
        })
    }

    /// Checks `key` with the speech service, then keeps it in the Keychain.
    pub(crate) fn set_openai_key(
        &self,
        id: ActionId,
        key: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(CoreError::invalid("Paste an OpenAI API key."));
        }
        self.voice_provider()?
            .check_key(key)
            .map_err(CoreError::Invalid)?;
        self.deps.secrets.write(key)?;
        let status = self.voice_status()?;
        self.commit(id, move |_tx| Ok(ActionOutcome::VoiceKeyChanged { status }))
    }

    pub(crate) fn clear_openai_key(&self, id: ActionId) -> Result<ActionOutcome, CoreError> {
        self.deps.secrets.delete()?;
        self.voices.stop_all();
        let status = self.voice_status()?;
        self.commit(id, move |_tx| Ok(ActionOutcome::VoiceKeyChanged { status }))
    }

    /// Starts saying what Dingus says in `session_id` to `sink`, until
    /// [`Core::detach_voice`]. Returns the token for detaching.
    pub fn attach_voice(&self, session_id: SessionId, sink: VoiceSink) -> Result<u64, CoreError> {
        let session = store::require_session(&*self.lock()?, session_id)?;
        if !crate::db::is_oracle_stream(&*self.lock()?, session.stream_id)? {
            return Err(CoreError::invalid("Only Dingus talks back."));
        }
        let provider = Arc::clone(self.voice_provider()?);
        let key = self.openai_key()?;
        let conn = Arc::clone(&self.sessions.conn);
        let queue = Arc::new(SpeechQueue::start(
            provider,
            key,
            Box::new(move || {
                let conn = conn.lock().map_err(|_poisoned| CoreError::LockPoisoned)?;
                speech_settings(&conn)
            }),
            sink,
        ));
        let heard = Arc::downgrade(&queue);
        let lines: SessionSink = Arc::new(move |event: SessionEvent| {
            let queue = heard.upgrade().ok_or(ViewerGone)?;
            if let SessionEvent::Speech { text, .. } = event {
                queue.say(&text);
            }
            Ok(())
        });
        let token = self.sessions.attach(session_id, lines)?;
        tracing::info!(%session_id, token, "listening to Dingus");
        self.voices.add(session_id, Listener { token, queue })?;
        Ok(token)
    }

    pub fn detach_voice(&self, session_id: SessionId, token: u64) -> Result<(), CoreError> {
        if let Some(listener) = self.voices.remove(session_id, token) {
            listener.queue.stop();
        }
        self.sessions.detach(session_id, token)
    }

    /// Stops what Dingus is saying in `session_id` (the person talked over
    /// him). Nothing stored changes.
    pub fn cancel_voice(&self, session_id: SessionId) {
        self.voices.cancel(session_id);
    }

    /// Says [`SAMPLE_LINE`] in `voice` to `sink`, then returns.
    pub fn voice_sample(&self, voice: &str, sink: &VoiceSink) -> Result<(), CoreError> {
        if !VOICES.contains(&voice) {
            return Err(CoreError::invalid(format!(
                "{voice} isn't one of the voices."
            )));
        }
        let provider = self.voice_provider()?;
        let key = self.openai_key()?;
        let (_, speed_percent) = speech_settings(&*self.lock()?)?;
        let mut listening = true;
        provider
            .speak(
                &key,
                voice,
                speed_percent,
                SAMPLE_LINE,
                &|| false,
                &mut |pcm: &[u8]| {
                    listening = sink(VoiceEvent::Audio {
                        seq: 0,
                        pcm: BASE64.encode(pcm),
                    })
                    .is_ok();
                    listening
                },
            )
            .map_err(CoreError::Invalid)?;
        if listening {
            let _gone = sink(VoiceEvent::LineDone { seq: 0 });
        }
        Ok(())
    }

    /// Sends what the person said aloud to Dingus's session `session_id`,
    /// with the voice note: into his turn if he's still working, as the next
    /// turn if he has finished, or queued for his next turn if he can't be
    /// steered.
    pub(crate) fn send_spoken(
        &self,
        id: ActionId,
        actor: Actor,
        session_id: SessionId,
        words: &str,
        files: &[String],
        options: TurnOptions<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        let stream_id = store::require_session(&*self.lock()?, session_id)?.stream_id;
        self.require_spoken_to_dingus(actor, stream_id)?;
        let text = note::wrap(words);
        self.send_spoken_where_it_fits(id, session_id, words, &text, files, options)
    }

    fn send_spoken_where_it_fits(
        &self,
        id: ActionId,
        session_id: SessionId,
        words: &str,
        text: &str,
        files: &[String],
        options: TurnOptions<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        let options = TurnOptions {
            spoken: true,
            ..options
        };
        let sent = match self.spoken_route(session_id)? {
            // Queued with only their words; the note is added when it's sent.
            SpokenRoute::Queue => self.queue_session_message(id, session_id, words, files, true),
            SpokenRoute::Steer => self.steer_session(id, session_id, text, files, true),
            SpokenRoute::FollowUp => {
                return self.send_follow_up(id, session_id, text, files, options);
            }
        };
        sent.or_else(|refused| {
            // His turn ended while the steer or queued message was on its
            // way: what they said starts the next one.
            if self.spoken_route(session_id)? == SpokenRoute::FollowUp {
                self.send_follow_up(id, session_id, text, files, options)
            } else {
                Err(refused)
            }
        })
    }

    /// Where a spoken message can go, given what the session is doing now.
    fn spoken_route(&self, session_id: SessionId) -> Result<SpokenRoute, CoreError> {
        let session = store::require_session(&*self.lock()?, session_id)?;
        let next_turn = !session.state.is_active()
            || (session.state == SessionState::WaitingForInput
                && session.current_turn_id.is_none());
        Ok(if next_turn {
            SpokenRoute::FollowUp
        } else if session.provider == SessionProvider::Antigravity
            || session.current_turn_id.is_none()
        {
            // Antigravity can't be steered, and a turn still starting has
            // nothing to steer yet: it waits for the next turn.
            SpokenRoute::Queue
        } else {
            SpokenRoute::Steer
        })
    }
}

/// Where a spoken message goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpokenRoute {
    /// A new turn: he isn't working.
    FollowUp,
    /// Into the turn he's working on.
    Steer,
    /// After the turn he's working on.
    Queue,
}
