//! Hearing the person live. The interface opens a hearing when it hears them
//! start talking, streams their audio while they talk, and ends it when they
//! finish: committed, the words come back and the hearing closes; not
//! committed (a key was pressed, or it was a cough), it just closes. Nothing
//! is kept, and audio only goes to the speech service while a hearing is open.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::provider::{Heard, Hearing};
use crate::Core;
use crate::error::CoreError;
use crate::sessions::ViewerGone;

/// What the interface hears back from a hearing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum HearingEvent {
    /// The turn's words so far, while the person talks.
    Words { text: String },
    /// What they said, once the turn ended. The hearing is closed.
    Heard { text: String },
    /// The speech service's own message. The hearing is closed.
    Error { detail: String },
}

impl From<Heard> for HearingEvent {
    fn from(heard: Heard) -> Self {
        match heard {
            Heard::Words(text) => Self::Words { text },
            Heard::Done(text) => Self::Heard {
                text: text.trim().to_owned(),
            },
            Heard::Failed(detail) => Self::Error { detail },
        }
    }
}

/// Receives one hearing's events. Must not block.
pub type HearingSink = Arc<dyn Fn(HearingEvent) -> Result<(), ViewerGone> + Send + Sync>;

type Shared = Arc<Mutex<Box<dyn Hearing>>>;

/// Each token's slot is reserved before the provider can report, and empty
/// until its hearing is handed over. A hearing that's over before then finds
/// its slot gone, and is closed rather than kept.
type Open = Mutex<HashMap<u64, Option<Shared>>>;

/// The hearings open now, by token.
#[derive(Default)]
pub(crate) struct Hearings {
    next: AtomicU64,
    /// Each behind its own lock, so a hearing can report (and close itself)
    /// while audio is being handed to it.
    open: Arc<Open>,
}

impl std::fmt::Debug for Hearings {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let open = self.open.lock().map_or(0, |open| open.len());
        formatter
            .debug_struct("Hearings")
            .field("open", &open)
            .finish_non_exhaustive()
    }
}

impl Hearings {
    fn get(&self, token: u64) -> Option<Shared> {
        self.open.lock().ok()?.get(&token)?.clone()
    }

    fn close(open: &Open, token: u64) {
        // Dropped outside the lock: closing may take a moment.
        let closed = open.lock().ok().and_then(|mut open| open.remove(&token));
        drop(closed);
    }

    /// Closes every hearing, when the app quits or the key is removed.
    pub(crate) fn close_all(&self) {
        let closed: Vec<_> = self
            .open
            .lock()
            .map_or_default(|mut open| open.drain().collect());
        drop(closed);
    }
}

fn locked(
    hearing: &Mutex<Box<dyn Hearing>>,
) -> Result<std::sync::MutexGuard<'_, Box<dyn Hearing>>, CoreError> {
    hearing.lock().map_err(|_poisoned| CoreError::LockPoisoned)
}

impl Core {
    /// Starts hearing one turn, reporting to `sink`. Returns its token.
    pub fn listen(&self, sink: HearingSink) -> Result<u64, CoreError> {
        let provider = self.voice_provider()?;
        let key = self.openai_key()?;
        let hearings = &self.voices.hearings;
        let token = hearings.next.fetch_add(1, Ordering::SeqCst);
        let open: Weak<Open> = Arc::downgrade(&hearings.open);
        let heard = Box::new(move |heard: Heard| {
            let over = matches!(heard, Heard::Done(_) | Heard::Failed(_));
            let _gone = sink(heard.into());
            if over && let Some(open) = open.upgrade() {
                Hearings::close(&open, token);
            }
        });
        let _reserved = hearings
            .open
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .insert(token, None);
        let hearing = match provider.listen(&key, heard) {
            Ok(hearing) => hearing,
            Err(detail) => {
                Hearings::close(&hearings.open, token);
                return Err(CoreError::Invalid(detail));
            }
        };
        // It may already be over (it couldn't connect): then its slot is gone,
        // and it's closed here instead of staying open.
        let over = {
            let mut open = hearings
                .open
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            if let Some(slot) = open.get_mut(&token) {
                *slot = Some(Arc::new(Mutex::new(hearing)));
                None
            } else {
                Some(hearing)
            }
        };
        drop(over);
        Ok(token)
    }

    /// Hands a hearing more of what the person is saying: mono 16-bit
    /// little-endian PCM at 24 kHz, base64. Audio for a hearing that's over
    /// (it was heard, or it failed) goes nowhere.
    pub fn hear_audio(&self, token: u64, pcm: &str) -> Result<(), CoreError> {
        let pcm = BASE64
            .decode(pcm)
            .map_err(|_unreadable| CoreError::invalid("The recording couldn't be read."))?;
        let Some(hearing) = self.voices.hearings.get(token) else {
            return Ok(());
        };
        locked(&hearing)?.append(&pcm).map_err(CoreError::Invalid)
    }

    /// The turn is over. `commit`: hear what was said, then close. Otherwise
    /// close at once and hear nothing.
    pub fn end_listening(&self, token: u64, commit: bool) -> Result<(), CoreError> {
        let hearings = &self.voices.hearings;
        if !commit {
            Hearings::close(&hearings.open, token);
            return Ok(());
        }
        let Some(hearing) = hearings.get(token) else {
            return Ok(());
        };
        let committed = locked(&hearing)?.commit();
        committed.map_err(|detail| {
            Hearings::close(&hearings.open, token);
            CoreError::Invalid(detail)
        })
    }
}
