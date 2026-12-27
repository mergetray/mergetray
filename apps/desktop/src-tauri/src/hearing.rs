//! Hearing the person live through OpenAI's Realtime transcription. Each turn
//! gets its own WebSocket, opened when the app hears them start talking and
//! closed once their words are back, so audio only goes out while they talk.
//! The app decides when the turn ends and commits it; OpenAI only transcribes.

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use mergetray_core::voice::provider::{Heard, Hearing};
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::http::header::AUTHORIZATION;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const HOST: &str = "api.openai.com";
const REALTIME: &str = "wss://api.openai.com/v1/realtime?intent=transcription";
/// Speech to text, live: words come back while the person talks.
pub(crate) const LISTEN_MODEL: &str = "gpt-live-transcribe";
/// What the talk is about, so names come out right ("Dingus", not "Dennis").
const PROMPT: &str = "Talking to Dingus, the assistant in MergeTray, about streams, \
    sub-streams, sessions, worktrees, pull requests, the context doc, workflows, approvals, \
    Claude Code, Codex, Pi, and Antigravity.";
/// Words a transcriber wouldn't guess.
const KEYWORDS: &[&str] = &[
    "Dingus",
    "MergeTray",
    "stream",
    "sub-stream",
    "worktree",
    "context doc",
    "pull request",
    "Claude Code",
    "Codex",
    "Pi",
    "Antigravity",
];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the connection checks for audio to send while waiting for OpenAI.
const POLL: Duration = Duration::from_millis(15);
/// How long to wait for the words once the turn is committed.
const WORDS_TIMEOUT: Duration = Duration::from_secs(15);

/// The first thing sent: transcribe 24 kHz audio, knowing MergeTray's words.
pub(crate) fn session_update() -> Value {
    json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": 24_000 },
                    "transcription": {
                        "model": LISTEN_MODEL,
                        "languages": ["en"],
                        "prompt": PROMPT,
                        "keywords": KEYWORDS,
                    },
                    // The app decides when a turn ends.
                    "turn_detection": null,
                    // Laptop and room mics, more often than headsets.
                    "noise_reduction": { "type": "far_field" },
                },
            },
        },
    })
}

/// What one of OpenAI's events means for the turn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Observed {
    /// Connected: configure the session.
    Created,
    /// Configured: audio can go.
    Ready,
    Heard(Heard),
    Nothing,
}

/// The words of the one turn a connection hears.
#[derive(Debug, Default)]
pub(crate) struct Turn {
    words: String,
}

impl Turn {
    pub(crate) fn observe(&mut self, event: &Value) -> Observed {
        match event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "session.created" => Observed::Created,
            "session.updated" => Observed::Ready,
            "conversation.item.input_audio_transcription.delta" => {
                match event.get("delta").and_then(Value::as_str) {
                    Some(delta) if !delta.is_empty() => {
                        self.words.push_str(delta);
                        Observed::Heard(Heard::Words(self.words.clone()))
                    }
                    _ => Observed::Nothing,
                }
            }
            "conversation.item.input_audio_transcription.completed" => {
                let transcript = event.get("transcript").and_then(Value::as_str);
                // Counts only, never the words: does the final text keep the last word?
                tracing::debug!(
                    live_words = self.words.split_whitespace().count(),
                    final_words = transcript.unwrap_or_default().split_whitespace().count(),
                    "heard a turn"
                );
                Observed::Heard(Heard::Done(transcript.unwrap_or_default().to_owned()))
            }
            "conversation.item.input_audio_transcription.failed" => {
                Observed::Heard(Heard::Failed(message(event.get("error"))))
            }
            "error" => {
                let error = event.get("error");
                // A sound too short for words was committed: nothing was said.
                if error
                    .and_then(|error| error.get("code"))
                    .and_then(Value::as_str)
                    == Some("input_audio_buffer_commit_empty")
                {
                    Observed::Heard(Heard::Done(String::new()))
                } else {
                    Observed::Heard(Heard::Failed(message(error)))
                }
            }
            _ => Observed::Nothing,
        }
    }
}

/// OpenAI's own message for an error.
fn message(error: Option<&Value>) -> String {
    error
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map_or_else(
            || "OpenAI couldn't hear that.".to_owned(),
            ToOwned::to_owned,
        )
}

enum Command {
    Audio(Vec<u8>),
    Commit,
}

/// One turn's connection. Dropping it hangs up.
struct RealtimeHearing {
    commands: Sender<Command>,
}

impl Hearing for RealtimeHearing {
    fn append(&mut self, pcm: &[u8]) -> Result<(), String> {
        self.commands
            .send(Command::Audio(pcm.to_vec()))
            .map_err(|_closed| "The connection to OpenAI closed.".to_owned())
    }

    fn commit(&mut self) -> Result<(), String> {
        self.commands
            .send(Command::Commit)
            .map_err(|_closed| "The connection to OpenAI closed.".to_owned())
    }
}

