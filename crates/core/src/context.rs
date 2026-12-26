//! The stream's context doc: Markdown kept in `streams.intent`, with a
//! version for every applied change. People edit it directly, checked against
//! the revision their editor loaded. Agents edit one section at a time; their
//! edits land at once, marked as not reviewed, until a person accepts them or
//! undoes them a turn at a time.
//!
//! The text holds a doc per linked issue, each after a
//! `<!-- mergetray:issue owner/repo#12 -->` marker; text before the first
//! marker is the stream's own doc. Agents name a doc and a heading, and the core
//! rebuilds the whole text, so the markers stay intact.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{ActionOutcome, Actor, ActorKind};
use crate::db;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, ContextProposalId, SessionId, StreamId};
use crate::time::Timestamp;

/// How many versions history returns.
const MAX_VERSIONS: u32 = 100;

/// An agent's change to one section of the doc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ContextEdit {
    /// Replace the section's text under its heading, adding the section at
    /// the end of the doc when there isn't one.
    Replace { body: String },
    /// Replace `old_text`, which must appear exactly once, with `new_text`.
    ReplaceText { old_text: String, new_text: String },
}

text_enum!(
    /// Where an agent's edit stands with the person.
    ProposalStatus {
        /// In the doc, not reviewed yet.
        Pending => "pending",
        Accepted => "accepted",
        /// A person undid it.
        Rejected => "rejected",
    }
);

/// An agent's edit to the doc: applied, and waiting for a person until accepted or undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextProposal {
    pub id: ContextProposalId,
    pub stream_id: StreamId,
    pub session_id: SessionId,
    /// The issue's doc (`owner/repo#12`), or `None` for the stream's own.
    pub doc: Option<String>,
    /// The heading it changes, as the doc spells it; `None` for the whole doc.
    pub section: Option<String>,
    /// The section's text before the edit; `None` when it added the section.
    pub before: Option<String>,
    pub after: String,
    pub reason: String,
    pub base_revision: u32,
    /// The version the edit wrote.
    pub revision: u32,
    /// The agent's turn, so a person can undo one turn's edits together.
    pub batch: String,
    pub status: ProposalStatus,
    pub created_at: Timestamp,
}

/// One applied change to the doc. Versions are never edited or removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextVersion {
    pub revision: u32,
    /// The whole doc after the change.
    pub markdown: String,
    /// Who wrote the text: a person, or an agent.
    pub actor: ActorKind,
    pub session_id: Option<SessionId>,
    /// For an agent's edit, whether a person has accepted or undone it yet.
    pub review: Option<ProposalStatus>,
    pub proposal_id: Option<ContextProposalId>,
    /// The action that wrote it, such as `edit_context`.
    pub action: String,
    /// Headings whose text changed.
    pub sections: Vec<String>,
    pub reason: String,
    pub restored_from: Option<u32>,
    pub created_at: Timestamp,
}

/// The doc's revision and the agents' edits not reviewed yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextState {
    pub revision: u32,
    /// Oldest first.
    pub proposals: Vec<ContextProposal>,
}

/// Who a version credits, and how it came about.
pub(crate) struct Authorship<'a> {
    pub actor: ActorKind,
    pub session_id: Option<SessionId>,
    pub proposal_id: Option<ContextProposalId>,
    pub action: &'static str,
    pub reason: &'a str,
    pub restored_from: Option<u32>,
}

impl<'a> Authorship<'a> {
    pub(crate) fn of(actor: Actor, action: &'static str, reason: &'a str) -> Self {
        Self {
            actor: actor.kind(),
            session_id: actor.session_id(),
            proposal_id: None,
            action,
            reason,
            restored_from: None,
        }
    }
}

// ---- the text --------------------------------------------------------------

const MARKER_START: &str = "<!-- mergetray:issue ";
const MARKER_END: &str = " -->";

/// The text split into docs: the stream's own (`None`) first, then each
/// issue's in the order written. Mirrors `splitSections` in the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Docs(Vec<(Option<String>, String)>);

/// A fence that opens a code block, and what follows it on the line.
fn fence(line: &str) -> Option<(String, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line.get(indent..)?;
    let mark = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = rest.len() - rest.trim_start_matches(mark).len();
    (run >= 3).then(|| (mark.to_string().repeat(run), rest.get(run..).unwrap_or("")))
}

/// Calls `visit` with each line and whether it's outside a code block.
fn each_line<'a>(text: &'a str, mut visit: impl FnMut(&'a str, bool)) {
    let mut open = String::new();
    for line in text.lines() {
        let delimiter = fence(line);
        if !open.is_empty() {
            if let Some((mark, rest)) = &delimiter
                && mark.starts_with(open.as_str())
                && rest.trim().is_empty()
            {
                open.clear();
            }
            visit(line, false);
            continue;
        }
        if let Some((mark, rest)) = delimiter
            && !(mark.starts_with('`') && rest.contains('`'))
        {
            open = mark;
            visit(line, false);
            continue;
        }
        visit(line, true);
    }
}

fn marker_key(line: &str) -> Option<&str> {
    let key = line
        .trim()
        .strip_prefix(MARKER_START)?
        .strip_suffix(MARKER_END)?;
    (!key.is_empty() && !key.contains(char::is_whitespace)).then_some(key)
}

