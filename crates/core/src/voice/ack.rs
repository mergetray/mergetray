//! The quick spoken reaction before Dingus answers a spoken turn. One call to
//! a small text model sorts what was said (a request, small talk, navigation,
//! or stop) and gives the line to say, as structured output. It starts on the
//! live words while the person pauses at the end of their turn, so its
//! latency overlaps that pause; the turn uses it if the final words match.
//! If it's late or fails, greetings and mic checks get a canned line and
//! everything else goes on without one.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use super::provider::VoiceProvider;

/// How long a spoken turn waits for a reaction asked for when it arrives.
/// OpenAI's smallest models take about 0.7 to 1.1 s even on a warm connection.
pub const ACK_TIMEOUT: Duration = Duration::from_millis(1500);
/// How long a reaction started early, on the live words, may take in all
/// (it began about a second before the turn arrived).
pub const EARLY_BUDGET: Duration = Duration::from_millis(2500);

/// The longest line kept, in characters.
const MAX_ACK_CHARS: usize = 120;

pub(crate) const INSTRUCTIONS: &str = "You give the very first spoken reaction of Dingus, a calm, friendly assistant who oversees a person's coding projects, the moment the person finishes speaking. Someone else does the actual work and answers afterwards.

Sort what they said, and give the line to say:
- request: they asked you to do, check, find, or explain something, or to get to work or suggest what to do, even if it starts with a greeting or thanks. Line: a short reaction (at most six words) that shows what you heard, without promising anything.
- small_talk: greetings, thanks, chit-chat, or mic checks, with nothing to do. Line: a short, natural reply in kind (at most eight words).
- navigation: they asked to open, show, or go to something (\"take me to…\"). Line: null.
- stop: they told you to stop, wait, hold on, or never mind. Line: null.

Examples:
\"Hey, check the payments stream.\" → {\"kind\":\"request\",\"line\":\"Checking the payments stream.\"}
\"Morning, what's failing on CI?\" → {\"kind\":\"request\",\"line\":\"Hmm, CI. Let's see.\"}
\"Thanks, now open the PR.\" → {\"kind\":\"navigation\",\"line\":null}
\"Yo Dingus, what's going on my G?\" → {\"kind\":\"small_talk\",\"line\":\"Hey! Not much, what's up?\"}
\"I'm just testing the mic.\" → {\"kind\":\"small_talk\",\"line\":\"Loud and clear.\"}
\"Take me to the Payments stream.\" → {\"kind\":\"navigation\",\"line\":null}
\"Wait, hold on.\" → {\"kind\":\"stop\",\"line\":null}
\"Can you see why the build is slow?\" → {\"kind\":\"request\",\"line\":\"Good question, the build.\"}
\"Ready to get some work done. Let's do it.\" → {\"kind\":\"request\",\"line\":\"Let's see what's open.\"}

Rules for lines:
- Never start with \"Got it\", and vary how you start.
- Never promise or commit to anything: no \"I'll\", \"I will\", or \"let me\".
- Never say whether something can or can't be done, and never give an answer or a fact.
- Never mention notes, tags, transcripts, or that they spoke.
- No names of files or branches, no numbers, no Markdown.";

/// What the person said, as the model sorts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Asked to do, check, find, or explain something.
    Request,
    /// Greetings, thanks, chit-chat, or a mic check: nothing to do.
    SmallTalk,
    /// Asked to open, show, or go to something.
    Navigation,
    /// Told to stop, wait, or never mind.
    Stop,
}

/// The sorted words and the line to say first, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub kind: Kind,
    pub line: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    kind: Kind,
    line: Option<String>,
}

/// The structured output the model must give.
#[must_use]
pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": ["request", "small_talk", "navigation", "stop"] },
            "line": { "type": ["string", "null"] },
        },
        "required": ["kind", "line"],
        "additionalProperties": false,
    })
}

/// The model's reply, sorted, with a line only for a request or small talk,
/// and never one that promises something.
#[must_use]
pub fn parse(reply: &str) -> Option<Reply> {
    let raw: Raw = serde_json::from_str(reply.trim()).ok()?;
    let line = match raw.kind {
        Kind::Request | Kind::SmallTalk => raw.line.as_deref().and_then(clean),
        Kind::Navigation | Kind::Stop => None,
    };
    Some(Reply {
        kind: raw.kind,
        line,
    })
}