/// Starts hearing one turn on its own thread; see [`Hearing`].
pub(crate) fn listen(
    key: &str,
    mut heard: Box<dyn FnMut(Heard) + Send>,
) -> Result<Box<dyn Hearing>, String> {
    let (commands, received) = mpsc::channel();
    let key = key.to_owned();
    let _hearing = thread::Builder::new()
        .name("dingus-hearing".to_owned())
        .spawn(move || {
            if let Err(detail) = hear(&key, &received, &mut *heard) {
                tracing::warn!(%detail, "couldn't hear the person");
                heard(Heard::Failed(detail));
            }
        })
        .map_err(|error| format!("Couldn't start listening: {error}"))?;
    Ok(Box::new(RealtimeHearing { commands }))
}

pub(crate) type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// Runs one turn's connection until its words are back, it fails, or the
/// app hangs up. Reports words itself; returns an error to report as failed.
fn hear(
    key: &str,
    commands: &Receiver<Command>,
    heard: &mut dyn FnMut(Heard),
) -> Result<(), String> {
    let mut socket = connect(REALTIME, key)?;
    let mut turn = Turn::default();
    let mut ready = false;
    let mut waiting = VecDeque::new();
    let mut committed: Option<Instant> = None;
    loop {
        loop {
            match commands.try_recv() {
                Ok(command) => waiting.push_back(command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _closing = socket.close(None);
                    return Ok(());
                }
            }
        }
        while ready && let Some(command) = waiting.pop_front() {
            match command {
                Command::Audio(pcm) => send(
                    &mut socket,
                    &json!({ "type": "input_audio_buffer.append", "audio": BASE64.encode(pcm) }),
                )?,
                Command::Commit => {
                    send(&mut socket, &json!({ "type": "input_audio_buffer.commit" }))?;
                    committed = Some(Instant::now());
                }
            }
        }
        if committed.is_some_and(|since| since.elapsed() > WORDS_TIMEOUT) {
            return Err("OpenAI didn't send the words back in time.".to_owned());
        }
        if let Some(event) = read(&mut socket)? {
            match turn.observe(&event) {
                Observed::Created => send(&mut socket, &session_update())?,
                Observed::Ready => ready = true,
                Observed::Heard(words) => {
                    let over = matches!(words, Heard::Done(_) | Heard::Failed(_));
                    heard(words);
                    if over {
                        let _closing = socket.close(None);
                        return Ok(());
                    }
                }
                Observed::Nothing => {}
            }
        }
    }
}

pub(crate) fn read(socket: &mut Socket) -> Result<Option<Value>, String> {
    match socket.read() {
        Ok(Message::Text(text)) => serde_json::from_str(text.as_str())
            .map(Some)
            .map_err(|error| format!("OpenAI sent something unreadable: {error}")),
        Ok(Message::Close(frame)) => {
            let reason = frame.map_or_default(|frame| frame.reason.to_string());
            Err(if reason.trim().is_empty() {
                "OpenAI closed the connection.".to_owned()
            } else {
                format!("OpenAI closed the connection: {reason}")
            })
        }
        Ok(_other) => Ok(None),
        Err(tungstenite::Error::Io(error))
            if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Ok(None)
        }
        Err(error) => Err(format!("The connection to OpenAI failed: {error}")),
    }
}

pub(crate) fn send(socket: &mut Socket, event: &Value) -> Result<(), String> {
    socket
        .send(Message::text(event.to_string()))
        .map_err(|error| format!("Couldn't send to OpenAI: {error}"))
}

/// Connects to the first of `addresses` that answers, in turn, so a broken
/// IPv6 route falls back to IPv4 the way the HTTP client's does. When none
/// answers, the last one's error says why.
fn open_tcp(
    addresses: impl IntoIterator<Item = SocketAddr>,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let mut failed = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                tracing::debug!(
                    %address,
                    %error,
                    "couldn't connect to OpenAI; trying the next address"
                );
                failed = Some(error);
            }
        }
    }
    Err(failed.map_or_else(
        || "Couldn't reach OpenAI. Check your connection.".to_owned(),
        |error| format!("Couldn't reach OpenAI: {error}"),
    ))
}