impl Docs {
    pub(crate) fn split(markdown: &str) -> Self {
        let mut docs: Vec<(Option<String>, Vec<&str>)> = vec![(None, Vec::new())];
        let mut current = 0;
        let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
        each_line(&normalized, |line, outside| {
            if outside && let Some(key) = marker_key(line) {
                current = docs
                    .iter()
                    .position(|(k, _)| k.as_deref() == Some(key))
                    .unwrap_or_else(|| {
                        docs.push((Some(key.to_owned()), Vec::new()));
                        docs.len() - 1
                    });
            } else if let Some((_, lines)) = docs.get_mut(current) {
                lines.push(line);
            }
        });
        Self(
            docs.into_iter()
                .map(|(key, lines)| (key, lines.join("\n").trim().to_owned()))
                .collect(),
        )
    }

    /// The whole text again, leaving out empty docs. Mirrors `joinSections`.
    pub(crate) fn join(&self) -> String {
        self.0
            .iter()
            .filter(|(_, doc)| !doc.trim().is_empty())
            .map(|(key, doc)| match key {
                None => doc.trim().to_owned(),
                Some(key) => format!("{MARKER_START}{key}{MARKER_END}\n{}", doc.trim()),
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn get(&self, key: Option<&str>) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.as_deref() == key)
            .map(|(_, doc)| doc.as_str())
    }

    fn set(&mut self, key: Option<&str>, doc: String) {
        match self.0.iter_mut().find(|(k, _)| k.as_deref() == key) {
            Some((_, text)) => *text = doc,
            None => self.0.push((key.map(ToOwned::to_owned), doc)),
        }
    }

    fn keys(&self) -> impl Iterator<Item = Option<&str>> {
        self.0.iter().map(|(key, _)| key.as_deref())
    }
}

/// A heading and the lines under it, up to the next heading at its level or above.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Section {
    heading: String,
    level: usize,
    /// The heading's line.
    line: usize,
    /// The line after the section's last.
    end: usize,
}

fn heading(line: &str) -> Option<(usize, String)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line.get(indent..)?;
    let level = rest.len() - rest.trim_start_matches('#').len();
    if !(1..=6).contains(&level) {
        return None;
    }
    let text = rest.get(level..)?;
    if !text.is_empty() && !text.starts_with(char::is_whitespace) {
        return None;
    }
    let text = text.trim();
    // A closing run of #s, set off by a space, isn't part of the heading.
    let text = match text.trim_end_matches('#') {
        stripped
            if stripped.len() < text.len() && (stripped.is_empty() || stripped.ends_with(' ')) =>
        {
            stripped.trim()
        }
        _ => text,
    };
    Some((level, text.to_owned()))
}

fn sections(doc: &str) -> (Vec<&str>, Vec<Section>) {
    let mut lines = Vec::new();
    let mut found: Vec<Section> = Vec::new();
    each_line(doc, |line, outside| {
        if outside && let Some((level, text)) = heading(line) {
            found.push(Section {
                heading: text,
                level,
                line: lines.len(),
                end: 0,
            });
        }
        lines.push(line);
    });
    let starts: Vec<(usize, usize)> = found.iter().map(|s| (s.line, s.level)).collect();
    for section in &mut found {
        section.end = starts
            .iter()
            .find(|(line, level)| *line > section.line && *level <= section.level)
            .map_or(lines.len(), |(line, _)| *line);
    }
    (lines, found)
}

fn body_of(lines: &[&str], section: &Section) -> String {
    lines
        .get(section.line + 1..section.end)
        .unwrap_or_default()
        .join("\n")
        .trim()
        .to_owned()
}

fn same_heading(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The section named `name` in `doc`, refusing a name used twice.
fn find_section<'a>(
    doc: &'a str,
    name: &str,
) -> Result<Option<(Vec<&'a str>, Section)>, CoreError> {
    let (lines, all) = sections(doc);
    let mut matches = all.into_iter().filter(|s| same_heading(&s.heading, name));
    let Some(section) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(CoreError::invalid(format!(
            "More than one section is named \"{name}\"; edit it with oldText and newText instead."
        )));
    }
    Ok(Some((lines, section)))
}

/// Lifts every section named `name` out of `doc`: their bodies, merged in doc
/// order (`None` when missing or empty), and the doc without them, trimmed.
///
/// A match ends at the next heading at its level or above, and never runs past
/// the next `##`: a `# How they talk` written by hand mustn't swallow the
/// `##` sections after it.
pub(crate) fn take_section(doc: &str, name: &str) -> (Option<String>, String) {
    let (lines, all) = sections(doc);
    let starts: Vec<(usize, usize)> = all.iter().map(|s| (s.line, s.level)).collect();
    let mut taken = vec![false; lines.len()];
    let mut bodies: Vec<String> = Vec::new();
    for section in all.iter().filter(|s| same_heading(&s.heading, name)) {
        // Already gone with an earlier match it was nested in.
        if taken.get(section.line).copied().unwrap_or(true) {
            continue;
        }
        let floor = section.level.max(2);
        let end = starts
            .iter()
            .find(|(line, level)| *line > section.line && *level <= floor)
            .map_or(lines.len(), |(line, _)| *line);
        let section = Section {
            end,
            ..section.clone()
        };
        let body = body_of(&lines, &section);
        if !body.is_empty() {
            bodies.push(body);
        }
        if let Some(range) = taken.get_mut(section.line..end) {
            range.fill(true);
        }
    }
    if !taken.contains(&true) {
        return (None, doc.trim().to_owned());
    }
    let mut parts: Vec<String> = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    for (line, gone) in lines.iter().copied().zip(&taken) {
        if *gone {
            if !run.is_empty() {
                parts.push(run.join("\n"));
                run.clear();
            }
        } else {
            run.push(line);
        }
    }
    parts.push(run.join("\n"));
    let rest = parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let body = Some(bodies.join("\n")).filter(|body| !body.is_empty());
    (body, rest)
}

