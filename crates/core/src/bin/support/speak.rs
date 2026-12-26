//! Spoken-turn scripts shared by the agent fakes.
//!
//! A spoken turn's text starts with MergeTray's `<voice-turn>` note; the
//! script is what follows it. `speak <line> | <text>` answers with
//! `<spoken><line></spoken>` and then `<text>`, the tags split across deltas.

/// `text` without a leading voice note.
pub(super) fn script(text: &str) -> &str {
    text.strip_prefix("<voice-turn>")
        .and_then(|rest| rest.split_once("</voice-turn>"))
        .map_or(text, |(_note, rest)| {
            rest.strip_prefix('\n').unwrap_or(rest)
        })
}

/// The whole answer to `speak <rest>` and the deltas it streams as.
pub(super) fn answer(rest: &str) -> (String, Vec<String>) {
    let (line, text) = rest.split_once('|').unwrap_or((rest, ""));
    let (line, text) = (line.trim(), text.trim_start());
    let deltas = vec![
        "<spo".to_owned(),
        format!("ken>{line}</spo"),
        format!("ken>\n{text}"),
    ];
    (deltas.concat(), deltas)
}