/// Lowercase words, without punctuation, one space apart.
fn plain(words: &str) -> String {
    let plain: String = words
        .to_lowercase()
        .replace('’', "'")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Bare "stop", "wait", or "no" (or nothing): it's clear at once, so no
/// reaction is asked for.
#[must_use]
pub fn holds(words: &str) -> bool {
    matches!(plain(words).as_str(), "stop" | "wait" | "no" | "")
}

/// Greetings and thanks, as [`plain`] gives them. Only for the fallback.
const GREETINGS: &[&str] = &[
    "hey",
    "hi",
    "hello",
    "yo",
    "morning",
    "good morning",
    "good afternoon",
    "good evening",
    "thanks",
    "thank you",
    "cheers",
    "bye",
    "goodbye",
    "how are you",
    "how's it going",
    "what up",
    "what's up",
    "whats up",
    "sup",
];
/// Phrases of someone checking the mic. Only for the fallback.
const MIC_CHECKS: &[&str] = &[
    "testing",
    "test",
    "can you hear me",
    "mic check",
    "i'm just testing the mic",
    "just testing the mic",
    "testing the mic",
    "testing the microphone",
];
/// Words that add nothing to a greeting or mic check. Only for the fallback.
const PADDING: &[&str] = &[
    "dingus",
    "there",
    "again",
    "one two",
    "one two three",
    "1 2",
    "1 2 3",
];

/// What to say when the model is late or fails: a hello for a greeting,
/// "Loud and clear." for a mic check, and nothing otherwise. Small talk keeps
/// Dingus quiet, so every word has to be part of one: "Thanks, merge it" is
/// his to answer.
#[must_use]
pub fn fallback(words: &str) -> Option<Reply> {
    let plain = plain(words);
    let mut rest = plain.as_str();
    let (mut greeting, mut mic_check) = (false, false);
    while !rest.is_empty() {
        // The longest phrase that comes next, in whole words.
        let (phrase, after) = GREETINGS
            .iter()
            .chain(MIC_CHECKS)
            .chain(PADDING)
            .filter_map(|&phrase| {
                let after = rest.strip_prefix(phrase)?;
                (after.is_empty() || after.starts_with(' ')).then_some((phrase, after))
            })
            .max_by_key(|(phrase, _after)| phrase.len())?;
        greeting |= GREETINGS.contains(&phrase);
        mic_check |= MIC_CHECKS.contains(&phrase);
        rest = after.trim_start();
    }
    let line = if mic_check {
        "Loud and clear."
    } else if greeting {
        "Hey!"
    } else {
        return None;
    };
    Some(Reply {
        kind: Kind::SmallTalk,
        line: Some(line.to_owned()),
    })
}

/// Whether live words and the final ones are the same, but for case and punctuation.
pub(crate) fn same_words(live: &str, last: &str) -> bool {
    plain(live) == plain(last)
}

/// Whether live words and the final ones are close enough that a reaction to
/// the first fits the second: at most one word in six differs (at least one).
#[must_use]
pub fn close_enough(live: &str, last: &str) -> bool {
    let (live, last) = (plain(live), plain(last));
    let live: Vec<&str> = live.split(' ').filter(|word| !word.is_empty()).collect();
    let last: Vec<&str> = last.split(' ').filter(|word| !word.is_empty()).collect();
    let allowed = (live.len().max(last.len()) / 6).max(1);
    // Edit distance in words, one row at a time.
    let mut row: Vec<usize> = (0..=last.len()).collect();
    for (i, word) in live.iter().enumerate() {
        let mut diagonal = row.first().copied().unwrap_or_default();
        if let Some(first) = row.first_mut() {
            *first = i.saturating_add(1);
        }
        for (j, other) in last.iter().enumerate() {
            let above = row.get(j.saturating_add(1)).copied().unwrap_or_default();
            let left = row.get(j).copied().unwrap_or_default();
            let cost = usize::from(word != other);
            let next = (diagonal.saturating_add(cost))
                .min(above.saturating_add(1))
                .min(left.saturating_add(1));
            diagonal = above;
            if let Some(cell) = row.get_mut(j.saturating_add(1)) {
                *cell = next;
            }
        }
    }
    row.last().copied().unwrap_or_default() <= allowed
}

/// A line fit to say: one short line, never a promise, never "Got it".
#[must_use]
pub fn clean(line: &str) -> Option<String> {
    let line = line.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    let lower = line.to_lowercase().replace('’', "'");
    // A promise the person can hold him to, or the opener it always fell back on.
    let promises = ["i'll", "i will", "i'm going to", "i am going to", "let me"]
        .iter()
        .any(|promise| lower.contains(promise));
    if line.is_empty()
        || line.chars().count() > MAX_ACK_CHARS
        || line.contains('\n')
        || lower.starts_with("got it")
        || promises
    {
        return None;
    }
    Some(line.to_owned())
}

/// The instructions, naming the last few lines so the next one starts
/// differently.
#[must_use]
pub fn instructions_avoiding(recent: &[String]) -> String {
    if recent.is_empty() {
        return INSTRUCTIONS.to_owned();
    }
    let said: Vec<String> = recent.iter().map(|line| format!("\"{line}\"")).collect();
    format!(
        "{INSTRUCTIONS}\n\nYour last few lines were {}. Start differently from all of them.",
        said.join(", ")
    )
}

/// What waiting for a reaction came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ack {
    /// The model's answer, in time.
    Replied(Reply),
    /// Not back in time.
    Late,
    /// The service refused, or its answer couldn't be read.
    Failed(String),
}