/// The section's text, or `None` when the doc has no such section.
fn section_body(doc: &str, name: &str) -> Result<Option<(String, String)>, CoreError> {
    Ok(find_section(doc, name)?.map(|(lines, s)| (s.heading.clone(), body_of(&lines, &s))))
}

/// `doc` with `name`'s text replaced, or the section added at the end.
fn with_section(doc: &str, name: &str, body: &str) -> Result<String, CoreError> {
    let body = body.trim();
    let Some((lines, section)) = find_section(doc, name)? else {
        let added = format!("## {}\n\n{body}", name.trim());
        return Ok(if doc.trim().is_empty() {
            added.trim().to_owned()
        } else {
            format!("{}\n\n{}", doc.trim(), added.trim())
        });
    };
    let head = lines.get(..=section.line).unwrap_or_default().join("\n");
    let tail: Vec<&str> = lines
        .get(section.end..)
        .unwrap_or_default()
        .iter()
        .copied()
        .skip_while(|line| line.trim().is_empty())
        .collect();
    let mut out = head;
    if !body.is_empty() {
        out.push_str("\n\n");
        out.push_str(body);
    }
    if !tail.is_empty() {
        out.push_str("\n\n");
        out.push_str(&tail.join("\n"));
    }
    Ok(out.trim().to_owned())
}

/// `text` with the only `old` in it replaced by `new`.
fn replace_once(text: &str, old: &str, new: &str, place: &str) -> Result<String, CoreError> {
    if old.is_empty() {
        return Err(CoreError::invalid("oldText can't be empty."));
    }
    match text.matches(old).count() {
        1 => Ok(text.replacen(old, new, 1)),
        0 => Err(CoreError::invalid(format!(
            "oldText was not found in {place}."
        ))),
        n => Err(CoreError::invalid(format!(
            "oldText appears {n} times in {place}; include more of the text around it."
        ))),
    }
}

/// Headings whose text differs between two versions of the whole text, in doc order.
pub(crate) fn changed_sections(before: &str, after: &str) -> Vec<String> {
    let (old, new) = (Docs::split(before), Docs::split(after));
    let bodies = |docs: &Docs, key: Option<&str>| -> Vec<(String, String)> {
        let doc = docs.get(key).unwrap_or("");
        let (lines, all) = sections(doc);
        all.iter()
            .map(|s| (s.heading.clone(), body_of(&lines, s)))
            .collect()
    };
    let mut keys: Vec<Option<&str>> = new.keys().collect();
    keys.extend(old.keys().filter(|key| new.get(*key).is_none()));
    let mut changed: Vec<String> = Vec::new();
    for key in keys {
        let (was, now) = (bodies(&old, key), bodies(&new, key));
        let names = now
            .iter()
            .chain(was.iter().filter(|(h, _)| !now.iter().any(|(n, _)| n == h)));
        for (name, _) in names {
            let find = |list: &[(String, String)]| {
                list.iter().find(|(h, _)| h == name).map(|(_, b)| b.clone())
            };
            if find(&was) != find(&now) && !changed.contains(name) {
                changed.push(name.clone());
            }
        }
    }
    changed
}

/// Where a proposal lands: the doc and section, and what's there now.
struct Target {
    doc: Option<String>,
    section: Option<String>,
    before: Option<String>,
    after: String,
}