/// Opens the WebSocket, then polls it briefly between sends.
pub(crate) fn connect(url: &str, key: &str) -> Result<Socket, String> {
    let mut request = url
        .into_client_request()
        .map_err(|error| format!("Couldn't reach OpenAI: {error}"))?;
    let bearer = HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_invalid| "The saved OpenAI key has characters a key can't have.".to_owned())?;
    let _previous = request.headers_mut().insert(AUTHORIZATION, bearer);
    let addresses = (HOST, 443)
        .to_socket_addrs()
        .map_err(|error| format!("Couldn't reach OpenAI: {error}"))?;
    let stream = open_tcp(addresses, CONNECT_TIMEOUT)?;
    let timeouts = stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .and(stream.set_write_timeout(Some(CONNECT_TIMEOUT)))
        .and(stream.set_nodelay(true));
    timeouts.map_err(|error| format!("Couldn't reach OpenAI: {error}"))?;
    let (socket, _response) =
        tungstenite::client_tls(request, stream).map_err(|error| match error {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response)) => {
                let body = response
                    .body()
                    .as_deref()
                    .and_then(|body| serde_json::from_slice::<Value>(body).ok());
                let detail = body.as_ref().and_then(|body| body.get("error"));
                if detail.is_some() {
                    message(detail)
                } else {
                    format!("OpenAI answered {}.", response.status())
                }
            }
            tungstenite::HandshakeError::Failure(other) => {
                format!("Couldn't reach OpenAI: {other}")
            }
            tungstenite::HandshakeError::Interrupted(_) => {
                "OpenAI took too long to answer.".to_owned()
            }
        })?;
    let polling = match socket.get_ref() {
        MaybeTlsStream::Rustls(tls) => tls.get_ref().set_read_timeout(Some(POLL)),
        MaybeTlsStream::Plain(plain) => plain.set_read_timeout(Some(POLL)),
        _ => Ok(()),
    };
    polling.map_err(|error| format!("Couldn't reach OpenAI: {error}"))?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hearing_asks_for_live_words_at_24_khz_knowing_mergetray_words() {
        let update = session_update();
        assert_eq!(update["type"], "session.update");
        assert_eq!(update["session"]["type"], "transcription");
        let input = &update["session"]["audio"]["input"];
        assert_eq!(
            input["format"],
            json!({ "type": "audio/pcm", "rate": 24_000 })
        );
        assert_eq!(input["transcription"]["model"], LISTEN_MODEL);
        assert_eq!(input["transcription"]["languages"], json!(["en"]));
        let prompt = input["transcription"]["prompt"].as_str().unwrap();
        assert!(prompt.contains("Dingus"), "{prompt}");
        let keywords = input["transcription"]["keywords"].as_array().unwrap();
        for word in ["Dingus", "MergeTray", "worktree"] {
            assert!(
                keywords.iter().any(|keyword| keyword == word),
                "{keywords:?}"
            );
        }
        // The app decides when a turn ends; OpenAI only transcribes.
        assert_eq!(input["turn_detection"], Value::Null);
        assert_eq!(input["noise_reduction"]["type"], "far_field");
    }

    #[test]
    fn a_turn_gathers_live_words_then_the_transcript() {
        let mut turn = Turn::default();
        assert_eq!(
            turn.observe(&json!({ "type": "session.created" })),
            Observed::Created
        );
        assert_eq!(
            turn.observe(&json!({ "type": "session.updated" })),
            Observed::Ready
        );
        let delta = |text: Value| json!({ "type": "conversation.item.input_audio_transcription.delta", "item_id": "a", "delta": text });
        assert_eq!(
            turn.observe(&delta(json!("Take me"))),
            Observed::Heard(Heard::Words("Take me".to_owned()))
        );
        assert_eq!(
            turn.observe(&delta(json!(" to payments"))),
            Observed::Heard(Heard::Words("Take me to payments".to_owned()))
        );
        assert_eq!(turn.observe(&delta(Value::Null)), Observed::Nothing);
        assert_eq!(
            turn.observe(&json!({
                "type": "conversation.item.input_audio_transcription.completed",
                "item_id": "a", "content_index": 0, "transcript": "Take me to Payments."
            })),
            Observed::Heard(Heard::Done("Take me to Payments.".to_owned()))
        );
        assert_eq!(
            turn.observe(&json!({ "type": "input_audio_buffer.committed", "item_id": "a" })),
            Observed::Nothing
        );
    }

    #[test]
    fn connecting_tries_each_address_until_one_answers() {
        // Like an IPv6 address on a network where IPv6 is broken, then one that works.
        let listening = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let good = listening.local_addr().unwrap();
        let refused = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let stream = open_tcp([refused, good], Duration::from_secs(2)).unwrap();
        assert_eq!(stream.peer_addr().unwrap(), good);

        // None answers: the last one's own error shows.
        let failed = open_tcp([refused], Duration::from_secs(2)).unwrap_err();
        assert!(failed.starts_with("Couldn't reach OpenAI: "), "{failed}");
        let nothing = open_tcp([], Duration::from_secs(2)).unwrap_err();
        assert_eq!(nothing, "Couldn't reach OpenAI. Check your connection.");
    }

    #[test]
    fn openai_errors_come_through_in_its_words() {
        let mut turn = Turn::default();
        assert_eq!(
            turn.observe(&json!({
                "type": "conversation.item.input_audio_transcription.failed",
                "item_id": "a", "error": { "message": "Audio could not be decoded." }
            })),
            Observed::Heard(Heard::Failed("Audio could not be decoded.".to_owned()))
        );
        assert_eq!(
            turn.observe(&json!({
                "type": "error",
                "error": { "type": "invalid_request_error", "message": "Incorrect API key provided." }
            })),
            Observed::Heard(Heard::Failed("Incorrect API key provided.".to_owned()))
        );
        // Committing nothing (a sound too short for words) just hears nothing.
        assert_eq!(
            turn.observe(&json!({
                "type": "error",
                "error": { "code": "input_audio_buffer_commit_empty", "message": "buffer too small" }
            })),
            Observed::Heard(Heard::Done(String::new()))
        );
    }
}
