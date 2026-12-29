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

pub mod ack;
mod hearing;
pub mod key;
pub mod note;
pub mod provider;
mod queue;
pub mod spoken;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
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
    /// The speech service's own message about something optional (the quick
    /// acknowledgement). Shown, but the conversation goes on.
    Warning { detail: String },
}

/// Receives voice events for one listener. Must not block.
pub type VoiceSink = Arc<dyn Fn(VoiceEvent) -> Result<(), ViewerGone> + Send + Sync>;

struct Listener {
    token: u64,
    queue: Arc<SpeechQueue>,
    sink: VoiceSink,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Listener")
            .field("token", &self.token)
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}

/// Who is listening to each Dingus session.
#[derive(Debug, Default)]
pub(crate) struct Voices {
    listeners: Mutex<HashMap<SessionId, Vec<Listener>>>,
    hearings: hearing::Hearings,
    /// The last few quick reactions, so the next starts differently.
    acks: Mutex<Vec<String>>,
    /// A quick reaction started early, on the live words, while the person
    /// paused at the end of their turn. The turn uses it if its words match.
    early: Mutex<Option<ack::Asking>>,
    /// Spoken turns being sent, by action, with the quick reaction to say
    /// once the session takes the turn. A refused turn says nothing.
    reacting: Mutex<HashMap<ActionId, Option<String>>>,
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

    /// Says `text` to everyone listening to `session_id`.
    pub(crate) fn say(&self, session_id: SessionId, text: &str) {
        self.each(session_id, |listener| listener.queue.say(text));
    }

    /// The last few acknowledgements said in `session_id`, oldest first.
    fn recent_acks(&self) -> Vec<String> {
        self.acks.lock().map_or_default(|acks| acks.clone())
    }

    fn remember_ack(&self, line: &str) {
        const KEPT: usize = 3;
        if let Ok(mut recent) = self.acks.lock() {
            recent.push(line.to_owned());
            if recent.len() > KEPT {
                let _oldest = recent.remove(0);
            }
        }
    }

    /// The quick reaction started early, if any, taking it out.
    fn take_early(&self) -> Option<ack::Asking> {
        self.early.lock().ok().and_then(|mut early| early.take())
    }

