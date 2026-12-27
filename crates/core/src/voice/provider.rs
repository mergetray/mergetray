//! What Dingus's voice needs from a speech service. The desktop app provides
//! OpenAI; tests provide a fake. Errors are the service's own message, shown
//! to the person as is.

use std::fmt::Debug;

/// Sample rate of the audio [`VoiceProvider::speak`] produces.
pub const SPEECH_SAMPLE_RATE: u32 = 24_000;
/// Sample rate of the audio a [`Hearing`] takes.
pub const LISTEN_SAMPLE_RATE: u32 = 24_000;

/// What a [`Hearing`] reports, from the service's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// The turn's words so far, while the person talks.
    Words(String),
    /// The turn's words once it's committed. The hearing is over.
    Done(String),
    /// The service's own message. The hearing is over.
    Failed(String),
}

/// One turn being transcribed live, audio in as the person talks. Dropping it
/// closes the connection; nothing more is heard.
pub trait Hearing: Send {
    /// Mono 16-bit little-endian PCM at [`LISTEN_SAMPLE_RATE`].
    fn append(&mut self, pcm: &[u8]) -> Result<(), String>;
    /// The person finished: transcribe what was appended, then report
    /// [`Heard::Done`].
    fn commit(&mut self) -> Result<(), String>;
}

pub trait VoiceProvider: Debug + Send + Sync {
    /// Opens the connection ahead of the first request (the mic just came
    /// on), so a quick reply isn't spent on connecting. Best effort.
    fn warm(&self, _key: &str) {}

    /// Checks `key` with one free request.
    fn check_key(&self, key: &str) -> Result<(), String>;

    /// Starts hearing one turn. `heard` gets its words as they come, then
    /// [`Heard::Done`] or [`Heard::Failed`]. Returns at once: audio appended
    /// before the connection is ready waits for it.
    fn listen(
        &self,
        key: &str,
        heard: Box<dyn FnMut(Heard) + Send>,
    ) -> Result<Box<dyn Hearing>, String>;

    /// A small text model's reply to `input`, following `instructions`, as
    /// JSON matching `schema` (structured output).
    fn respond(
        &self,
        key: &str,
        instructions: &str,
        input: &str,
        schema: &serde_json::Value,
    ) -> Result<String, String>;

    /// Says `text` in `voice`, handing mono 16-bit little-endian PCM at
    /// [`SPEECH_SAMPLE_RATE`] to `audio` as it arrives. Stops early, without
    /// an error, when cancelled or `audio` returns false.
    fn speak(
        &self,
        key: &str,
        voice: &str,
        speed_percent: u8,
        text: &str,
        cancelled: &dyn Fn() -> bool,
        audio: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), String>;
}
