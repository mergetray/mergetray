//! Splits the `<spoken>…</spoken>` line Dingus opens a message with from the
//! text shown in the chat, as the message streams in.

/// How much of a message's opening is held back waiting for `</spoken>`.
/// Past this, the held text goes to the chat unchanged.
pub(crate) const MAX_HELD_CHARS: usize = 600;
/// The longest fallback line, in characters (before the ellipsis).
pub(crate) const MAX_FALLBACK_CHARS: usize = 280;

const OPEN: &str = "<spoken>";
const CLOSE: &str = "</spoken>";

/// What one piece of a message becomes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Split {
    /// Text for the chat. Empty while the opening could still be a spoken line.
    pub chat: String,
    /// The spoken line, once it closes.
    pub spoken: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    /// Nothing decided: the text so far could still open with `<spoken>`.
    #[default]
    Opening,
    /// Inside `<spoken>`, waiting for `</spoken>`.
    Inside,
    /// The spoken line closed; drop whitespace before the chat text.
    Closed,
    /// Everything else goes to the chat.
    Passing,
}

/// One per agent message. Feed it the message's deltas in order.
#[derive(Debug, Default)]
pub struct SpokenSplitter {
    state: State,
    /// Text held back while the opening is undecided.
    held: String,
    spoke: bool,
}

impl SpokenSplitter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, delta: &str) -> Split {
        match self.state {
            State::Passing => chat(delta.to_owned()),
            State::Closed => {
                let rest = delta.trim_start();
                if rest.is_empty() {
                    return Split::default();
                }
                self.state = State::Passing;
                chat(rest.to_owned())
            }
            State::Opening | State::Inside => {
                self.held.push_str(delta);
                self.decide()
            }
        }
    }

    /// The message ended: anything still held goes to the chat.
    pub fn finish(&mut self) -> Split {
        match self.state {
            State::Opening | State::Inside => self.give_up(),
            State::Closed | State::Passing => Split::default(),
        }
    }

    /// Whether this message had a spoken line.
    #[must_use]
    pub fn spoke(&self) -> bool {
        self.spoke
    }

    fn decide(&mut self) -> Split {
        let lead = self.held.trim_start();
        if self.state == State::Opening {
            if lead.starts_with(OPEN) {
                self.state = State::Inside;
            } else if OPEN.starts_with(lead) {
                return self.hold();
            } else {
                return self.give_up();
            }
        }
        let body = lead.get(OPEN.len()..).unwrap_or_default();
        // A closing tag only counts within the cap, so a whole message and the
        // same message in pieces always split the same way.
        let leading = self
            .held
            .len()
            .saturating_sub(lead.len())
            .saturating_add(OPEN.len());
        let closed = body.find(CLOSE).filter(|&end| {
            let through = leading.saturating_add(end).saturating_add(CLOSE.len());
            self.held
                .get(..through)
                .is_some_and(|text| text.chars().count() <= MAX_HELD_CHARS)
        });
        let Some(end) = closed else {
            return self.hold();
        };
        let line = body.get(..end).unwrap_or_default().trim();
        let rest = body
            .get(end.saturating_add(CLOSE.len())..)
            .unwrap_or_default()
            .trim_start();
        let spoken = (!line.is_empty()).then(|| line.to_owned());
        let split = Split {
            chat: rest.to_owned(),
            spoken,
        };
        self.spoke = split.spoken.is_some();
        self.state = if rest.is_empty() {
            State::Closed
        } else {
            State::Passing
        };
        self.held.clear();
        split
    }

    fn hold(&mut self) -> Split {
        if self.held.chars().count() > MAX_HELD_CHARS {
            self.give_up()
        } else {
            Split::default()
        }
    }

    fn give_up(&mut self) -> Split {
        self.state = State::Passing;
        chat(std::mem::take(&mut self.held))
    }
}

fn chat(text: String) -> Split {
    Split {
        chat: text,
        spoken: None,
    }
}

