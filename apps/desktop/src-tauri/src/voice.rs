//! OpenAI behind Dingus's voice: checking the key, hearing the person live
//! (`hearing.rs`), the quick acknowledgement, and speech. All OpenAI traffic runs
//! here, never in the web view.

use std::time::Duration;

use mergetray_core::voice::provider::{Heard, Hearing, VoiceProvider};
use serde_json::{Value, json};

const API: &str = "https://api.openai.com/v1";
/// Text to speech, streamed as raw 24 kHz PCM.
const SPEECH_MODEL: &str = "gpt-4o-mini-tts";
/// The small, fast text model that writes the acknowledgement: OpenAI's smallest
/// current one, checked against the models list (Dec 2026). Fastest measured
/// alongside `gpt-6-luna` with reasoning off, about 0.7 to 1.0 s.
const ACK_MODEL: &str = "gpt-5.4-nano";

#[derive(Debug)]
pub(crate) struct OpenAi {
    client: reqwest::Client,
}

/// Dingus's voice for this build, or none when there's no HTTP client.
pub(crate) fn provider() -> Option<std::sync::Arc<dyn VoiceProvider>> {
    match OpenAi::new() {
        Ok(openai) => Some(std::sync::Arc::new(openai)),
        Err(error) => {
            tracing::warn!(%error, "Dingus's voice is off: no HTTP client");
            None
        }
    }
}

impl OpenAi {
    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        // Use the same TLS provider as the updater, regardless of which runs first.
        #[expect(
            deprecated,
            reason = "matches tauri-plugin-updater's ring TLS provider until it migrates off ring"
        )]
        let _provider = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(10))
            // One client for every request, keeping its connection open between turns,
            // so a quick acknowledgement isn't spent on a fresh TLS handshake.
            .pool_idle_timeout(Duration::from_secs(120))
            .tcp_keepalive(Duration::from_secs(30))
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("MergeTray/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self { client })
    }

    fn post(&self, path: &str, key: &str) -> reqwest::RequestBuilder {
        self.client.post(format!("{API}{path}")).bearer_auth(key)
    }
}

/// OpenAI's own message for a failed response, or its status.
async fn failure(response: reqwest::Response) -> String {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|body| {
            body.pointer("/error/message")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| format!("OpenAI answered {status}."))
}

fn network(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "OpenAI took too long to answer.".to_owned()
    } else if error.is_connect() {
        "Couldn't reach OpenAI. Check your connection.".to_owned()
    } else {
        format!("Couldn't reach OpenAI: {error}")
    }
}

async fn ok(request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    let response = request.send().await.map_err(|error| network(&error))?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(failure(response).await)
    }
}

async fn json_of(request: reqwest::RequestBuilder) -> Result<Value, String> {
    ok(request)
        .await?
        .json::<Value>()
        .await
        .map_err(|error| network(&error))
}

impl VoiceProvider for OpenAi {
    fn warm(&self, key: &str) {
        // A free request opens the HTTPS connection, which the client keeps alive
        // (one client, pooled) for the acknowledgement and speech that follow.
        let started = std::time::Instant::now();
        let warmed = tauri::async_runtime::block_on(ok(self
            .client
            .get(format!("{API}/models"))
            .bearer_auth(key)));
        tracing::debug!(
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            ok = warmed.is_ok(),
            "warmed the connection to OpenAI"
        );
    }

    fn check_key(&self, key: &str) -> Result<(), String> {
        tauri::async_runtime::block_on(async {
            let _models = ok(self.client.get(format!("{API}/models")).bearer_auth(key)).await?;
            Ok(())
        })
    }

    fn listen(
        &self,
        key: &str,
        heard: Box<dyn FnMut(Heard) + Send>,
    ) -> Result<Box<dyn Hearing>, String> {
        crate::hearing::listen(key, heard)
    }

    fn respond(
        &self,
        key: &str,
        instructions: &str,
        input: &str,
        schema: &Value,
    ) -> Result<String, String> {
        tauri::async_runtime::block_on(async {
            let reply = json_of(self.post("/chat/completions", key).json(&json!({
                "model": ACK_MODEL,
                "messages": [
                    { "role": "system", "content": instructions },
                    { "role": "user", "content": input },
                ],
                "max_completion_tokens": 60,
                // One call sorts what was said and gives the line to say.
                "response_format": {
                    "type": "json_schema",
                    "json_schema": { "name": "acknowledgement", "strict": true, "schema": schema },
                },
                // A reasoning model can spend the whole budget thinking and say nothing.
                "reasoning_effort": "none",
            })))
            .await?;
            Ok(reply
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned())
        })
    }

    fn speak(
        &self,
        key: &str,
        voice: &str,
        style: &str,
        text: &str,
        audio: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), String> {
        tauri::async_runtime::block_on(async {
            let mut response = ok(self.post("/audio/speech", key).json(&json!({
                "model": SPEECH_MODEL,
                "voice": voice,
                "input": text,
                "instructions": style,
                "response_format": "pcm",
            })))
            .await?;
            // Samples are two bytes; a chunk can end halfway through one.
            let mut carry: Option<u8> = None;
            while let Some(chunk) = response.chunk().await.map_err(|error| network(&error))? {
                let mut bytes = Vec::with_capacity(chunk.len().saturating_add(1));
                bytes.extend(carry.take());
                bytes.extend_from_slice(&chunk);
                if bytes.len() % 2 == 1 {
                    carry = bytes.pop();
                }
                if !bytes.is_empty() && !audio(&bytes) {
                    break;
                }
            }
            Ok(())
        })
    }
}