    /// Tells everyone listening to `session_id` about something optional that failed.
    fn warn(&self, session_id: SessionId, detail: &str) {
        self.each(session_id, |listener| {
            let _gone = (listener.sink)(VoiceEvent::Warning {
                detail: detail.to_owned(),
            });
        });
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

    /// Holds `line`, the quick reaction to the spoken turn `id` is sending,
    /// until the session takes that turn ([`Voices::admitted`]).
    fn react_when_admitted(&self, id: ActionId, line: Option<String>) {
        if let Ok(mut reacting) = self.reacting.lock() {
            let _previous = reacting.insert(id, line);
        }
    }

    /// The session took the spoken turn `id`: what he was saying stops, and
    /// his quick reaction to it is said. Nothing for any other turn.
    pub(crate) fn admitted(&self, id: ActionId, session_id: SessionId) {
        let Some(line) = self
            .reacting
            .lock()
            .ok()
            .and_then(|mut reacting| reacting.remove(&id))
        else {
            return;
        };
        self.cancel(session_id);
        if let Some(line) = line {
            self.remember_ack(&line);
            self.say(session_id, &line);
        }
    }

    /// The spoken turn `id` is done being sent. Returns whether the session
    /// took it (so its reaction was said).
    fn settle_reaction(&self, id: ActionId) -> bool {
        self.reacting
            .lock()
            .is_ok_and(|mut reacting| reacting.remove(&id).is_none())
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
            Arc::clone(&sink),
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
        self.voices
            .add(session_id, Listener { token, queue, sink })?;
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

    /// Keeps an acknowledgement in the chat, in the turn it acknowledged (the
    /// one `id` just started or steered). The chat shows it after the person's
    /// words. Failing to keep it doesn't fail the turn, which already started.
    pub(crate) fn keep_acknowledgement(
        &self,
        id: ActionId,
        session_id: SessionId,
        ack: Option<String>,
    ) {
        let Some(text) = ack else {
            return;
        };
        let kept = (|| -> Result<(), CoreError> {
            let conn = self.lock()?;
            let session = store::require_session(&conn, session_id)?;
            // A quick turn can be over already: then it's the latest one.
            let turn_id = match session.current_turn_id {
                Some(turn_id) => Some(turn_id),
                None => store::latest_turn(&conn, session_id)?,
            };
            let Some(turn_id) = turn_id else {
                return Ok(());
            };
            let record = crate::sessions::SessionItemRecord {
                item_id: format!("ack-{id}"),
                turn_id,
                item: crate::sessions::SessionItem::Acknowledgement { text },
                completed_at: self.now(),
            };
            store::upsert_item(&conn, session_id, &record)?;
            drop(conn);
            self.sessions.item_done(session_id, record);
            Ok(())
        })();
        if let Err(error) = kept {
            tracing::warn!(%error, %session_id, "couldn't keep Dingus's acknowledgement");
        }
    }

    /// The mic just came on: open the connection to the speech service in the
    /// background, so the first acknowledgement isn't spent connecting. Does
    /// nothing without a key or a speech service.
    pub fn warm_voice(&self) {
        let Some(provider) = self.deps.voice.clone() else {
            return;
        };
        let Some(key) = self.deps.secrets.read().ok().flatten() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("dingus-voice-warm".to_owned())
            .spawn(move || provider.warm(&key));
        if let Err(error) = spawned {
            tracing::debug!(%error, "couldn't warm Dingus's voice");
        }
    }

    /// Recent messages from Dingus's conversation in `session_id`, oldest first,
    /// including any reply currently streaming. Empty for non-Dingus sessions.
    fn recent_conversation(&self, session_id: SessionId) -> Vec<ack::ContextTurn> {
        const STORED_LIMIT: usize = 24;
        let Ok(conn) = self.lock() else {
            return Vec::new();
        };
        let Ok(Some(session)) = store::load_session(&conn, session_id) else {
            return Vec::new();
        };
        if !crate::db::is_oracle_stream(&conn, session.stream_id).unwrap_or(false) {
            return Vec::new();
        }
        let stored =
            store::recent_conversation_items(&conn, session_id, STORED_LIMIT).unwrap_or_default();
        drop(conn);

        let streaming = self.sessions.streaming_items(session_id);
        let stored_ids: HashSet<&str> = stored.iter().map(|item| item.item_id.as_str()).collect();
        let live: Vec<&str> = streaming
            .iter()
            .filter(|entry| !stored_ids.contains(entry.item_id.as_str()))
            .map(|entry| entry.text.trim())
            .filter(|text| !text.is_empty())
            .collect();

        // Keep an acknowledgement only when Dingus hasn't given a real reply for
        // that turn (such as a small-talk turn, or before he starts answering).
        let mut turns_with_reply: HashSet<&str> = stored
            .iter()
            .filter(|item| {
                item.kind == store::ConversationItemKind::Agent && !item.text.trim().is_empty()
            })
            .map(|item| item.turn_id.as_str())
            .collect();
        if !live.is_empty()
            && let Some(turn_id) = session.current_turn_id.as_deref()
        {
            let _inserted = turns_with_reply.insert(turn_id);
        }

        let mut turns = Vec::new();
        for item in &stored {
            let (speaker, text) = match item.kind {
                store::ConversationItemKind::User => (ack::Speaker::User, note::strip(&item.text)),
                store::ConversationItemKind::Agent => {
                    (ack::Speaker::Dingus, Cow::Borrowed(item.text.as_str()))
                }
                store::ConversationItemKind::Acknowledgement => {
                    if turns_with_reply.contains(item.turn_id.as_str()) {
                        continue;
                    }
                    (ack::Speaker::Dingus, Cow::Borrowed(item.text.as_str()))
                }
            };
            let text = text.trim();
            if !text.is_empty() {
                turns.push(ack::ContextTurn {
                    speaker,
                    text: text.to_owned(),
                });
            }
        }
        for text in live {
            turns.push(ack::ContextTurn {
                speaker: ack::Speaker::Dingus,
                text: text.to_owned(),
            });
        }
        if let Some(start) = turns.len().checked_sub(ack::MAX_CONTEXT_TURNS)
            && start > 0
        {
            turns = turns.split_off(start);
        }
        turns
    }

    /// The person paused at the end of a turn: start the quick reaction on
    /// their live words now, so its latency overlaps the pause. The turn uses
    /// it if its final words match. Nothing for a bare stop, wait, or no.
    pub fn prepare_ack(&self, session_id: SessionId, words: &str) {
        let replaced = self.voices.take_early();
        drop(replaced);
        if ack::holds(words) {
            return;
        }
        let Some(provider) = self.deps.voice.as_ref() else {
            return;
        };
        let Some(key) = self.deps.secrets.read().ok().flatten() else {
            return;
        };
        let context = self.recent_conversation(session_id);
        let asking = ack::ask(
            provider,
            &key,
            session_id,
            words,
            &context,
            &self.voices.recent_acks(),
        );
        if let Ok(mut early) = self.voices.early.lock() {
            *early = asking;
        }
    }

    /// The person went on talking: the early reaction no longer fits.
    pub fn cancel_ack(&self) {
        if let Some(early) = self.voices.take_early() {
            tracing::debug!(
                after_ms = ack::millis(early.started.elapsed()),
                "quick reaction cancelled: they went on talking"
            );
        }
    }

    /// A spoken turn arrived in `session_id`: his quick reaction to it, if one
    /// comes in time, using the one started on the live words when they
    /// match. Late or failed, a greeting or mic check still gets a canned
    /// line. Nothing is said yet: only once the session takes the turn
    /// ([`Core::send_spoken`]).
    fn react(&self, session_id: SessionId, words: &str) -> Option<(String, ack::Kind)> {
        let early = self.voices.take_early();
        if ack::holds(words) {
            return None;
        }
        let provider = self.deps.voice.as_ref()?;
        let key = self.deps.secrets.read().ok().flatten()?;
        let arrived = std::time::Instant::now();
        let later = |budget| arrived.checked_add(budget).unwrap_or(arrived);
        // Small talk keeps Dingus quiet, so a small-talk reply to words that
        // aren't exactly these can't stand in for his answer.
        let other_words = early
            .as_ref()
            .is_some_and(|early| !ack::same_words(&early.words, words));
        let (asking, until, head_start) = match early {
            Some(early)
                if early.session_id == session_id && ack::close_enough(&early.words, words) =>
            {
                let head_start = arrived.saturating_duration_since(early.started);
                let until = early
                    .started
                    .checked_add(ack::EARLY_BUDGET)
                    .unwrap_or(arrived)
                    .min(later(ack::ACK_TIMEOUT));
                (early, until, Some(head_start))
            }
            stale => {
                if stale.is_some() {
                    tracing::debug!("quick reaction was for other words or session; asking again");
                }
                let context = self.recent_conversation(session_id);
                (
                    ack::ask(
                        provider,
                        &key,
                        session_id,
                        words,
                        &context,
                        &self.voices.recent_acks(),
                    )?,
                    later(ack::ACK_TIMEOUT),
                    None,
                )
            }
        };
        let mut outcome = asking.wait(until);
        if head_start.is_some()
            && other_words
            && matches!(&outcome, ack::Ack::Replied(reply) if reply.kind == ack::Kind::SmallTalk)
        {
            tracing::debug!("early small talk was for other words; asking again");
            let context = self.recent_conversation(session_id);
            outcome = ack::ask(
                provider,
                &key,
                session_id,
                words,
                &context,
                &self.voices.recent_acks(),
            )?
            .wait(later(ack::ACK_TIMEOUT));
        }
        tracing::debug!(
            early = head_start.is_some(),
            head_start_ms = head_start.map(ack::millis),
            waited_ms = ack::millis(arrived.elapsed()),
            outcome = match &outcome {
                ack::Ack::Replied(_) => "replied",
                ack::Ack::Late => "late",
                ack::Ack::Failed(_) => "failed",
            },
            "quick reaction"
        );
        let reply = match outcome {
            ack::Ack::Replied(reply) => Some(reply),
            ack::Ack::Late => ack::fallback(words),
            // Only a nicety: his reply still comes and is still said, so a failed
            // reaction mustn't end the conversation the way a failed line does.
            ack::Ack::Failed(detail) => {
                tracing::warn!(%session_id, %detail, "Dingus couldn't react to a spoken turn");
                self.voices.warn(session_id, &detail);
                ack::fallback(words)
            }
        }?;
        let line = reply.line?;
        Some((line, reply.kind))
    }

    /// Sends what the person said aloud to Dingus's session `session_id`,
    /// with the voice note. It goes where the session can take it once his
    /// quick reaction is back, which can be a second or two after the
    /// interface chose: into his turn if he's still working, as the next turn
    /// if he has finished, or queued for his next turn if he can't be steered.
    /// The reaction is said, and kept in the chat, only once a turn takes it.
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
        let reaction = self.react(session_id, words);
        let said = reaction.as_ref().map(|(line, kind)| match kind {
            ack::Kind::SmallTalk => note::Said::SmallTalk(line),
            ack::Kind::Request | ack::Kind::Navigation | ack::Kind::Stop => {
                note::Said::Reaction(line)
            }
        });
        let text = note::wrap(words, said);
        let (line, _kind) = reaction.unzip();
        self.voices.react_when_admitted(id, line.clone());
        let sent = self.send_spoken_where_it_fits(id, session_id, words, &text, files, options);
        let taken = self.voices.settle_reaction(id);
        let outcome = sent?;
        if taken {
            self.keep_acknowledgement(id, session_id, line);
        }
        Ok(outcome)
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