/// Splits a whole message the way [`SpokenSplitter`] splits it in pieces:
/// the spoken line, if any, and the chat text.
#[must_use]
pub fn split_message(text: &str) -> (Option<String>, String) {
    let mut splitter = SpokenSplitter::new();
    let first = splitter.push(text);
    let last = splitter.finish();
    (first.spoken, first.chat + &last.chat)
}

/// Where the first sentence of `text` ends: after its `.`, `!`, or `?`, or its line.
fn sentence_end(text: &str) -> usize {
    text.char_indices()
        .find(|&(index, c)| {
            c == '\n'
                || (matches!(c, '.' | '!' | '?')
                    && text
                        .get(index.saturating_add(1)..)
                        .and_then(|after| after.chars().next())
                        .is_none_or(char::is_whitespace))
        })
        .map_or(text.len(), |(index, c)| index.saturating_add(c.len_utf8()))
}

/// Whether the spoken `line` said `sentence`: as a sentence of its own, or,
/// for three words or more, in the same words in a row.
fn says(line: &str, sentence: &str) -> bool {
    let sentence = words(sentence);
    if sentence.is_empty() {
        return false;
    }
    let mut left = line.trim_start();
    while !left.is_empty() {
        let (first, after) = left
            .split_at_checked(sentence_end(left))
            .unwrap_or((left, ""));
        if words(first) == sentence {
            return true;
        }
        left = after.trim_start();
    }
    sentence.split(' ').count() >= 3
        && format!(" {} ", words(line)).contains(&format!(" {sentence} "))
}

/// Whether `text` opens with a heading, list item, table, quote, or code.
fn opens_structured(text: &str) -> bool {
    STRUCTURE.iter().any(|marker| text.starts_with(marker))
}

/// How a line of Markdown that isn't prose starts (numbered lists aside).
const STRUCTURE: &[&str] = &["```", "~~~", "#", "|", ">", "- ", "* ", "+ "];

/// `rest` without the sentences at its start that the spoken `line` already
/// said, so a reply that repeats itself shows and is read once.
#[must_use]
pub fn without_repeats(line: &str, rest: &str) -> String {
    let mut rest = rest.trim_start();
    loop {
        let (sentence, after) = rest
            .split_at_checked(sentence_end(rest))
            .unwrap_or((rest, ""));
        if opens_structured(rest) || !says(line, sentence) {
            return rest.to_owned();
        }
        rest = after.trim_start();
    }
}

/// Words that carry no meaning of their own, left out when comparing.
const FILLER: &[&str] = &[
    "the", "and", "that", "that's", "thats", "this", "with", "would", "from", "just", "its",
    "it's", "into", "your", "you", "are", "was", "has", "have", "for", "but", "not", "can", "will",
    "yes", "now", "then", "since", "until", "also", "there", "here", "what", "when", "which",
    "they", "them", "our", "out", "all", "any", "one", "too", "very", "really",
];

/// The meaningful words of `text`, roughly stemmed ("keeping" and "keep" match).
fn meaning(text: &str) -> std::collections::HashSet<String> {
    words(text)
        .split(' ')
        .filter(|word| word.chars().count() >= 3 && !FILLER.contains(word))
        .map(|word| {
            ["ing", "ed", "s"]
                .iter()
                .find_map(|ending| word.strip_suffix(ending).filter(|stem| stem.len() >= 3))
                .unwrap_or(word)
                .to_owned()
        })
        .collect()
}

/// Whether `rest` just rewords the spoken `line`: they share much of their
/// meaning. Such a rest is shown but not read aloud, so he doesn't say it twice.
#[must_use]
pub fn restates(line: &str, rest: &str) -> bool {
    let (said, written) = (meaning(line), meaning(rest));
    let shared = said.intersection(&written).count();
    let smaller = said.len().min(written.len());
    // At least a third of the shorter one's meaning, and more than a word or two.
    shared >= 3 && shared.saturating_mul(10) >= smaller.saturating_mul(3)
}