/// A reaction on its way, asked for on `words` at `started`. Dropping it
/// lets the request finish unheard.
#[derive(Debug)]
pub(crate) struct Asking {
    pub(crate) words: String,
    pub(crate) started: Instant,
    answer: mpsc::Receiver<Result<String, String>>,
}

impl Asking {
    /// Waits for the answer until `until`.
    pub(crate) fn wait(self, until: Instant) -> Ack {
        let left = until.saturating_duration_since(Instant::now());
        match self.answer.recv_timeout(left) {
            Ok(Ok(reply)) => parse(&reply).map_or_else(
                || Ack::Failed("OpenAI's quick reaction couldn't be read.".to_owned()),
                Ack::Replied,
            ),
            Ok(Err(detail)) => Ack::Failed(detail),
            Err(_late) => Ack::Late,
        }
    }
}

/// Asks for a reaction to `words` in the background.
pub(crate) fn ask(
    provider: &Arc<dyn VoiceProvider>,
    key: &str,
    words: &str,
    recent: &[String],
) -> Option<Asking> {
    let (sender, answer) = mpsc::channel();
    let provider = Arc::clone(provider);
    let key = key.to_owned();
    let asked = words.to_owned();
    let instructions = instructions_avoiding(recent);
    let started = Instant::now();
    let spawned = thread::Builder::new()
        .name("dingus-ack".to_owned())
        .spawn(move || {
            let reply = provider.respond(&key, &instructions, &asked, &schema());
            let ok = reply.is_ok();
            // Nobody waits for a late or cancelled one; it's only logged.
            let unheard = sender.send(reply).is_err();
            tracing::debug!(
                ms = millis(started.elapsed()),
                ok,
                unheard,
                "quick reaction came back"
            );
        });
    spawned.ok().map(|_thread| Asking {
        words: words.to_owned(),
        started,
        answer,
    })
}

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bare_stop_wait_and_no_hold_without_asking() {
        for words in ["stop", "Stop.", " wait ", "No!", ""] {
            assert!(holds(words), "{words:?}");
        }
        for words in [
            "stop the payments run",
            "Hey there.",
            "Hey, check the payments stream.",
            "okay",
        ] {
            assert!(!holds(words), "{words:?}");
        }
    }

    #[test]
    fn the_reply_is_sorted_and_its_line_cleaned() {
        assert_eq!(
            parse(r#"{"kind":"request","line":"Checking the payments stream."}"#),
            Some(Reply {
                kind: Kind::Request,
                line: Some("Checking the payments stream.".to_owned())
            })
        );
        assert_eq!(
            parse(r#"{"kind":"small_talk","line":"Hey! Not much, what's up?"}"#),
            Some(Reply {
                kind: Kind::SmallTalk,
                line: Some("Hey! Not much, what's up?".to_owned())
            })
        );
        // Navigation and stop never say anything first, whatever comes back.
        assert_eq!(
            parse(r#"{"kind":"navigation","line":"Opening it."}"#),
            Some(Reply {
                kind: Kind::Navigation,
                line: None
            })
        );
        assert_eq!(
            parse(r#"{"kind":"stop","line":null}"#),
            Some(Reply {
                kind: Kind::Stop,
                line: None
            })
        );
        // A promise is never said.
        assert_eq!(
            parse(r#"{"kind":"request","line":"Got it, I'll look."}"#),
            Some(Reply {
                kind: Kind::Request,
                line: None
            })
        );
        assert_eq!(parse("Sure!"), None);
    }

    #[test]
    fn the_schema_asks_for_a_kind_and_a_line() {
        let schema = schema();
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            serde_json::json!(["request", "small_talk", "navigation", "stop"])
        );
        assert_eq!(schema["required"], serde_json::json!(["kind", "line"]));
        assert_eq!(schema["additionalProperties"], false);
    }

    #[test]
    fn the_fallback_only_answers_greetings_and_mic_checks() {
        assert_eq!(
            fallback("Hey there."),
            Some(Reply {
                kind: Kind::SmallTalk,
                line: Some("Hey!".to_owned())
            })
        );
        assert_eq!(
            fallback("Can you hear me?"),
            Some(Reply {
                kind: Kind::SmallTalk,
                line: Some("Loud and clear.".to_owned())
            })
        );
        assert_eq!(fallback("Hey, check the payments stream."), None);
        assert_eq!(fallback("Why is the build slow?"), None);
    }

    #[test]
    fn the_fallback_never_answers_for_a_request() {
        // Small talk keeps Dingus quiet, so anything more than it must reach him.
        for words in [
            "Run the testing workflow.",
            "Is the microphone stream done?",
            "Thanks, merge it.",
            "Hey Dingus, deploy payments.",
            "Hey, status?",
            "What's up with payments?",
            "Can you hear me? Open the PR.",
        ] {
            assert_eq!(fallback(words), None, "{words:?}");
        }
        for words in [
            "Hey Dingus!",
            "Hi there, how are you?",
            "Good morning, Dingus.",
        ] {
            let line = fallback(words).and_then(|reply| reply.line);
            assert_eq!(line.as_deref(), Some("Hey!"), "{words:?}");
        }
        for words in ["Testing, testing, one two three.", "Hey, can you hear me?"] {
            let line = fallback(words).and_then(|reply| reply.line);
            assert_eq!(line.as_deref(), Some("Loud and clear."), "{words:?}");
        }
    }

    #[test]
    fn live_words_match_the_final_ones_when_they_barely_differ() {
        assert!(close_enough(
            "Check the payments",
            "Check the payments stream."
        ));
        assert!(close_enough(
            "check the payment stream",
            "Check the payments stream!"
        ));
        assert!(!close_enough(
            "Check the payments stream",
            "Take me to the settings."
        ));
        assert!(!close_enough(
            "Hey",
            "Hey, can you check why the build is failing?"
        ));
    }

    #[test]
    fn the_recent_acknowledgements_are_named_so_they_are_not_reused() {
        let instructions =
            instructions_avoiding(&["Checking that.".to_owned(), "Hmm, okay.".to_owned()]);
        assert!(instructions.starts_with(INSTRUCTIONS), "{instructions}");
        assert!(
            instructions.contains("\"Checking that.\""),
            "{instructions}"
        );
        assert!(instructions.contains("\"Hmm, okay.\""), "{instructions}");
        assert_eq!(instructions_avoiding(&[]), INSTRUCTIONS);
    }

    #[test]
    fn clean_keeps_one_short_line_without_promises() {
        assert_eq!(clean(" \"On it.\" ").as_deref(), Some("On it."));
        assert_eq!(clean("  "), None);
        assert_eq!(clean("One.\nTwo."), None);
        assert_eq!(clean(&"word ".repeat(40)), None);
        for reply in [
            "Got it—I'll investigate that.",
            "I'll take a look and adjust.",
            "Sure, I will review the acknowledgers.",
            "I'm going to check that now.",
            "Let me track that down.",
        ] {
            assert_eq!(clean(reply), None, "{reply:?}");
        }
        assert_eq!(
            clean("Hmm, the last word.").as_deref(),
            Some("Hmm, the last word.")
        );
    }
}
