//! Says Dingus's lines in order. Every line starts being spoken as soon as it
//! arrives, so the next one is ready when the last ends; the audio still goes
//! out strictly in order. Cancelling drops everything at once.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use super::provider::VoiceProvider;
use super::{VoiceEvent, VoiceSink};

type SpeechSettings = Box<dyn Fn() -> Result<(String, u8), crate::error::CoreError> + Send + Sync>;

/// How often a line whose audio is slow to come checks whether it was cancelled.
const RECHECK: Duration = Duration::from_millis(50);

enum Piece {
    Audio(Vec<u8>),
    Failed(String),
}

struct Line {
    seq: u32,
    generation: u64,
    audio: Receiver<Piece>,
}

struct Shared {
    provider: Arc<dyn VoiceProvider>,
    key: String,
    settings: SpeechSettings,
    generation: AtomicU64,
    next_seq: AtomicU32,
}

// By hand, so the key never reaches a log.
impl std::fmt::Debug for Shared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Shared")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// One person listening to one Dingus session.
#[derive(Debug)]
pub(crate) struct SpeechQueue {
    shared: Arc<Shared>,
    lines: Mutex<Option<Sender<Line>>>,
}

impl SpeechQueue {
    pub(crate) fn start(
        provider: Arc<dyn VoiceProvider>,
        key: String,
        settings: SpeechSettings,
        sink: VoiceSink,
    ) -> Self {
        let shared = Arc::new(Shared {
            provider,
            key,
            settings,
            generation: AtomicU64::new(0),
            next_seq: AtomicU32::new(0),
        });
        let (sender, receiver) = mpsc::channel::<Line>();
        let player = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("dingus-voice".to_owned())
            .spawn(move || play(&player, &receiver, &sink));
        let lines = match spawned {
            Ok(_player) => Some(sender),
            Err(error) => {
                tracing::warn!(%error, "could not start Dingus's voice");
                None
            }
        };
        Self {
            shared,
            lines: Mutex::new(lines),
        }
    }

    /// Starts saying `text` after everything already queued.
    pub(crate) fn say(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let Ok(lines) = self.lines.lock() else {
            return;
        };
        let Some(lines) = lines.as_ref() else {
            return;
        };
        let seq = self.shared.next_seq.fetch_add(1, Ordering::SeqCst);
        let generation = self.shared.generation.load(Ordering::SeqCst);
        tracing::info!(seq, chars = text.chars().count(), "Dingus says a line");
        let (audio, received) = mpsc::channel();
        let shared = Arc::clone(&self.shared);
        let text = text.to_owned();
        let spawned = thread::Builder::new()
            .name("dingus-voice-line".to_owned())
            .spawn(move || {
                let cancelled = || shared.generation.load(Ordering::SeqCst) != generation;
                let spoken = (shared.settings)()
                    .map_err(|error| error.to_string())
                    .and_then(|(voice, speed)| {
                        shared.provider.speak(
                            &shared.key,
                            &voice,
                            speed,
                            &text,
                            &cancelled,
                            &mut |pcm| {
                                !cancelled() && audio.send(Piece::Audio(pcm.to_vec())).is_ok()
                            },
                        )
                    });
                if let Err(detail) = spoken {
                    tracing::warn!(seq, "Dingus couldn't say a line");
                    let _gone = audio.send(Piece::Failed(detail));
                }
            });
        if spawned.is_ok() {
            let _gone = lines.send(Line {
                seq,
                generation,
                audio: received,
            });
        }
    }

    /// Drops every line, spoken or waiting. Later lines play as usual.
    pub(crate) fn cancel(&self) {
        tracing::info!("Dingus stops talking");
        let _previous = self.shared.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Stops for good: nothing more is said.
    pub(crate) fn stop(&self) {
        self.cancel();
        if let Ok(mut lines) = self.lines.lock() {
            *lines = None;
        }
    }
}

impl Drop for SpeechQueue {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Sends each line's audio in order until the queue stops or nobody listens.
fn play(shared: &Shared, lines: &Receiver<Line>, sink: &VoiceSink) {
    for line in lines {
        let current = || shared.generation.load(Ordering::SeqCst) == line.generation;
        if !current() {
            continue;
        }
        let mut failed = false;
        let mut chunks = 0_u32;
        while current() {
            let piece = match line.audio.recv_timeout(RECHECK) {
                Ok(piece) => piece,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            if !current() {
                break;
            }
            let event = match piece {
                Piece::Audio(pcm) => {
                    chunks = chunks.saturating_add(1);
                    VoiceEvent::Audio {
                        seq: line.seq,
                        pcm: BASE64.encode(pcm),
                    }
                }
                Piece::Failed(detail) => {
                    failed = true;
                    VoiceEvent::Error { detail }
                }
            };
            if sink(event).is_err() {
                tracing::info!(seq = line.seq, "nobody is listening to Dingus");
                return;
            }
        }
        tracing::info!(
            seq = line.seq,
            chunks,
            cancelled = !current(),
            "Dingus's line sent"
        );
        if current() && !failed && sink(VoiceEvent::LineDone { seq: line.seq }).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::voice::provider::{Heard, Hearing};

    /// Never answers for "stuck" until it's let go; says any other line at once.
    #[derive(Debug)]
    struct Stalling(Mutex<Receiver<()>>);

    impl VoiceProvider for Stalling {
        fn check_key(&self, _key: &str) -> Result<(), String> {
            Ok(())
        }

        fn listen(
            &self,
            _key: &str,
            _heard: Box<dyn FnMut(Heard) + Send>,
        ) -> Result<Box<dyn Hearing>, String> {
            Err("not used".to_owned())
        }

        fn respond(
            &self,
            _key: &str,
            _instructions: &str,
            _input: &str,
            _schema: &serde_json::Value,
        ) -> Result<String, String> {
            Err("not used".to_owned())
        }

        fn speak(
            &self,
            _key: &str,
            _voice: &str,
            _speed_percent: u8,
            text: &str,
            _cancelled: &dyn Fn() -> bool,
            audio: &mut dyn FnMut(&[u8]) -> bool,
        ) -> Result<(), String> {
            if text == "stuck" {
                let _let_go = self.0.lock().unwrap().recv();
            }
            let _listening = audio(text.as_bytes());
            Ok(())
        }
    }

    #[test]
    fn a_cancelled_line_that_never_answers_does_not_hold_up_the_next() {
        let (let_go, stuck) = mpsc::channel();
        let (heard, events) = mpsc::channel();
        let queue = SpeechQueue::start(
            Arc::new(Stalling(Mutex::new(stuck))),
            "key".to_owned(),
            Box::new(|| Ok(("ballad".to_owned(), 100))),
            Arc::new(move |event| {
                heard
                    .send(event)
                    .map_err(|_gone| crate::sessions::ViewerGone)
            }),
        );
        queue.say("stuck");
        // Long enough that the player is waiting on it.
        thread::sleep(Duration::from_millis(50));
        queue.cancel();
        queue.say("next");
        let asked = Instant::now();
        let event = events.recv_timeout(Duration::from_secs(2));
        let _sent = let_go.send(());
        assert_eq!(
            event,
            Ok(VoiceEvent::Audio {
                seq: 1,
                pcm: BASE64.encode("next")
            }),
            "after {:?}",
            asked.elapsed()
        );
    }
}