/// Lowercase words and numbers, for comparing what was said.
fn words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The most of a reply read aloud in full, in characters.
pub(crate) const MAX_READ_CHARS: usize = 600;
/// Spoken at the end of a reply when details were left on screen.
pub const MORE_DETAIL_CUE: &str = "There's more detail in the chat.";
/// Spoken when a reply had no spoken opening and only non-prose content on screen.
pub const CHAT_DETAIL_CUE: &str = "The details are in the chat.";

/// A reply short and plain enough to read aloud in full: prose only, with no
/// table, list, code, heading, or quote, and at most [`MAX_READ_CHARS`]. Its
/// text without Markdown, or `None` when it should only be summarized.
#[must_use]
pub fn readable(text: &str) -> Option<String> {
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let numbered = line.split_once(['.', ')']).is_some_and(|(number, rest)| {
            !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
                && rest.starts_with(' ')
        });
        if opens_structured(line) || numbered {
            return None;
        }
        lines.push(plain(line));
    }
    let text = lines.join(" ");
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= MAX_READ_CHARS).then(|| text.to_owned())
}

/// What still needs to be said aloud once a message finishes: any opening
/// `line` not already spoken while streaming, the `rest` when it is short and
/// plain (unless it only restates `line`), or a fallback opening when there was
/// no `<spoken>` line, followed by a brief audible cue whenever details stay on
/// screen unread.
#[must_use]
pub fn remaining_speech(line: Option<&str>, line_said: bool, rest: &str) -> Vec<String> {
    let mut say = Vec::new();
    if !line_said && let Some(line) = line {
        say.push(line.to_owned());
    }
    let reworded = line.is_some_and(|line| restates(line, rest));
    match readable(rest) {
        Some(_) if reworded => {}
        Some(all) => say.push(all),
        None if line.is_none() => {
            let (opening, has_more) = fallback_summary(rest);
            if let Some(opening) = opening {
                say.push(opening);
                if has_more {
                    say.push(MORE_DETAIL_CUE.to_owned());
                }
            } else if has_more {
                say.push(CHAT_DETAIL_CUE.to_owned());
            }
        }
        None if !rest.trim().is_empty() => {
            say.push(MORE_DETAIL_CUE.to_owned());
        }
        None => {}
    }
    say
}

/// A short line to say for a message with no spoken line: its first sentence
/// or two, without Markdown. `None` when there's nothing to say.
#[must_use]
pub fn fallback(text: &str) -> Option<String> {
    fallback_summary(text).0
}

/// Fallback opening for a message with no spoken line, and whether unread
/// details (skipped code/headings/tables or truncated text) stayed on screen.
fn fallback_summary(text: &str) -> (Option<String>, bool) {
    let mut fenced = false;
    let mut skipped = false;
    let mut words = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if fenced || line.starts_with('#') || line.starts_with('|') {
            skipped = true;
            continue;
        }
        let line = line.trim_start_matches('>').trim_start();
        let line = ["- ", "* ", "+ "]
            .iter()
            .find_map(|marker| line.strip_prefix(marker))
            .or_else(|| {
                let (number, rest) = line.split_once(". ")?;
                number.chars().all(|c| c.is_ascii_digit()).then_some(rest)
            })
            .unwrap_or(line);
        let cleaned = plain(line);
        if !cleaned.trim().is_empty() {
            words.push(cleaned);
        }
    }
    let joined = words.join(" ");
    let trimmed = joined.trim();
    let text = first_sentences(trimmed, 2);
    if text.is_empty() {
        return (None, skipped);
    }
    let truncated_sentences = text.len() < trimmed.len();
    if text.chars().count() <= MAX_FALLBACK_CHARS {
        return (Some(text.to_owned()), skipped || truncated_sentences);
    }
    let cut: String = text.chars().take(MAX_FALLBACK_CHARS).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    (Some(format!("{}…", cut.trim_end())), true)
}