/// Which doc an edit lands in: the one named, else the only one with the
/// section or text. `linked` are the stream's issue references, whose docs
/// may not be written yet.
fn choose_doc(
    docs: &Docs,
    linked: &[String],
    doc: Option<&str>,
    section: Option<&str>,
    edit: &ContextEdit,
) -> Result<Option<String>, CoreError> {
    if let Some(key) = doc {
        if docs.get(Some(key)).is_none() && !linked.iter().any(|k| k == key) {
            let mut names: Vec<&str> = docs.keys().flatten().collect();
            for key in linked {
                if !names.contains(&key.as_str()) {
                    names.push(key);
                }
            }
            names.insert(0, "the stream's own (omit doc)");
            return Err(CoreError::invalid(format!(
                "No doc for {key}. Docs: {}.",
                names.join(", ")
            )));
        }
        return Ok(Some(key.to_owned()));
    }
    let with: Vec<Option<&str>> = match (section, edit) {
        (Some(name), _) => {
            let mut with = Vec::new();
            for key in docs.keys() {
                if section_body(docs.get(key).unwrap_or(""), name)?.is_some() {
                    with.push(key);
                }
            }
            with
        }
        (None, ContextEdit::ReplaceText { old_text, .. }) => docs
            .keys()
            .filter(|key| {
                docs.get(*key)
                    .is_some_and(|d| d.contains(old_text.as_str()))
            })
            .collect(),
        (None, ContextEdit::Replace { .. }) => {
            return Err(CoreError::invalid(
                "Name the section to replace, such as Approach.",
            ));
        }
    };
    match (with.as_slice(), section, edit) {
        ([only], _, _) => Ok(only.map(ToOwned::to_owned)),
        // A new section goes where the interface shows the stream's doc:
        // the first issue's, once there is one.
        ([], Some(_), ContextEdit::Replace { .. }) => {
            Ok(docs.keys().flatten().next().map(ToOwned::to_owned))
        }
        ([], Some(name), ContextEdit::ReplaceText { .. }) => Err(CoreError::invalid(format!(
            "No section named \"{name}\". Sections: {}.",
            all_headings(docs).join(", ")
        ))),
        ([], None, _) => Err(CoreError::invalid("oldText was not found in the doc.")),
        (_, Some(name), _) => Err(CoreError::invalid(format!(
            "Several docs have a section named \"{name}\"; name one with doc: {}.",
            with.iter()
                .map(|k| k.unwrap_or("omit doc for the stream's own"))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        (_, None, _) => Err(CoreError::invalid(
            "oldText appears in several docs; name the doc or section.",
        )),
    }
}

/// Works out an agent's edit against the current text.
fn plan(
    markdown: &str,
    linked: &[String],
    doc: Option<&str>,
    section: Option<&str>,
    edit: &ContextEdit,
) -> Result<Target, CoreError> {
    let docs = Docs::split(markdown);
    let section = section.map(str::trim).filter(|s| !s.is_empty());
    let key = choose_doc(&docs, linked, doc, section, edit)?;
    let text = docs.get(key.as_deref()).unwrap_or("");
    let place = key
        .as_deref()
        .map_or_else(|| "the doc".to_owned(), |k| format!("{k}'s doc"));
    match (section, edit) {
        (Some(name), ContextEdit::Replace { body }) => {
            let current = section_body(text, name)?;
            Ok(Target {
                doc: key,
                section: Some(
                    current
                        .as_ref()
                        .map_or_else(|| name.to_owned(), |(h, _)| h.clone()),
                ),
                before: current.map(|(_, body)| body),
                after: body.trim().to_owned(),
            })
        }
        (Some(name), ContextEdit::ReplaceText { old_text, new_text }) => {
            let Some((heading, current)) = section_body(text, name)? else {
                return Err(CoreError::invalid(format!(
                    "No section named \"{name}\" in {place}. Sections: {}.",
                    all_headings(&docs).join(", ")
                )));
            };
            let after = replace_once(&current, old_text, new_text, &heading)?;
            Ok(Target {
                doc: key,
                section: Some(heading),
                before: Some(current),
                after: after.trim().to_owned(),
            })
        }
        (None, ContextEdit::ReplaceText { old_text, new_text }) => Ok(Target {
            after: replace_once(text, old_text, new_text, &place)?
                .trim()
                .to_owned(),
            doc: key,
            section: None,
            before: Some(text.to_owned()),
        }),
        (None, ContextEdit::Replace { .. }) => Err(CoreError::invalid(
            "Name the section to replace, such as Approach.",
        )),
    }
}

fn all_headings(docs: &Docs) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for key in docs.keys() {
        let (_, found) = sections(docs.get(key).unwrap_or(""));
        names.extend(found.into_iter().map(|s| s.heading));
    }
    if names.is_empty() {
        names.push("none yet".to_owned());
    }
    names
}

/// The heading in any of the text's docs that `name` names, as the doc spells
/// it, or an error listing the headings there are.
pub(crate) fn find_heading(markdown: &str, name: &str) -> Result<String, CoreError> {
    let docs = Docs::split(markdown);
    for key in docs.keys() {
        let (_, found) = sections(docs.get(key).unwrap_or(""));
        if let Some(section) = found.into_iter().find(|s| same_heading(&s.heading, name)) {
            return Ok(section.heading);
        }
    }
    Err(CoreError::invalid(format!(
        "No section named \"{}\". Sections: {}.",
        name.trim(),
        all_headings(&docs).join(", ")
    )))
}

/// Roughly the text the doc shows for `markdown`: links as their text,
/// without emphasis and code marks, on one line. Quotes compare this way.
pub(crate) fn shown_text(markdown: &str) -> String {
    let mut out = String::new();
    let mut rest = markdown;
    while let Some(open) = rest.find('[') {
        out.push_str(rest.get(..open).unwrap_or(""));
        let after = rest.get(open + 1..).unwrap_or("");
        let link = after.find("](").and_then(|close| {
            let target = after.get(close + 2..)?;
            Some((close, close + 2 + target.find(')')? + 1))
        });
        if let Some((close, end)) = link {
            out.push_str(after.get(..close).unwrap_or(""));
            rest = after.get(end..).unwrap_or("");
        } else {
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    let plain: String = out
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '~'))
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The longest quote an inline comment keeps, in characters.
const MAX_QUOTE: usize = 1_000;

/// Checks an inline comment's quote is in the section named, or anywhere in
/// the doc without one. Returns the heading as the doc spells it, and the
/// quote on one line.
pub(crate) fn find_quote(
    markdown: &str,
    section: Option<&str>,
    quote: &str,
) -> Result<(Option<String>, String), CoreError> {
    let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    if quote.is_empty() {
        return Err(CoreError::invalid("Quote some text, or leave quote out."));
    }
    if quote.chars().count() > MAX_QUOTE {
        return Err(CoreError::invalid(format!(
            "A quote can be at most {MAX_QUOTE} characters."
        )));
    }
    let wanted = shown_text(&quote);
    let Some(name) = section else {
        return if shown_text(markdown).contains(&wanted) {
            Ok((None, quote))
        } else {
            Err(CoreError::invalid(format!("\"{quote}\" isn't in the doc.")))
        };
    };
    let heading = find_heading(markdown, name)?;
    let docs = Docs::split(markdown);
    // Every section of that name counts, heading line included: a heading's
    // own text is in its section.
    for key in docs.keys() {
        let (lines, found) = sections(docs.get(key).unwrap_or(""));
        for section in found.iter().filter(|s| same_heading(&s.heading, &heading)) {
            let text = format!("{} {}", section.heading, body_of(&lines, section));
            if shown_text(&text).contains(&wanted) {
                return Ok((Some(heading), quote));
            }
        }
    }
    Err(CoreError::invalid(format!(
        "\"{quote}\" isn't in {heading}."
    )))
}

/// `doc` without the section `name`.
fn without_section(doc: &str, name: &str) -> Result<String, CoreError> {
    let Some((lines, section)) = find_section(doc, name)? else {
        return Ok(doc.to_owned());
    };
    let kept: Vec<&str> = lines
        .get(..section.line)
        .unwrap_or_default()
        .iter()
        .chain(lines.get(section.end..).unwrap_or_default())
        .copied()
        .collect();
    Ok(kept.join("\n").trim().to_owned())
}

/// One change to a doc's section, or to the whole doc when `section` is `None`.
/// `None` text means the section isn't there.
struct Swap<'a> {
    doc: Option<&'a str>,
    section: Option<&'a str>,
    from: Option<&'a str>,
    to: Option<&'a str>,
}

/// The whole text with `swap` made, or `None` when the place no longer reads `swap.from`.
fn apply(markdown: &str, swap: &Swap<'_>) -> Result<Option<String>, CoreError> {
    let mut docs = Docs::split(markdown);
    let text = docs.get(swap.doc).unwrap_or("").to_owned();
    let next = if let Some(name) = swap.section {
        let current = section_body(&text, name)?.map(|(_, body)| body);
        if current.as_deref() != swap.from {
            return Ok(None);
        }
        match swap.to {
            Some(body) => with_section(&text, name, body)?,
            None => without_section(&text, name)?,
        }
    } else {
        if Some(text.as_str()) != swap.from {
            return Ok(None);
        }
        swap.to.unwrap_or_default().to_owned()
    };
    docs.set(swap.doc, next);
    Ok(Some(docs.join()))
}

// ---- storage ---------------------------------------------------------------

pub(crate) fn revision(conn: &Connection, stream_id: StreamId) -> Result<u32, CoreError> {
    conn.query_row(
        "SELECT context_revision FROM streams WHERE id = ?1",
        [stream_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("stream", &stream_id))
}

fn conflict(current: u32) -> CoreError {
    CoreError::Conflict {
        message: format!(
            "The context changed while you were editing (now version {current}). Your text is kept; review the newer version and save again."
        ),
        stream_id: None,
        repository_id: None,
    }
}

/// Records `markdown` as the stream's new text and version, if it differs.
/// Returns the stream's revision afterward.
pub(crate) fn write(
    tx: &Transaction<'_>,
    action_id: ActionId,
    stream_id: StreamId,
    markdown: &str,
    author: &Authorship<'_>,
    now: Timestamp,
) -> Result<(u32, Option<Vec<String>>), CoreError> {
    let (previous, current): (String, u32) = tx.query_row(
        "SELECT intent, context_revision FROM streams WHERE id = ?1",
        [stream_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let markdown = markdown.trim();
    if markdown == previous && author.restored_from.is_none() {
        return Ok((current, None));
    }
    let sections = changed_sections(&previous, markdown);
    let revision = current + 1;
    let _updated = tx.execute(
        "UPDATE streams SET intent = ?2, context_revision = ?3, updated_at = ?4 WHERE id = ?1",
        params![stream_id, markdown, revision, now],
    )?;
    let _inserted = tx.execute(
        "INSERT INTO context_versions (stream_id, revision, markdown, actor, session_id,
             proposal_id, action_id, action, sections, reason, restored_from, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            stream_id,
            revision,
            markdown,
            author.actor,
            author.session_id,
            author.proposal_id,
            action_id,
            author.action,
            serde_json::to_string(&sections)?,
            author.reason.trim(),
            author.restored_from,
            now
        ],
    )?;
    Ok((revision, Some(sections)))
}

/// Records a new stream's starting text as its first version.
pub(crate) fn seed(
    tx: &Transaction<'_>,
    action_id: ActionId,
    stream: &crate::domain::Stream,
    actor: Actor,
) -> Result<(), CoreError> {
    if stream.intent.trim().is_empty() {
        return Ok(());
    }
    // The stream was inserted with its text; write it as a change from nothing.
    let _cleared = tx.execute("UPDATE streams SET intent = '' WHERE id = ?1", [stream.id])?;
    let author = Authorship::of(actor, "create_stream", "");
    let _written = write(
        tx,
        action_id,
        stream.id,
        &stream.intent,
        &author,
        stream.updated_at,
    )?;
    Ok(())
}

const PROPOSAL_COLUMNS: &str = "id, stream_id, session_id, doc, section, before, after, reason, base_revision, revision, batch, status, created_at";

fn proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextProposal> {
    Ok(ContextProposal {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        session_id: row.get(2)?,
        doc: row.get(3)?,
        section: row.get(4)?,
        before: row.get(5)?,
        after: row.get(6)?,
        reason: row.get(7)?,
        base_revision: row.get(8)?,
        revision: row.get(9)?,
        batch: row.get(10)?,
        status: row.get(11)?,
        created_at: row.get(12)?,
    })
}

pub(crate) fn state(conn: &Connection, stream_id: StreamId) -> Result<ContextState, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {PROPOSAL_COLUMNS} FROM context_proposals
         WHERE stream_id = ?1 AND status = 'pending' ORDER BY created_at, rowid"
    ))?;
    let proposals = statement
        .query_map([stream_id], proposal_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ContextState {
        revision: revision(conn, stream_id)?,
        proposals,
    })
}

pub(crate) fn history(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<ContextVersion>, CoreError> {
    let _stream = db::require_stream(conn, stream_id)?;
    let mut statement = conn.prepare(
        "SELECT v.revision, v.markdown, v.actor, v.session_id, v.proposal_id, v.action,
             v.sections, v.reason, v.restored_from, v.created_at, p.status
         FROM context_versions v LEFT JOIN context_proposals p ON p.id = v.proposal_id
         WHERE v.stream_id = ?1 ORDER BY v.revision DESC LIMIT ?2",
    )?;
    Ok(statement
        .query_map(params![stream_id, MAX_VERSIONS], |row| {
            Ok(ContextVersion {
                revision: row.get(0)?,
                markdown: row.get(1)?,
                actor: row.get(2)?,
                session_id: row.get(3)?,
                review: row.get(10)?,
                proposal_id: row.get(4)?,
                action: row.get(5)?,
                sections: db::json_column(row, 6)?,
                reason: row.get(7)?,
                restored_from: row.get(8)?,
                created_at: row.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn require_proposal(tx: &Connection, id: ContextProposalId) -> Result<ContextProposal, CoreError> {
    tx.query_row(
        &format!("SELECT {PROPOSAL_COLUMNS} FROM context_proposals WHERE id = ?1"),
        [id],
        proposal_from_row,
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("context edit", &id))
}

/// The agent's current turn, so one turn's edits are undone together.
fn turn_batch(tx: &Connection, session_id: SessionId) -> Result<String, CoreError> {
    let turn: String = tx
        .query_row(
            "SELECT turn_id FROM session_turns WHERE session_id = ?1
             ORDER BY started_at DESC, rowid DESC LIMIT 1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default();
    Ok(format!("{session_id}:{turn}"))
}

fn insert_proposal(tx: &Connection, proposal: &ContextProposal) -> Result<(), CoreError> {
    let _inserted = tx.execute(
        &format!(
            "INSERT INTO context_proposals ({PROPOSAL_COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
        ),
        params![
            proposal.id,
            proposal.stream_id,
            proposal.session_id,
            proposal.doc,
            proposal.section,
            proposal.before,
            proposal.after,
            proposal.reason,
            proposal.base_revision,
            proposal.revision,
            proposal.batch,
            proposal.status,
            proposal.created_at
        ],
    )?;
    Ok(())
}

/// A short name for what a proposal changes.
fn place(proposal: &ContextProposal) -> String {
    proposal
        .section
        .clone()
        .unwrap_or_else(|| "the doc".to_owned())
}

// ---- actions ---------------------------------------------------------------

impl Core {
    pub fn context_history(&self, stream_id: StreamId) -> Result<Vec<ContextVersion>, CoreError> {
        history(&*self.lock()?, stream_id)
    }

    /// The doc's current text, revision, and the docs and sections an agent can name.
    pub(crate) fn read_context(&self, stream_id: StreamId) -> Result<serde_json::Value, CoreError> {
        let conn = self.lock()?;
        let stream = db::require_stream(&conn, stream_id)?;
        let state = state(&conn, stream_id)?;
        let docs = Docs::split(&stream.intent);
        let docs: Vec<serde_json::Value> = docs
            .keys()
            .map(|key| {
                let (_, found) = sections(docs.get(key).unwrap_or(""));
                serde_json::json!({
                    "doc": key,
                    "sections": found.into_iter().map(|s| s.heading).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision": state.revision,
            "markdown": stream.intent,
            "docs": docs,
            "unreviewedEdits": state.proposals,
        }))
    }

    pub(crate) fn edit_context(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        base_revision: u32,
        markdown: &str,
        reason: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let current = revision(tx, stream_id)?;
            if current != base_revision {
                return Err(conflict(current));
            }
            let author = Authorship::of(actor, "edit_context", reason);
            let (revision, sections) = write(tx, id, stream_id, markdown, &author, now)?;
            if let Some(sections) = sections {
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::ContextEdited {
                            revision,
                            sections,
                            reason: reason.trim().to_owned(),
                            session_id: None,
                            restored_from: None,
                        },
                    ),
                )?;
            }
            Ok(ActionOutcome::ContextChanged {
                stream: db::require_stream(tx, stream_id)?,
                revision,
            })
        })
    }

    pub(crate) fn agent_edit_context(
        &self,
        id: ActionId,
        session_id: SessionId,
        target: (StreamId, u32),
        location: (Option<&str>, Option<&str>),
        edit: &ContextEdit,
        reason: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let (stream_id, base_revision) = target;
        let (doc, section) = location;
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let current = revision(tx, stream_id)?;
            if current != base_revision {
                return Err(conflict(current));
            }
            let linked: Vec<String> = db::links_for_stream(tx, stream_id)?
                .iter()
                .map(|link| link.source.reference())
                .collect();
            let target = plan(&stream.intent, &linked, doc, section, edit)?;
            if target.before.as_deref() == Some(target.after.as_str()) {
                return Err(CoreError::invalid("The edit changes nothing."));
            }
            let next = apply(
                &stream.intent,
                &Swap {
                    doc: target.doc.as_deref(),
                    section: target.section.as_deref(),
                    from: target.before.as_deref(),
                    to: Some(&target.after),
                },
            )?
            .ok_or_else(|| CoreError::invalid("The doc changed while editing; read it again."))?;
            let proposal_id = ContextProposalId::generate();
            let author = Authorship {
                proposal_id: Some(proposal_id),
                ..Authorship::of(Actor::Agent { session_id }, "agent_edit_context", reason)
            };
            let (revision, _sections) = write(tx, id, stream_id, &next, &author, now)?;
            let proposal = ContextProposal {
                id: proposal_id,
                stream_id,
                session_id,
                doc: target.doc,
                section: target.section,
                before: target.before,
                after: target.after,
                reason: reason.trim().to_owned(),
                base_revision,
                revision,
                batch: turn_batch(tx, session_id)?,
                status: ProposalStatus::Pending,
                created_at: now,
            };
            insert_proposal(tx, &proposal)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::AgentContextEdited {
                        proposal_id: proposal.id,
                        session_id,
                        section: place(&proposal),
                        reason: proposal.reason.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::AgentContextEdited {
                stream: db::require_stream(tx, stream_id)?,
                proposal: Box::new(proposal),
                revision,
            })
        })
    }

    /// Accept agents' edits, which leaves the text as it is, or undo them:
    /// newest first, back to what each replaced, as one version. Undo is
    /// refused when someone changed a section since the agent wrote it.
    pub(crate) fn decide_context_edits(
        &self,
        id: ActionId,
        stream_id: StreamId,
        proposal_ids: &[ContextProposalId],
        accept: bool,
    ) -> Result<ActionOutcome, CoreError> {
        if proposal_ids.is_empty() {
            return Err(CoreError::invalid("Choose an edit."));
        }
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let mut edits = Vec::new();
            for proposal_id in proposal_ids {
                let proposal = require_proposal(tx, *proposal_id)?;
                if proposal.stream_id != stream_id {
                    return Err(CoreError::invalid("That edit is for another stream."));
                }
                if proposal.status != ProposalStatus::Pending {
                    return Err(CoreError::invalid(format!(
                        "The edit to {} was already {}.",
                        place(&proposal),
                        if proposal.status == ProposalStatus::Accepted { "accepted" } else { "undone" }
                    )));
                }
                edits.push(proposal);
            }
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.revision));
            let mut sections: Vec<String> = Vec::new();
            for edit in &edits {
                let name = place(edit);
                if !sections.contains(&name) {
                    sections.push(name);
                }
            }
            if !accept {
                let mut text: String = tx.query_row(
                    "SELECT intent FROM streams WHERE id = ?1",
                    [stream_id],
                    |row| row.get(0),
                )?;
                for edit in &edits {
                    text = apply(
                        &text,
                        &Swap {
                            doc: edit.doc.as_deref(),
                            section: edit.section.as_deref(),
                            from: Some(&edit.after),
                            to: edit.before.as_deref(),
                        },
                    )?
                    .ok_or_else(|| {
                        CoreError::invalid(format!(
                            "{} changed after the AI edit, so Undo would lose that change. Edit it by hand, or accept.",
                            place(edit)
                        ))
                    })?;
                }
                let reason = format!("Undid AI edits to {}", sections.join(", "));
                let author = Authorship {
                    actor: ActorKind::Human,
                    session_id: None,
                    proposal_id: None,
                    action: "undo_context_edits",
                    reason: &reason,
                    restored_from: None,
                };
                let _written = write(tx, id, stream_id, &text, &author, now)?;
            }
            for edit in &edits {
                let _decided = tx.execute(
                    "UPDATE context_proposals SET status = ?2, decided_at = ?3 WHERE id = ?1",
                    params![
                        edit.id,
                        if accept { ProposalStatus::Accepted } else { ProposalStatus::Rejected },
                        now
                    ],
                )?;
            }
            let revision = revision(tx, stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::ContextEditsDecided {
                        accepted: accept,
                        count: u32::try_from(edits.len()).unwrap_or(u32::MAX),
                        sections,
                        revision,
                    },
                ),
            )?;
            Ok(ActionOutcome::ContextChanged {
                stream: db::require_stream(tx, stream_id)?,
                revision,
            })
        })
    }

    pub(crate) fn restore_context_version(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        restore: u32,
        base_revision: u32,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let current = revision(tx, stream_id)?;
            if current != base_revision {
                return Err(conflict(current));
            }
            let markdown: String = tx
                .query_row(
                    "SELECT markdown FROM context_versions WHERE stream_id = ?1 AND revision = ?2",
                    params![stream_id, restore],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| CoreError::invalid(format!("There's no version {restore}.")))?;
            let reason = format!("Restored version {restore}");
            let author = Authorship {
                restored_from: Some(restore),
                ..Authorship::of(actor, "restore_context_version", &reason)
            };
            let (revision, sections) = write(tx, id, stream_id, &markdown, &author, now)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::ContextEdited {
                        revision,
                        sections: sections.unwrap_or_default(),
                        reason,
                        session_id: None,
                        restored_from: Some(restore),
                    },
                ),
            )?;
            Ok(ActionOutcome::ContextChanged {
                stream: db::require_stream(tx, stream_id)?,
                revision,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_section_out_of_a_doc() {
        let doc = "Prefers squash merges.\n\n## How they talk\nShort.\nSwears a bit.\n\n## Repos\nmergetray first.";
        let (body, rest) = take_section(doc, "how they TALK");
        assert_eq!(body.as_deref(), Some("Short.\nSwears a bit."));
        assert_eq!(rest, "Prefers squash merges.\n\n## Repos\nmergetray first.");

        // Its subsections go with it; a heading in a code block doesn't count.
        let doc = "```\n## How they talk\n```\n## How they talk\n### Typed\nTerse.\n# Next\nKept.";
        let (body, rest) = take_section(doc, "How they talk");
        assert_eq!(body.as_deref(), Some("### Typed\nTerse."));
        assert_eq!(rest, "```\n## How they talk\n```\n\n# Next\nKept.");

        // Missing or empty: nothing taken, and an empty heading still goes.
        assert_eq!(
            take_section("Just notes.", "How they talk"),
            (None, "Just notes.".to_owned())
        );
        assert_eq!(
            take_section("Notes.\n\n## How they talk\n\n", "How they talk"),
            (None, "Notes.".to_owned())
        );

        // A top-level heading stops at the next `##` instead of taking the rest.
        let doc = "# How they talk\nShort.\n\n## Repos\nmergetray first.\n\n## Merges\nSquash.";
        let (body, rest) = take_section(doc, "How they talk");
        assert_eq!(body.as_deref(), Some("Short."));
        assert_eq!(rest, "## Repos\nmergetray first.\n\n## Merges\nSquash.");

        // Every copy is lifted and merged, so none is left behind in memory.
        let doc = "## How they talk\nShort.\n\n## Repos\nmergetray.\n\n## How they talk\nSwears.\n\n## Merges\nSquash.";
        let (body, rest) = take_section(doc, "How they talk");
        assert_eq!(body.as_deref(), Some("Short.\nSwears."));
        assert_eq!(rest, "## Repos\nmergetray.\n\n## Merges\nSquash.");
    }

    #[test]
    fn splits_and_joins_issue_docs_like_the_interface() {
        let text = "Own\n\n<!-- mergetray:issue a/b#1 -->\nOne\n```\n<!-- mergetray:issue a/b#2 -->\n```\n\n<!-- mergetray:issue a/b#2 -->\nTwo";
        let docs = Docs::split(text);
        assert_eq!(docs.get(None), Some("Own"));
        assert_eq!(
            docs.get(Some("a/b#1")),
            Some("One\n```\n<!-- mergetray:issue a/b#2 -->\n```")
        );
        assert_eq!(docs.get(Some("a/b#2")), Some("Two"));
        assert_eq!(docs.join(), text);
    }

    #[test]
    fn sections_end_at_the_next_heading_at_their_level() {
        let doc = "Intro\n\n## Approach\n\nPlan\n\n### Detail\n\nMore\n\n## Acceptance ##\n\n- [ ] Done\n\n```\n# not a heading\n```";
        assert_eq!(
            section_body(doc, "approach").unwrap(),
            Some((
                "Approach".to_owned(),
                "Plan\n\n### Detail\n\nMore".to_owned()
            ))
        );
        assert_eq!(
            section_body(doc, "Acceptance").unwrap(),
            Some((
                "Acceptance".to_owned(),
                "- [ ] Done\n\n```\n# not a heading\n```".to_owned()
            ))
        );
        assert_eq!(
            with_section(doc, "Approach", "New").unwrap(),
            "Intro\n\n## Approach\n\nNew\n\n## Acceptance ##\n\n- [ ] Done\n\n```\n# not a heading\n```"
        );
        assert_eq!(
            with_section("", "Approach", "New").unwrap(),
            "## Approach\n\nNew"
        );
    }
}