/// `line` without emphasis, code marks, link targets, or spoken-line tags
/// (an unclosed `<spoken>` reaches the chat text unchanged).
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if let Some(tag) = [OPEN, CLOSE].into_iter().find(|&tag| rest.starts_with(tag)) {
            rest = rest.get(tag.len()..).unwrap_or_default();
            continue;
        }
        if c == '['
            && let Some((label, after)) = rest.get(1..).and_then(|tail| tail.split_once("]("))
            && let Some((_target, tail)) = after.split_once(')')
        {
            out.push_str(&plain(label));
            rest = tail;
            continue;
        }
        if !matches!(c, '*' | '`') && !rest.starts_with("__") {
            out.push(c);
        }
        let width = if rest.starts_with("__") {
            2
        } else {
            c.len_utf8()
        };
        rest = rest.get(width..).unwrap_or_default();
    }
    out
}

/// The first `count` sentences of `text`.
fn first_sentences(text: &str, count: usize) -> &str {
    let mut seen = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?')
            && chars.peek().is_none_or(|&(_, next)| next.is_whitespace())
        {
            seen += 1;
            if seen == count {
                return text
                    .get(..index.saturating_add(c.len_utf8()))
                    .unwrap_or(text);
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pieces: &[&str]) -> (Option<String>, String) {
        let mut splitter = SpokenSplitter::new();
        let mut chat = String::new();
        let mut spoken = None;
        for piece in pieces {
            let split = splitter.push(piece);
            chat.push_str(&split.chat);
            if split.spoken.is_some() {
                assert!(spoken.is_none(), "spoke twice");
                spoken = split.spoken;
            }
        }
        let split = splitter.finish();
        chat.push_str(&split.chat);
        assert!(split.spoken.is_none());
        assert_eq!(splitter.spoke(), spoken.is_some());
        (spoken, chat)
    }

    #[test]
    fn a_whole_tag_is_spoken_and_kept_out_of_the_chat() {
        assert_eq!(
            run(&["<spoken>Two streams need you.</spoken>\nHere's the list."]),
            (
                Some("Two streams need you.".to_owned()),
                "Here's the list.".to_owned()
            )
        );
    }

    #[test]
    fn a_tag_split_at_every_offset_splits_the_same() {
        let text = "  <spoken>Héllo there 👋</spoken>\n\nThe **rest**.";
        let expected = (
            Some("Héllo there 👋".to_owned()),
            "The **rest**.".to_owned(),
        );
        let boundaries: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
        for &first in &boundaries {
            for &second in boundaries.iter().filter(|&&second| second >= first) {
                let pieces = [
                    text.get(..first).unwrap(),
                    text.get(first..second).unwrap(),
                    text.get(second..).unwrap(),
                ];
                assert_eq!(run(&pieces), expected, "{pieces:?}");
            }
        }
        assert_eq!(split_message(text), expected);
    }

    #[test]
    fn a_message_without_a_tag_passes_through_at_once() {
        let mut splitter = SpokenSplitter::new();
        assert_eq!(splitter.push("Hi").chat, "Hi");
        assert_eq!(splitter.push(" there").chat, " there");
        assert_eq!(splitter.finish(), Split::default());
        assert_eq!(
            run(&["<b>bold</b> text"]),
            (None, "<b>bold</b> text".to_owned())
        );
        assert_eq!(run(&["<", "spo", "il>x"]), (None, "<spoil>x".to_owned()));
    }

    #[test]
    fn a_possible_tag_is_held_until_it_is_decided() {
        let mut splitter = SpokenSplitter::new();
        assert_eq!(splitter.push(" <spo").chat, "");
        assert_eq!(splitter.push("ken>Hi").chat, "");
        let split = splitter.push("</spoken>Rest");
        assert_eq!(split.spoken.as_deref(), Some("Hi"));
        assert_eq!(split.chat, "Rest");
    }

    #[test]
    fn an_unclosed_tag_goes_to_the_chat_unchanged() {
        let long = format!("<spoken>{}", "a".repeat(MAX_HELD_CHARS));
        assert_eq!(run(&[&long, " more"]), (None, format!("{long} more")));
        assert_eq!(split_message(&long), (None, long.clone()));
        assert_eq!(
            run(&["<spoken>never closed"]),
            (None, "<spoken>never closed".to_owned())
        );
    }

    #[test]
    fn only_the_opening_line_counts() {
        assert_eq!(
            run(&["First.\n<spoken>Later</spoken> stays"]),
            (None, "First.\n<spoken>Later</spoken> stays".to_owned())
        );
        assert_eq!(
            run(&["<spoken>One</spoken>Then <spoken>two</spoken>"]),
            (
                Some("One".to_owned()),
                "Then <spoken>two</spoken>".to_owned()
            )
        );
    }

    #[test]
    fn an_empty_spoken_line_says_nothing() {
        assert_eq!(run(&["<spoken> </spoken>Text"]), (None, "Text".to_owned()));
    }

    #[test]
    fn sentences_the_spoken_line_already_said_are_dropped_from_the_rest() {
        assert_eq!(
            without_repeats(
                "Hey, I'm here. What would you like to do next?",
                "What would you like to do next?"
            ),
            ""
        );
        assert_eq!(
            without_repeats(
                "Payments is ready.",
                "Payments is ready! Docs needs review."
            ),
            "Docs needs review."
        );
        assert_eq!(
            without_repeats("Two streams need you.", "Here's the list."),
            "Here's the list."
        );
        // Only a repeat at the start: the same words later are part of the details.
        assert_eq!(without_repeats("Done.", "Next:\n- Done."), "Next:\n- Done.");
    }

    #[test]
    fn only_whole_repeated_sentences_are_dropped() {
        for (line, rest) in [
            // A list's number isn't a sentence, even when the line has that digit.
            ("You have 12 streams waiting.", "1. Payments\n2. Docs"),
            ("Payments is ready.", "## Payments\nAll checks pass."),
            (
                "Here's what needs you today.",
                "# What needs you\n- Payments",
            ),
            (
                "Payments and docs are ready.",
                "- Payments and docs\n- Search",
            ),
            // A short sentence that happens to be inside what he said.
            ("I know the cause.", "No. The build is still red."),
            (
                "The payments stream is ready.",
                "Payments. It merged today.",
            ),
        ] {
            assert_eq!(without_repeats(line, rest), rest, "{line:?}");
        }
        // The same sentence, however short, is still a repeat.
        assert_eq!(without_repeats("Done. Anything else?", "Done."), "");
        // So is a longer run of the same words inside a sentence he said.
        assert_eq!(
            without_repeats(
                "Good news, payments is ready now.",
                "Payments is ready now. Docs isn't."
            ),
            "Docs isn't."
        );
    }

    #[test]
    fn a_rest_that_rewords_the_spoken_line_is_a_restatement() {
        assert!(restates(
            "Agreed, that's two thinking signs at once. Dropping the bubble in the transcript and keeping the one underneath would make it cleaner.",
            "Yes, remove it. Two thinking indicators at once just adds clutter. Keep the one underneath, since it's already the status line. Then the transcript area can stay empty until real text from me arrives."
        ));
        assert!(!restates("Two streams need you.", "Here's the list."));
        assert!(!restates(
            "I made the stream.",
            "Its session is starting now, and I'll check on it when it finishes."
        ));
    }

    #[test]
    fn a_short_plain_reply_is_read_in_full() {
        assert_eq!(
            readable("I created **Small front-end design polish** and its session is working now.\n\nIt's scoped to a few small fixes.").as_deref(),
            Some("I created Small front-end design polish and its session is working now. It's scoped to a few small fixes.")
        );
        assert_eq!(readable("  "), None);
    }

    #[test]
    fn tables_lists_code_and_long_replies_are_not_read_in_full() {
        assert_eq!(
            readable("Here:\n\n| Stream | State |\n|---|---|\n| Payments | Ready |"),
            None
        );
        assert_eq!(readable("Three things:\n- one\n- two"), None);
        assert_eq!(readable("Three things:\n1. one\n2. two"), None);
        assert_eq!(readable("Run this:\n```\nls\n```"), None);
        assert_eq!(readable("## Status\nAll good."), None);
        assert_eq!(readable(&"word ".repeat(200)), None);
    }

    #[test]
    fn fallback_keeps_the_first_sentences_without_markdown() {
        assert_eq!(
            fallback("## Status\n\n**Payments** is ready. `Docs` needs [review](https://x.y). Third one.\n- item").as_deref(),
            Some("Payments is ready. Docs needs review.")
        );
        assert_eq!(fallback("```\ncode\n```\nDone").as_deref(), Some("Done"));
        assert_eq!(fallback("  \n```rust\nfn x() {}\n```"), None);
        assert_eq!(
            fallback("<spoken>Looking at payments now. It's ready. More").as_deref(),
            Some("Looking at payments now. It's ready.")
        );
        assert_eq!(fallback("<spoken></spoken>"), None);
        let unclosed = format!("<spoken>{}", "a".repeat(MAX_HELD_CHARS));
        let (line, chat) = split_message(&unclosed);
        assert!(line.is_none());
        assert!(fallback(&chat).is_some_and(|line| !line.contains('<')));
        let long = "word ".repeat(200);
        assert!(fallback(&long).is_some_and(|line| line.chars().count() <= MAX_FALLBACK_CHARS + 1));
    }

    #[test]
    fn remaining_speech_cues_when_structured_or_long_rest_stays_on_screen() {
        assert_eq!(
            remaining_speech(
                Some("Two streams need you."),
                true,
                "Ready:\n- Payments\n- Docs"
            ),
            vec![MORE_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(
                Some("Two streams need you."),
                false,
                "Ready:\n- Payments\n- Docs"
            ),
            vec!["Two streams need you.", MORE_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(Some("Here's the summary."), true, &"word ".repeat(200)),
            vec![MORE_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(
                Some("Here's the table."),
                true,
                "| Stream | State |\n|---|---|\n| Payments | Ready |"
            ),
            vec![MORE_DETAIL_CUE]
        );
    }

    #[test]
    fn remaining_speech_skips_cue_when_the_whole_reply_was_read() {
        assert_eq!(
            remaining_speech(Some("Done."), true, ""),
            Vec::<String>::new()
        );
        assert_eq!(remaining_speech(Some("Done."), false, ""), vec!["Done."]);
        assert_eq!(
            remaining_speech(Some("Two streams need you."), true, "Here's the list."),
            vec!["Here's the list."]
        );
        assert_eq!(
            remaining_speech(
                Some("Agreed, two thinking signs at once is too many."),
                true,
                "Yes, remove it. Two thinking indicators at once just adds clutter."
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            remaining_speech(None, false, "**Payments** is ready. Docs needs review."),
            vec!["Payments is ready. Docs needs review."]
        );
        assert_eq!(remaining_speech(None, false, ""), Vec::<String>::new());
        assert_eq!(
            remaining_speech(None, false, "   \n "),
            Vec::<String>::new()
        );
    }

    #[test]
    fn remaining_speech_handles_untagged_long_and_structured_replies() {
        assert_eq!(
            remaining_speech(
                None,
                false,
                "## Status\n\n**Payments** is ready. `Docs` needs [review](https://x.y). Third one.\n- item"
            ),
            vec!["Payments is ready. Docs needs review.", MORE_DETAIL_CUE]
        );
        let long_prose = format!(
            "First sentence. Second sentence. {}",
            "More detail here. ".repeat(40)
        );
        assert_eq!(
            remaining_speech(None, false, &long_prose),
            vec!["First sentence. Second sentence.", MORE_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(None, false, "```\ncode\n```\nDone"),
            vec!["Done", MORE_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(None, false, "  \n```rust\nfn x() {}\n```"),
            vec![CHAT_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(
                None,
                false,
                "| Stream | State |\n|---|---|\n| Payments | Ready |"
            ),
            vec![CHAT_DETAIL_CUE]
        );
        assert_eq!(
            remaining_speech(None, false, "> Payments is ready."),
            vec!["Payments is ready."]
        );
    }
}
