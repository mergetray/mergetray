//! Writes style changes made on a previewed page into the stream's CSS.
//!
//! The page says which rule sets a value: the stylesheet it came from, the
//! rule's selector, and what it's nested in. This finds that rule in a CSS
//! file of the worktree and changes only its declarations, so formatting,
//! comments, and everything else in the file stay as they are.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::{Action, ActionOutcome};
use crate::error::CoreError;
use crate::ids::{ActionId, StreamId};
use crate::service::Core;
use crate::stream_code::Reader;

/// A rule as the page knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StyleRule {
    /// The stylesheet: its path in the page's address, or on this Mac.
    pub sheet: String,
    /// What comes before each `{`, outermost first: `@media …`, then the selector.
    pub path: Vec<String>,
    /// Which one it is, among rules in the stylesheet with the same path.
    pub index: u32,
    /// Sides and corners that are 0 here unless this rule sets them, so a
    /// shorthand may say so; and `border-image` when nothing sets it here, so
    /// `border`, which takes it out, may be written.
    #[serde(default)]
    pub zero: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StyleChange {
    pub property: String,
    /// What to set it to, or nothing to take it out of the rule.
    pub value: Option<String>,
}

/// What's between a rule's braces, before any change and as last written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WrittenStyles {
    pub original: String,
    pub current: String,
    /// The commit the worktree was at when `original` was read. A commit
    /// since then is where putting back stops.
    #[serde(default)]
    pub head: Option<String>,
}

/// A rule after its styles were written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StyleEdit {
    /// The file, from the top of the worktree.
    pub file: String,
    /// The line the rule starts on.
    pub line: u32,
    pub styles: WrittenStyles,
    /// Properties asked for again as they were written before, though someone
    /// has changed them since, so theirs stayed. They're no longer the page's.
    #[serde(default)]
    pub skipped: Vec<String>,
}

/// What's been changed in a rule and can still be put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleEdits {
    pub rule: StyleRule,
    pub changes: Vec<StyleChange>,
    pub written: WrittenStyles,
}

/// One write from the action log.
struct Logged {
    rule: StyleRule,
    changes: Vec<StyleChange>,
    /// What the page said it had written before, when it knew.
    before: Option<WrittenStyles>,
    styles: WrittenStyles,
    /// The changes that weren't written, because someone else's stayed.
    skipped: Vec<String>,
}

enum Item {
    Declaration(Declaration),
    Rule {
        prelude: Range<usize>,
        body: Range<usize>,
    },
}

struct Declaration {
    name: String,
    value: Range<usize>,
    important: bool,
    /// Through its semicolon, when it has one.
    end: usize,
    closed: bool,
    start: usize,
}

fn text(source: &str, range: &Range<usize>) -> String {
    source.get(range.clone()).unwrap_or_default().to_owned()
}

/// Where the piece of CSS starting at `at` ends: a comment, a string, an
/// escape, everything in a pair of brackets, or one character.
fn after(source: &str, at: usize) -> usize {
    let rest = source.get(at..).unwrap_or_default();
    let mut letters = rest.char_indices();
    let Some((_, first)) = letters.next() else {
        return source.len();
    };
    match first {
        '/' if rest.starts_with("/*") => rest
            .get(2..)
            .and_then(|inside| inside.find("*/"))
            .map_or(source.len(), |end| at + 2 + end + 2),
        '"' | '\'' => {
            let mut escaped = false;
            for (position, letter) in letters {
                if escaped {
                    escaped = false;
                } else if letter == '\\' {
                    escaped = true;
                } else if letter == first {
                    return at + position + 1;
                }
            }
            source.len()
        }
        '\\' => letters.next().map_or(source.len(), |(position, letter)| {
            at + position + letter.len_utf8()
        }),
        '(' | '[' => {
            let close = if first == '(' { ')' } else { ']' };
            let mut cursor = at + 1;
            while let Some(letter) = source.get(cursor..).and_then(|rest| rest.chars().next()) {
                if letter == close {
                    return cursor + 1;
                }
                cursor = after(source, cursor);
            }
            source.len()
        }
        _ => at + first.len_utf8(),
    }
}

/// The words of `value`, split on space outside brackets and strings, so
/// `rgb(0, 0, 0)` is one.
fn words(value: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cursor = 0;
    let mut start = 0;
    while cursor <= value.len() {
        let letter = letter_at(value, cursor);
        if letter.is_none_or(char::is_whitespace) {
            if start < cursor {
                words.push(value.get(start..cursor)?.to_owned());
            }
            start = cursor + letter.map_or(1, char::len_utf8);
            cursor = start;
        } else {
            cursor = after(value, cursor);
        }
    }
    Some(words)
}

fn letter_at(source: &str, at: usize) -> Option<char> {
    source.get(at..)?.chars().next()
}

/// `range` without the space and comments around it.
fn trimmed(source: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start;
    let mut end = range.start;
    let mut cursor = range.start;
    let mut begun = false;
    while cursor < range.end {
        let next = after(source, cursor);
        let blank = letter_at(source, cursor).is_none_or(char::is_whitespace)
            || source
                .get(cursor..)
                .is_some_and(|rest| rest.starts_with("/*"));
        if !blank {
            if !begun {
                start = cursor;
                begun = true;
            }
            end = next;
        }
        cursor = next;
    }
    start..end.max(start)
}

/// The end of a block whose contents start at `at`: where its `}` is.
fn block_end(source: &str, at: usize, limit: usize) -> usize {
    let mut depth = 0_u32;
    let mut cursor = at;
    while cursor < limit {
        match letter_at(source, cursor) {
            Some('{') => depth += 1,
            Some('}') if depth == 0 => return cursor,
            Some('}') => depth -= 1,
            _ => {}
        }
        cursor = after(source, cursor);
    }
    limit
}

/// The declarations and rules directly in `range`.
fn items(source: &str, range: Range<usize>) -> Vec<Item> {
    let mut found = Vec::new();
    let mut start = range.start;
    let mut cursor = range.start;
    while cursor <= range.end {
        let letter = if cursor == range.end {
            None
        } else {
            letter_at(source, cursor)
        };
        match letter {
            Some('{') => {
                let end = block_end(source, cursor + 1, range.end);
                found.push(Item::Rule {
                    prelude: trimmed(source, start..cursor),
                    body: cursor + 1..end,
                });
                cursor = end + 1;
                start = cursor;
            }
            Some(';' | '}') | None => {
                if let Some(declaration) = declaration(source, start..cursor, letter == Some(';')) {
                    found.push(Item::Declaration(declaration));
                }
                cursor += 1;
                start = cursor;
            }
            Some(_) => cursor = after(source, cursor),
        }
    }
    found
}

fn declaration(source: &str, range: Range<usize>, closed: bool) -> Option<Declaration> {
    let whole = trimmed(source, range.clone());
    let written = source.get(whole.clone())?;
    if written.starts_with('@') {
        return None;
    }
    let colon = whole.start + written.find(':')?;
    let name = text(source, &trimmed(source, whole.start..colon));
    let mut value = trimmed(source, colon + 1..whole.end);
    let mut important = false;
    let said = source.get(value.clone())?;
    if let Some(mark) = said.rfind('!')
        && said
            .get(mark + 1..)
            .is_some_and(|word| word.trim().eq_ignore_ascii_case("important"))
    {
        value = trimmed(source, value.start..value.start + mark);
        important = true;
    }
    Some(Declaration {
        name: if name.starts_with("--") {
            name
        } else {
            name.to_ascii_lowercase()
        },
        value,
        important,
        end: if closed { range.end + 1 } else { whole.end },
        closed,
        start: whole.start,
    })
}

/// A selector or at-rule without the differences between how a file writes it
/// and how a browser reads it back. `canvas/helper.js` does the same.
fn plain(prelude: &str) -> String {
    let mut bare = String::new();
    let mut cursor = 0;
    while cursor < prelude.len() {
        let next = after(prelude, cursor);
        let comment = prelude
            .get(cursor..)
            .is_some_and(|rest| rest.starts_with("/*"));
        if comment {
            bare.push(' ');
            cursor = next;
        } else if let Some(letter) = letter_at(prelude, cursor) {
            // Brackets may hold spaces and quotes too, so go in letter by letter.
            bare.push(letter);
            cursor += letter.len_utf8();
        }
    }
    let mut result = String::new();
    let mut space = false;
    for letter in bare.trim().chars() {
        if letter == '"' || letter == '\'' {
            continue;
        }
        if letter.is_whitespace() {
            space = true;
            continue;
        }
        let tight = |letter: char| ",>+~():[]=<".contains(letter);
        if space && !tight(letter) && !result.chars().next_back().is_none_or(tight) {
            result.push(' ');
        }
        space = false;
        if letter == ':' && result.ends_with(':') {
            continue;
        }
        result.push(letter);
    }
    result
        .strip_prefix("& ")
        .map(ToOwned::to_owned)
        .unwrap_or(result)
}

/// The start and contents of a rule in `source`.
fn find(source: &str, rule: &StyleRule) -> Option<(usize, Range<usize>)> {
    let path: Vec<String> = rule.path.iter().map(|each| plain(each)).collect();
    let mut left = rule.index;
    find_in(source, 0..source.len(), &path, &mut left)
}

fn find_in(
    source: &str,
    range: Range<usize>,
    path: &[String],
    left: &mut u32,
) -> Option<(usize, Range<usize>)> {
    let (first, inner) = path.split_first()?;
    for item in items(source, range) {
        let Item::Rule { prelude, body } = item else {
            continue;
        };
        if plain(source.get(prelude.clone()).unwrap_or_default()) != *first {
            continue;
        }
        if !inner.is_empty() {
            if let Some(found) = find_in(source, body, inner, left) {
                return Some(found);
            }
        } else if *left == 0 {
            return Some((prelude.start, body));
        } else {
            *left -= 1;
        }
    }
    None
}

/// A shorthand whose parts this can change one at a time.
struct Family {
    name: &'static str,
    /// Top, right, bottom, left (or the corners, from the top left); or a pair.
    parts: &'static [&'static str],
}

const FAMILIES: &[Family] = &[
    Family {
        name: "margin",
        parts: &["margin-top", "margin-right", "margin-bottom", "margin-left"],
    },
    Family {
        name: "padding",
        parts: &[
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ],
    },
    Family {
        name: "inset",
        parts: &["top", "right", "bottom", "left"],
    },
    Family {
        name: "border-radius",
        parts: &[
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ],
    },
    Family {
        name: "border-width",
        parts: &[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ],
    },
    Family {
        name: "border-style",
        parts: &[
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ],
    },
    Family {
        name: "border-color",
        parts: &[
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
    },
    Family {
        name: "gap",
        parts: &["row-gap", "column-gap"],
    },
    Family {
        name: "overflow",
        parts: &["overflow-x", "overflow-y"],
    },
];

impl Family {
    /// The shorthand `name`, when it sets `property`.
    fn named(name: &str, property: &str) -> Option<&'static Self> {
        FAMILIES
            .iter()
            .find(|family| family.name == name && family.parts.contains(&property))
    }

    /// Each part's value in the shorthand `value`, when it's written plainly.
    fn split(&self, value: &str) -> Option<Vec<String>> {
        let words = words(value)?;
        // `10px / 20px` has two radii a corner, and a variable or `inherit`
        // may stand for any number of them.
        let unclear = |word: &String| {
            word.contains('/')
                || word.starts_with("var(")
                || ["inherit", "initial", "unset", "revert", "revert-layer"]
                    .contains(&word.as_str())
        };
        if words.iter().any(unclear) {
            return None;
        }
        let word = |at: usize| words.get(at).cloned();
        match (self.parts.len(), words.len()) {
            (_, 1) => Some(vec![word(0)?; self.parts.len()]),
            (2, 2) | (4, 4) => Some(words),
            (4, 2) => Some(vec![word(0)?, word(1)?, word(0)?, word(1)?]),
            (4, 3) => Some(vec![word(0)?, word(1)?, word(2)?, word(1)?]),
            _ => None,
        }
    }

    /// The shortest way to write the parts.
    fn join(parts: &[String]) -> String {
        let shown = match parts {
            [top, right, bottom, left] if left != right => vec![top, right, bottom, left],
            [top, right, bottom, _] if bottom != top => vec![top, right, bottom],
            [top, right, _, _] | [top, right] if right != top => vec![top, right],
            [first, ..] => vec![first],
            [] => vec![],
        };
        shown
            .into_iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Whether a declaration of `name` also sets `property`.
fn covers(name: &str, property: &str) -> bool {
    if name == "all" {
        return !property.starts_with("--");
    }
    if Family::named(name, property).is_some() {
        return true;
    }
    // Which sides `inline` and `block` mean depends on the page's direction
    // and writing mode, so they may set any of them.
    let logical = ["margin", "padding", "inset"].into_iter().find(|base| {
        name.strip_prefix(base)
            .is_some_and(|rest| rest.starts_with("-inline") || rest.starts_with("-block"))
    });
    if let Some(base) = logical {
        let side = if base == "inset" {
            Some(property)
        } else {
            property
                .strip_prefix(base)
                .and_then(|rest| rest.strip_prefix('-'))
        };
        return side.is_some_and(|side| ["top", "right", "bottom", "left"].contains(&side));
    }
    match name {
        "border" => property.starts_with("border-") && !property.ends_with("-radius"),
        "flex-flow" => matches!(property, "flex-direction" | "flex-wrap"),
        "font" => property == "line-height" || property.starts_with("font-"),
        "place-items" => matches!(property, "align-items" | "justify-items"),
        "place-content" => matches!(property, "align-content" | "justify-content"),
        "place-self" => matches!(property, "align-self" | "justify-self"),
        "grid-area" => matches!(
            property,
            "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end"
        ),
        "background" | "border-top" | "border-right" | "border-bottom" | "border-left"
        | "outline" | "flex" | "grid" | "text-decoration" | "transition" | "animation"
        | "list-style" | "grid-row" | "grid-column" | "mask" => property
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('-')),
        _ => false,
    }
}

fn check(change: &StyleChange) -> Result<(), CoreError> {
    let StyleChange { property, value } = change;
    let value = value.as_deref().unwrap_or("unset");
    let name = !property.is_empty()
        && property
            .bytes()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == b'-' || letter == b'_');
    let written = format!("{property}: {value};");
    let whole = matches!(
        items(&written, 0..written.len()).as_slice(),
        [Item::Declaration(one)]
            if one.closed && !one.important && text(&written, &one.value) == value && one.end == written.len()
    );
    if name && whole && !value.is_empty() && !value.contains(['\n', '\r', '{', '}']) {
        Ok(())
    } else {
        Err(CoreError::invalid(format!(
            "{property}: {value} can't be written as CSS."
        )))
    }
}

/// The declarations directly in a rule's contents.
fn declared(body: &str) -> Vec<Declaration> {
    items(body, 0..body.len())
        .into_iter()
        .filter_map(|item| match item {
            Item::Declaration(declaration) => Some(declaration),
            Item::Rule { .. } => None,
        })
        .collect()
}

/// `body`, the contents of a rule, with `changes` made.
fn apply(body: &str, changes: &[StyleChange], zero: &[String]) -> Result<String, CoreError> {
    for change in changes {
        check(change)?;
    }
    let mut body = body.to_owned();
    for StyleChange { property, value } in changes {
        let Some(value) = value else {
            body = take_out(body, property);
            continue;
        };
        let value = &short(property, value);
        let declarations = declared(&body);
        let last = winner(&declarations, property);
        if let Some(one) = last {
            let replacement = if one.name == *property {
                Some(value.clone())
            } else {
                Family::named(&one.name, property).and_then(|family| {
                    let mut parts = family.split(body.get(one.value.clone())?)?;
                    let at = family.parts.iter().position(|part| part == property)?;
                    parts.get_mut(at)?.clone_from(value);
                    Some(Family::join(&parts))
                })
            };
            if let Some(replacement) = replacement {
                body.replace_range(one.value.clone(), &replacement);
                continue;
            }
        }
        let important = if last.is_some_and(|one| one.important) {
            " !important"
        } else {
            ""
        };
        body = insert(
            &body,
            &declarations,
            &format!("{property}: {value}{important};"),
        );
    }
    for family in FAMILIES {
        body = together(body, family, changes, zero);
    }
    if zero.iter().any(|one| one == "border-image") {
        body = one_border(body, changes);
    }
    Ok(body)
}

/// A value without what it can do without: `0` for `0px`, `#FFF` for `#FFFFFF`.
fn short(property: &str, value: &str) -> String {
    if property.starts_with("--") {
        return value.to_owned();
    }
    if value == "0px" {
        return "0".to_owned();
    }
    if let Some(digits) = value.strip_prefix('#')
        && matches!(digits.len(), 6 | 8)
        && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    {
        let (first, second): (Vec<_>, Vec<_>) =
            digits.chars().enumerate().partition(|(at, _)| at % 2 == 0);
        let digits = |half: Vec<(usize, char)>| -> String {
            half.into_iter().map(|(_, digit)| digit).collect()
        };
        let (first, second) = (digits(first), digits(second));
        if first == second {
            return format!("#{first}");
        }
    }
    value.to_owned()
}

/// `body` with the parts of `family` in as few declarations as say the same,
/// when a change was to one of them.
fn together(body: String, family: &Family, changes: &[StyleChange], zero: &[String]) -> String {
    let asked = |part: &str| changes.iter().find(|change| change.property == part);
    // Taking out one side leaves the other three apart.
    let touched = FAMILIES
        .iter()
        .filter(|whole| family.parts.iter().all(|part| whole.parts.contains(part)))
        .any(|whole| whole.parts.iter().any(|part| asked(part).is_some()));
    if !touched {
        return body;
    }
    let ours = |name: &str| {
        family.parts.contains(&name)
            || FAMILIES.iter().any(|one| {
                one.name == name && one.parts.iter().all(|part| family.parts.contains(part))
            })
    };
    let declarations = declared(&body);
    let Some(first) = declarations.iter().position(|one| ours(&one.name)) else {
        return body;
    };
    let last = declarations.iter().rposition(|one| ours(&one.name));
    let between = declarations
        .get(first..=last.unwrap_or(first))
        .unwrap_or_default();
    let (mine, others): (Vec<_>, Vec<_>) = between.iter().partition(|one| ours(&one.name));
    let important = mine.iter().any(|one| one.important);
    let tied = mine
        .iter()
        .any(|one| one.important != important || line_end(&body, one.end) > one.end)
        || others
            .iter()
            .any(|one| family.parts.iter().any(|part| covers(&one.name, part)));
    if tied {
        return body;
    }
    let mut values = vec![None; family.parts.len()];
    for one in &mine {
        let value = text(&body, &one.value);
        let set = FAMILIES
            .iter()
            .find(|family| family.name == one.name)
            .map_or_else(
                || Some(vec![(one.name.as_str(), value.clone())]),
                |set| Some(set.parts.iter().copied().zip(set.split(&value)?).collect()),
            );
        let Some(set) = set else {
            return body;
        };
        for (part, value) in set {
            let at = family.parts.iter().position(|one| *one == part);
            if let Some(place) = at.and_then(|at| values.get_mut(at)) {
                *place = Some(value);
            }
        }
    }
    // Sides nothing else sets may be said to be 0, next to two that are set.
    let fill = values.iter().flatten().count() > 1
        && family.parts.iter().zip(&values).all(|(part, value)| {
            value.is_some() || (zero.iter().any(|side| side == part) && asked(part).is_none())
        });
    if fill {
        for value in &mut values {
            *value = value.take().or_else(|| Some("0".to_owned()));
        }
    }
    let whole: Option<Vec<String>> = values.into_iter().collect();
    let Some(whole) = whole else {
        return body;
    };
    let joined = Family::join(&whole);
    if mine.len() < 2 || family.split(&joined).as_ref() != Some(&whole) {
        return body;
    }
    let mark = if important { " !important" } else { "" };
    merge(&body, &mine, &format!("{}: {joined}{mark};", family.name))
}

/// `body` with `line` where the first of `declarations` is, instead of them all.
fn merge(body: &str, declarations: &[&Declaration], line: &str) -> String {
    let mut body = body.to_owned();
    let Some((first, rest)) = declarations.split_first() else {
        return body;
    };
    for one in rest.iter().rev() {
        body = cut(&body, one);
    }
    body.replace_range(first.start..first.end, line);
    body
}

/// `body` with a border's width, style, and color as one `border`, when all
/// sides are alike and a change was to one of them. Only for an element with
/// no `border-image`, which `border` takes out.
fn one_border(body: String, changes: &[StyleChange]) -> String {
    const PARTS: [&str; 3] = ["border-width", "border-style", "border-color"];
    let asked = |name: &str| changes.iter().any(|change| covers(name, &change.property));
    if !PARTS.iter().any(|name| asked(name)) {
        return body;
    }
    let declarations = declared(&body);
    let borders: Vec<_> = declarations
        .iter()
        .filter(|one| one.name.starts_with("border") && !one.name.ends_with("-radius"))
        .collect();
    let plain = |one: &&Declaration| !one.important && line_end(&body, one.end) == one.end;
    if borders.len() != PARTS.len() || !borders.iter().all(plain) {
        return body;
    }
    let values: Option<Vec<String>> = PARTS
        .iter()
        .map(|name| {
            let one = borders.iter().find(|one| one.name == *name)?;
            let sides = FAMILIES
                .iter()
                .find(|family| family.name == *name)?
                .split(&text(&body, &one.value))?;
            let first = sides.first()?.clone();
            sides.iter().all(|side| *side == first).then_some(first)
        })
        .collect();
    let Some(values) = values else {
        return body;
    };
    merge(&body, &borders, &format!("border: {};", values.join(" ")))
}

/// `body`, the contents of a rule, without a value for `property`.
fn take_out(mut body: String, property: &str) -> String {
    loop {
        let declarations = declared(&body);
        let Some(one) = declarations
            .iter()
            .rfind(|one| one.name == property || covers(&one.name, property))
        else {
            return body;
        };
        if one.name == property {
            body = cut(&body, one);
            continue;
        }
        let important = if one.important { " !important" } else { "" };
        let rest = Family::named(&one.name, property)
            .and_then(|family| Some((family, family.split(&text(&body, &one.value))?)));
        let Some((family, values)) = rest else {
            // It's set together with other values that have to stay.
            return insert(
                &body,
                &declarations,
                &format!("{property}: unset{important};"),
            );
        };
        // The shorthand's other parts, each on its own.
        let lead = body.get(..one.start).unwrap_or_default();
        let gap = match lead.rfind('\n') {
            Some(at) if lead.get(at..).is_some_and(|lead| lead.trim().is_empty()) => {
                lead.get(at..).unwrap_or(" ").to_owned()
            }
            _ => " ".to_owned(),
        };
        let parts: Vec<String> = family
            .parts
            .iter()
            .zip(values)
            .filter(|(part, _)| **part != property)
            .map(|(part, value)| format!("{part}: {value}{important};"))
            .collect();
        let whole = one.start..one.end;
        body.replace_range(whole, &parts.join(&gap));
    }
}

/// `body` without one of its declarations, the space before it, and a comment
/// after it on its line.
fn cut(body: &str, one: &Declaration) -> String {
    let lead = body.get(..one.start).unwrap_or_default().trim_end().len();
    let mut body = body.to_owned();
    body.replace_range(lead..line_end(&body, one.end), "");
    body
}

/// The declaration that decides `property`: the last `!important` one that sets
/// it, or else the last one.
fn winner<'a>(declarations: &'a [Declaration], property: &str) -> Option<&'a Declaration> {
    let setting = |one: &&Declaration| one.name == *property || covers(&one.name, property);
    declarations
        .iter()
        .filter(setting)
        .rfind(|one| one.important)
        .or_else(|| declarations.iter().rfind(setting))
}

/// What `body` sets `property` to, also within a shorthand. One that can't be
/// told apart is given whole, so a change anywhere in it shows.
fn set_to(body: &str, property: &str) -> Option<String> {
    let declarations = declared(body);
    let one = winner(&declarations, property)?;
    let value = text(body, &one.value);
    if one.name == property {
        return Some(value);
    }
    let part = if one.name == "border" {
        // As `one_border` writes it: width, style, color.
        let words = words(&value).unwrap_or_default();
        ["-width", "-style", "-color"]
            .iter()
            .position(|end| property.ends_with(end))
            .filter(|_| words.len() == 3)
            .and_then(|at| words.get(at).cloned())
    } else {
        Family::named(&one.name, property).and_then(|family| {
            let at = family.parts.iter().position(|part| *part == property)?;
            family.split(&value)?.get(at).cloned()
        })
    };
    Some(part.unwrap_or_else(|| format!("{}: {value}", one.name)))
}

/// The last value `body` declares for `name`, and whether it's `!important`.
fn value_of(body: &str, name: &str) -> Option<(String, bool)> {
    declared(body)
        .iter()
        .rfind(|one| one.name == name)
        .map(|one| (text(body, &one.value), one.important))
}

/// `now`, the contents of a rule, with what `written` changed put back, except
/// for values that have changed again since, or that are in `committed`, the
/// rule as a commit since `written` has it.
fn without(now: &str, written: &WrittenStyles, committed: Option<&str>) -> String {
    if now == written.current && committed.is_none() {
        return written.original.clone();
    }
    let value = value_of;
    let mut now = now.to_owned();
    for Declaration { name, .. } in declared(&written.current) {
        let ours = value(&written.current, &name);
        let before = value(&written.original, &name);
        let kept = committed.is_some_and(|committed| value(committed, &name) == ours);
        if ours == before || value(&now, &name) != ours || kept {
            continue;
        }
        let declarations = declared(&now);
        let Some(one) = declarations.iter().rfind(|one| one.name == name) else {
            continue;
        };
        let count = |body: &str| declared(body).iter().filter(|one| one.name == name).count();
        // Added to win over something else: the original is still there.
        let added = count(&written.current) > count(&written.original)
            && count(&now) == count(&written.current);
        match before {
            Some((value, important)) if !added => {
                // How it wins goes back too.
                let tail = if one.closed {
                    one.end.saturating_sub(1)
                } else {
                    one.end
                };
                let range = if important == one.important {
                    one.value.clone()
                } else {
                    one.value.start..tail
                };
                let important = if important && !one.important {
                    " !important"
                } else {
                    ""
                };
                now.replace_range(range, &format!("{value}{important}"));
            }
            _ => now = cut(&now, one),
        }
    }
    // What was taken out goes back, unless it's been set again or committed out.
    for Declaration { name, .. } in declared(&written.original) {
        let kept = committed.is_some_and(|committed| value(committed, &name).is_none());
        if value(&written.current, &name).is_some() || value(&now, &name).is_some() || kept {
            continue;
        }
        if let Some((value, important)) = value(&written.original, &name) {
            let important = if important { " !important" } else { "" };
            now = insert(
                &now,
                &declared(&now),
                &format!("{name}: {value}{important};"),
            );
        }
    }
    now
}

/// The properties `changes` ask for as `written` left them, though someone has
/// changed them in `now` since. The page asks again for everything it changed,
/// so these aren't new; the other change stays.
fn changed_since(now: &str, written: &WrittenStyles, changes: &[StyleChange]) -> Vec<String> {
    changes
        .iter()
        .filter(|change| {
            let ours = set_to(&written.current, &change.property);
            let asked = change
                .value
                .as_ref()
                .map(|value| short(&change.property, value));
            ours == asked && set_to(now, &change.property) != ours
        })
        .map(|change| change.property.clone())
        .collect()
}

/// `end`, or the end of the last comment after it on its line, which belongs to it.
fn line_end(body: &str, end: usize) -> usize {
    let mut at = end;
    let mut cursor = end;
    while let Some(letter) = letter_at(body, cursor) {
        let comment = body
            .get(cursor..)
            .is_some_and(|rest| rest.starts_with("/*"));
        if letter == '\n' || !(comment || letter.is_whitespace()) {
            break;
        }
        cursor = after(body, cursor);
        if comment {
            at = cursor;
        }
    }
    at
}

/// Adds a declaration after the rule's others, laid out as they are.
fn insert(body: &str, declarations: &[Declaration], line: &str) -> String {
    let mut body = body.to_owned();
    let Some(last) = declarations.last() else {
        if let Some(outer) = body.trim_matches([' ', '\t', '\r']).strip_prefix('\n') {
            // Nothing but other rules or comments: go before them.
            let indent: String = outer
                .chars()
                .take_while(|letter| *letter == ' ' || *letter == '\t')
                .collect();
            let indent = if outer.trim().is_empty() {
                format!("{indent}  ")
            } else {
                indent
            };
            body.insert_str(0, &format!("\n{indent}{line}"));
        } else {
            body = format!(" {line}{}", if body.is_empty() { " " } else { &body });
        }
        return body;
    };
    let before = body.get(..last.start).unwrap_or_default();
    let own_line = before
        .rfind('\n')
        .and_then(|at| before.get(at + 1..))
        .map(|lead| {
            lead.chars()
                .take_while(|letter| *letter == ' ' || *letter == '\t')
                .collect::<String>()
        });
    let at = line_end(&body, last.end);
    let added = own_line.map_or_else(|| format!(" {line}"), |indent| format!("\n{indent}{line}"));
    body.insert_str(at, &added);
    if !last.closed {
        body.insert(last.end, ';');
    }
    body
}

/// `first` with `next` over it.
fn layered(first: &[StyleChange], next: &[StyleChange]) -> Vec<StyleChange> {
    first
        .iter()
        .filter(|one| !next.iter().any(|other| other.property == one.property))
        .chain(next)
        .cloned()
        .collect()
}

/// What the writes to one rule, oldest first, changed in all. Each time the
/// page loads it starts over from what it finds, so its writes are followed
/// back to the first one, or to the rule as it was committed.
fn trail(writes: &[Logged], committed: Option<&str>) -> Option<StyleEdits> {
    let mut found: Option<StyleEdits> = None;
    // What this turn of the page started from, and the changes before it.
    let mut start = String::new();
    let mut earlier = Vec::new();
    for write in writes {
        let said = write.before.as_ref().map(|before| &before.original);
        let mut edits = StyleEdits {
            rule: write.rule.clone(),
            changes: write.changes.clone(),
            written: write.styles.clone(),
        };
        match &found {
            Some(last) if said == Some(&last.written.original) => earlier.clear(),
            Some(last) if said == Some(&start) => {
                if write.styles.original == start {
                    edits.written.original.clone_from(&last.written.original);
                }
                edits.changes = layered(&earlier, &write.changes);
            }
            Some(last) if said.is_none() && write.styles.original == last.written.current => {
                earlier.clone_from(&last.changes);
                edits.written.original.clone_from(&last.written.original);
                edits.changes = layered(&earlier, &write.changes);
            }
            _ => earlier.clear(),
        }
        edits
            .changes
            .retain(|one| !write.skipped.contains(&one.property));
        if said != Some(&start) {
            start.clone_from(&write.styles.original);
        }
        if committed == Some(write.styles.current.as_str()) {
            edits.written.original.clone_from(&write.styles.current);
            edits.changes.clear();
            earlier.clear();
        }
        found = Some(edits);
    }
    found
}

/// The commit the worktree is at, when it has one.
fn head(reader: &Reader<'_>) -> Option<String> {
    reader
        .command(&["rev-parse", "--verify", "--quiet", "HEAD"])
        .run()
        .ok()
        .map(|shown| shown.stdout.trim().to_owned())
        .filter(|head| !head.is_empty())
}

/// What's between a rule's braces in a commit.
fn rule_at(reader: &Reader<'_>, commit: &str, file: &str, rule: &StyleRule) -> Option<String> {
    let shown = reader
        .command(&["show", &format!("{commit}:{file}")])
        .run()
        .ok()?;
    let (_, body) = find(&shown.stdout, rule)?;
    Some(text(&shown.stdout, &body))
}

/// The rule as committed, when a commit since `written` changed it.
fn committed_since(
    reader: &Reader<'_>,
    file: &str,
    rule: &StyleRule,
    written: &WrittenStyles,
    head: Option<&str>,
) -> Option<String> {
    let then = written.head.as_deref()?;
    let now = head?;
    if then == now {
        return None;
    }
    let committed = rule_at(reader, now, file, rule)?;
    (rule_at(reader, then, file, rule).as_ref() != Some(&committed)).then_some(committed)
}

/// How many folders and names two paths end with in common.
fn shared_end(file: &str, sheet: &str) -> usize {
    file.rsplit('/')
        .zip(sheet.rsplit('/'))
        .take_while(|(mine, theirs)| mine == theirs)
        .count()
}

impl Core {
    /// The style changes in a stream's worktree that were made on its page and
    /// aren't committed, so they can be put back after the page or app reloads.
    ///
    /// # Errors
    ///
    /// Returns an error if the action log or the worktree can't be read.
    pub fn page_style_edits(&self, stream_id: StreamId) -> Result<Vec<StyleEdits>, CoreError> {
        let mut rules: Vec<Vec<Logged>> = Vec::new();
        for write in logged(&*self.lock()?, stream_id)? {
            let same = |other: &&mut Vec<Logged>| {
                other.first().is_some_and(|first| {
                    (&first.rule.sheet, &first.rule.path, first.rule.index)
                        == (&write.rule.sheet, &write.rule.path, write.rule.index)
                })
            };
            match rules.iter_mut().find(same) {
                Some(writes) => writes.push(write),
                None => rules.push(vec![write]),
            }
        }
        if rules.is_empty() {
            return Ok(Vec::new());
        }
        let Some(environment) = self.code_checkout(stream_id)? else {
            return Ok(Vec::new());
        };
        let root = Path::new(&environment.path).canonicalize()?;
        let reader = Reader {
            git: self.git()?,
            worktree: &root,
        };
        let head = head(&reader);
        let mut edits = Vec::new();
        for writes in rules {
            let Some(rule) = writes.last().map(|write| &write.rule) else {
                continue;
            };
            // A rule that's gone has nothing to put back.
            let Ok((file, source)) = stylesheet(&reader, &root, rule) else {
                continue;
            };
            let Some((_, body)) = find(&source, rule) else {
                continue;
            };
            let now = text(&source, &body);
            let committed = head
                .as_deref()
                .and_then(|head| rule_at(&reader, head, &file, rule));
            if committed.as_ref() == Some(&now) {
                continue;
            }
            let Some(mut found) = trail(&writes, committed.as_deref()) else {
                continue;
            };
            let since = committed_since(&reader, &file, rule, &found.written, head.as_deref());
            if without(&now, &found.written, since.as_deref()) == now {
                continue;
            }
            // What's committed as the page has it can't be put back. Nor can a
            // removal `without` leaves out: one the original lacks too, or one
            // committed since the write. A shorthand sets its longhands too.
            if let Some(committed) = &committed {
                let sets = |body: &str, property: &str| {
                    declared(body)
                        .iter()
                        .any(|one| one.name == property || covers(&one.name, property))
                };
                found.changes.retain(|change| {
                    if change.value.is_none() {
                        let original = sets(&found.written.original, &change.property);
                        let theirs = sets(committed, &change.property);
                        return original && (theirs || since.is_none());
                    }
                    let theirs = value_of(committed, &change.property);
                    theirs.is_none() || theirs != value_of(&found.written.current, &change.property)
                });
            }
            edits.push(found);
        }
        Ok(edits)
    }

    /// Changes a rule in the stream's CSS. With `written`, the changes replace
    /// the ones made then, so leaving one out puts the original back. What
    /// anyone else changed in the rule since stays.
    pub(crate) fn edit_page_styles(
        &self,
        id: ActionId,
        stream_id: StreamId,
        rule: &StyleRule,
        changes: &[StyleChange],
        written: Option<&WrittenStyles>,
    ) -> Result<ActionOutcome, CoreError> {
        // Several rules can change at once; each write waits for the last.
        let turn = Arc::clone(
            self.style_writes
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?
                .entry(stream_id)
                .or_default(),
        );
        let _turn = turn.lock().map_err(|_poisoned| CoreError::LockPoisoned)?;
        let _preparing = self.begin_preparing(stream_id)?;
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no worktree to write styles in."))?;
        let _claim = self.claim_environment(&environment, None)?;
        let root = Path::new(&environment.path).canonicalize()?;
        let reader = Reader {
            git: self.git()?,
            worktree: &root,
        };
        let (file, source) = stylesheet(&reader, &root, rule)?;
        let (start, body) = find(&source, rule)
            .ok_or_else(|| CoreError::invalid(format!("This rule isn't in {file}.")))?;
        let now = text(&source, &body);
        let head = head(&reader);
        let (original, skipped) = match written {
            Some(written) => {
                let committed = committed_since(&reader, &file, rule, written, head.as_deref());
                (
                    without(&now, written, committed.as_deref()),
                    changed_since(&now, written, changes),
                )
            }
            None => (now.clone(), Vec::new()),
        };
        let kept: Vec<StyleChange> = changes
            .iter()
            .filter(|change| !skipped.contains(&change.property))
            .cloned()
            .collect();
        let current = apply(&original, &kept, &rule.zero)?;
        if current != now {
            let mut next = source.clone();
            next.replace_range(body, &current);
            std::fs::write(root.join(&file), next)?;
        }
        let line = source
            .get(..start)
            .unwrap_or_default()
            .matches('\n')
            .count()
            .saturating_add(1);
        let edit = StyleEdit {
            file,
            line: u32::try_from(line).unwrap_or(u32::MAX),
            styles: WrittenStyles {
                original,
                current,
                head,
            },
            skipped,
        };
        self.commit(id, |_tx| {
            Ok(ActionOutcome::PageStylesEdited { stream_id, edit })
        })
    }
}

/// A stream's style writes, oldest first.
fn logged(conn: &rusqlite::Connection, stream_id: StreamId) -> Result<Vec<Logged>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT arguments_json, outcome_json FROM actions
         WHERE stream_id = ?1 AND kind = 'edit_page_styles' AND status = 'succeeded'
         ORDER BY started_at, id",
    )?;
    let rows = statement.query_map([stream_id.to_string()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut writes = Vec::new();
    for row in rows {
        let (asked, outcome) = row?;
        // One from another version that can't be read is left alone.
        let (
            Ok(Action::EditPageStyles {
                rule,
                changes,
                written,
                ..
            }),
            Ok(ActionOutcome::PageStylesEdited { edit, .. }),
        ) = (serde_json::from_str(&asked), serde_json::from_str(&outcome))
        else {
            continue;
        };
        writes.push(Logged {
            rule,
            changes,
            before: written,
            styles: edit.styles,
            skipped: edit.skipped,
        });
    }
    Ok(writes)
}

/// The worktree's file for a rule's stylesheet, and what's in it.
fn stylesheet(
    reader: &Reader<'_>,
    root: &Path,
    rule: &StyleRule,
) -> Result<(String, String), CoreError> {
    let sheet = rule.sheet.split(['?', '#']).next().unwrap_or_default();
    let name = sheet.rsplit('/').next().unwrap_or_default();
    if !Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("css"))
    {
        return Err(CoreError::invalid(format!(
            "Only plain CSS files can be written, and this style comes from {}.",
            if name.is_empty() {
                "the page itself"
            } else {
                name
            }
        )));
    }
    let known = reader.paths(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])?;
    // A dev server may say exactly which file it read.
    let on_disk = Path::new(sheet);
    let exact = on_disk
        .strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .filter(|path| known.contains(*path));
    if exact.is_none() && on_disk.is_file() {
        return Err(CoreError::invalid(format!(
            "{sheet} isn't in this stream's worktree."
        )));
    }
    let mut found: Vec<(usize, String, String)> = Vec::new();
    for file in &known {
        let shared = shared_end(file, sheet);
        if shared == 0 || exact.is_some_and(|exact| exact != file) {
            continue;
        }
        let path = root.join(file);
        // Through a link, this could write outside the worktree.
        if path.canonicalize().ok().as_ref() != Some(&path) {
            continue;
        }
        let source = std::fs::read_to_string(&path)?;
        if find(&source, rule).is_some() {
            found.push((shared, file.clone(), source));
        }
    }
    let best = found.iter().map(|(shared, ..)| *shared).max();
    let mut best: Vec<_> = found
        .into_iter()
        .filter(|(shared, ..)| Some(*shared) == best)
        .collect();
    match (best.pop(), best.is_empty()) {
        (Some((_, file, source)), true) => Ok((file, source)),
        (Some((_, one, _)), false) => Err(CoreError::invalid(format!(
            "This rule is in more than one {name}, such as {one} and {}.",
            best.first().map_or("another", |(_, file, _)| file)
        ))),
        (None, _) => Err(CoreError::invalid(format!(
            "No {name} in this worktree has this rule. It may be generated."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(path: &[&str], index: u32) -> StyleRule {
        StyleRule {
            sheet: "/style.css".to_owned(),
            path: path.iter().map(|&each| each.to_owned()).collect(),
            index,
            zero: Vec::new(),
        }
    }

    fn changed(body: &str, changes: &[(&str, &str)]) -> String {
        shortened(body, changes, &[])
    }

    fn shortened(body: &str, changes: &[(&str, &str)], zero: &[&str]) -> String {
        let zero: Vec<_> = zero.iter().map(|&side| side.to_owned()).collect();
        let changes: Vec<_> = changes
            .iter()
            .map(|&(property, value)| StyleChange {
                property: property.to_owned(),
                value: (!value.is_empty()).then(|| value.to_owned()),
            })
            .collect();
        apply(body, &changes, &zero).unwrap()
    }

    #[test]
    fn finds_rules_however_the_browser_spells_them() {
        let source = "/* .a { } */\n.a{x:1}\n@media (max-width:520px) { .a , .b::before { x: 2 } }\n.a { x: 3 }\n.c { color: red; &:hover { x: 4 } > [data-a='1 2'] { x: 5 } }\n@media (max-width: 520px) { .a, .b:before { x: 6 } }";
        let body = |path: &[&str], index| {
            find(source, &rule(path, index)).map(|(_, body)| text(source, &body).trim().to_owned())
        };
        assert_eq!(body(&[".a"], 0).as_deref(), Some("x:1"));
        assert_eq!(body(&[".a"], 1).as_deref(), Some("x: 3"));
        assert_eq!(body(&[".a"], 2), None);
        let media = ["@media (max-width: 520px)", ".a, .b::before"];
        assert_eq!(body(&media, 0).as_deref(), Some("x: 2"));
        assert_eq!(body(&media, 1).as_deref(), Some("x: 6"));
        assert_eq!(body(&[".c", "&:hover"], 0).as_deref(), Some("x: 4"));
        assert_eq!(
            body(&[".c", "> [data-a=\"1 2\"]"], 0).as_deref(),
            Some("x: 5")
        );
        assert_eq!(body(&[".d"], 0), None);
    }

    #[test]
    fn braces_in_strings_and_comments_are_not_blocks() {
        let source = ".a { content: \"}\"; /* } */ background: url(data:x;y}) } .b { x: 1 }";
        assert!(find(source, &rule(&[".b"], 0)).is_some());
    }

    #[test]
    fn changes_only_the_value_and_keeps_the_rest_as_written() {
        let body = "\n  margin: 14px 0 0;\n  color: var(--body); /* quiet */\n  font-size: clamp(17px, 1.8vw, 20px)  !important;\n";
        assert_eq!(
            changed(body, &[("color", "#3B1600"), ("font-size", "18px")]),
            "\n  margin: 14px 0 0;\n  color: #3B1600; /* quiet */\n  font-size: 18px  !important;\n"
        );
        assert_eq!(changed(body, &[]), body);
    }

    #[test]
    fn changes_the_declaration_that_wins() {
        // `!important` wins over what comes after it.
        assert_eq!(
            changed("color: red !important; color: blue;", &[("color", "green")]),
            "color: green !important; color: blue;"
        );
        assert_eq!(
            changed(
                "margin: 0 !important; margin-top: 2px;",
                &[("margin-top", "4px")]
            ),
            "margin: 4px 0 0 !important; margin-top: 2px;"
        );
        assert_eq!(
            changed(
                "margin-top: 1px !important; margin: 0;",
                &[("margin-top", "4px")]
            ),
            "margin-top: 4px !important; margin: 0;"
        );
    }

    #[test]
    fn adds_what_the_rule_does_not_set_yet_in_its_own_layout() {
        assert_eq!(
            changed(
                "\n  color: red; /* why */\n\n  &:hover { color: blue; }\n",
                &[("opacity", "0.5")]
            ),
            "\n  color: red; /* why */\n  opacity: 0.5;\n\n  &:hover { color: blue; }\n"
        );
        assert_eq!(
            changed(" color: red ", &[("top", "1px")]),
            " color: red; top: 1px; "
        );
        assert_eq!(changed("", &[("top", "1px")]), " top: 1px; ");
        assert_eq!(changed("\n", &[("top", "1px")]), "\n  top: 1px;\n");
    }

    #[test]
    fn changes_one_side_within_a_shorthand() {
        assert_eq!(
            changed("margin: 14px 0 0;", &[("margin-top", "20px")]),
            "margin: 20px 0 0;"
        );
        assert_eq!(
            changed("padding: 4px;", &[("padding-left", "calc(1px + 2px)")]),
            "padding: 4px 4px 4px calc(1px + 2px);"
        );
        assert_eq!(
            changed("gap: 24px;", &[("row-gap", "8px")]),
            "gap: 8px 24px;"
        );
        assert_eq!(
            changed(
                "padding: 4px;",
                &[("padding-top", "8px"), ("padding-bottom", "8px")]
            ),
            "padding: 8px 4px;"
        );
    }

    #[test]
    fn a_shorthand_it_cannot_split_is_overridden_after_it() {
        assert_eq!(
            changed("margin: var(--m);", &[("margin-top", "20px")]),
            "margin: var(--m); margin-top: 20px;"
        );
        assert_eq!(
            changed(
                "background-color: red; background: none !important;",
                &[("background-color", "blue")]
            ),
            "background-color: red; background: none !important; background-color: blue !important;"
        );
    }

    #[test]
    fn all_four_at_once_become_the_shorthand() {
        let corners = [
            ("border-top-left-radius", "50px"),
            ("border-top-right-radius", "50px"),
            ("border-bottom-right-radius", "50px"),
            ("border-bottom-left-radius", "50px"),
        ];
        assert_eq!(changed("top: 0;", &corners), "top: 0; border-radius: 50px;");
        assert_eq!(
            changed("border-radius: 8px;", &corners),
            "border-radius: 50px;"
        );
    }

    const PADDING: [&str; 4] = [
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
    ];

    #[test]
    fn sides_are_written_together() {
        let body = "\n  color: red;\n";
        let ends = [("padding-top", "12px"), ("padding-bottom", "12px")];
        assert_eq!(
            shortened(body, &ends, &PADDING),
            "\n  color: red;\n  padding: 12px 0;\n"
        );
        // Another rule may set the left and right, so leave them to it.
        assert_eq!(
            changed(body, &ends),
            "\n  color: red;\n  padding-top: 12px;\n  padding-bottom: 12px;\n"
        );
        assert_eq!(
            shortened(body, &[("padding-top", "12px")], &PADDING),
            "\n  color: red;\n  padding-top: 12px;\n"
        );
        // A side that was taken out isn't put in as 0.
        assert_eq!(
            shortened(
                "\n  padding: 1px 2px 3px;\n",
                &[("padding-top", "")],
                &PADDING
            ),
            "\n  padding-right: 2px;\n  padding-bottom: 3px;\n  padding-left: 2px;\n"
        );
    }

    #[test]
    fn sides_already_apart_come_together_when_one_changes() {
        let body = "\n  padding-top: 12px;\n  color: red;\n  padding-bottom: 12px;\n";
        assert_eq!(
            shortened(body, &[("padding-left", "4px")], &PADDING),
            "\n  padding: 12px 0 12px 4px;\n  color: red;\n"
        );
        assert_eq!(
            shortened(body, &[("color", "blue")], &PADDING),
            body.replace("red", "blue")
        );
        // Not when that would lose a comment or change what wins.
        let noted = "\n  padding-top: 12px; /* why */\n";
        assert_eq!(
            shortened(noted, &[("padding-bottom", "4px")], &PADDING),
            "\n  padding-top: 12px; /* why */\n  padding-bottom: 4px;\n"
        );
        let loud = "\n  padding-top: 12px !important;\n";
        assert_eq!(
            shortened(loud, &[("padding-bottom", "4px")], &PADDING),
            "\n  padding-top: 12px !important;\n  padding-bottom: 4px;\n"
        );
    }

    #[test]
    fn logical_sides_are_left_as_written() {
        // Which side `inline` and `block` mean depends on the page's direction
        // and writing mode, so a side is set after them, never in them.
        assert_eq!(
            changed("margin-inline: 2px 4px;", &[("margin-left", "9px")]),
            "margin-inline: 2px 4px; margin-left: 9px;"
        );
        assert_eq!(
            changed("\n  padding-block: 12px;\n", &[("padding-top", "4px")]),
            "\n  padding-block: 12px;\n  padding-top: 4px;\n"
        );
        // Nor are sides on either side of one written together past it.
        let body = "\n  padding-top: 1px;\n  padding-inline: 2px;\n  padding-bottom: 1px;\n";
        assert_eq!(
            shortened(body, &[("padding-left", "3px")], &PADDING),
            "\n  padding-top: 1px;\n  padding-inline: 2px;\n  padding-bottom: 1px;\n  padding-left: 3px;\n"
        );
        assert_eq!(
            shortened(
                "\n  inset-inline: 0;\n",
                &[("top", "0"), ("bottom", "0")],
                &[]
            ),
            "\n  inset-inline: 0;\n  top: 0;\n  bottom: 0;\n"
        );
    }

    #[test]
    fn a_whole_border_is_one_line() {
        let each = |what: &str, value: &'static str| {
            ["top", "right", "bottom", "left"].map(|side| (format!("border-{side}-{what}"), value))
        };
        let all: Vec<_> = [
            each("width", "2px"),
            each("style", "solid"),
            each("color", "#FF0000"),
        ]
        .concat();
        let all: Vec<_> = all
            .iter()
            .map(|(name, value)| (name.as_str(), *value))
            .collect();
        assert_eq!(
            shortened("", &all, &["border-image"]),
            " border: 2px solid #F00; "
        );
        // `border` also takes out a `border-image` that another rule may set.
        assert_eq!(
            changed("", &all),
            " border-width: 2px; border-style: solid; border-color: #F00; "
        );
        assert_eq!(
            changed("", all.get(..8).unwrap()),
            " border-width: 2px; border-style: solid; "
        );
    }

    #[test]
    fn values_are_written_short() {
        assert_eq!(
            changed("", &[("padding-top", "0px"), ("color", "#FFFFFF")]),
            " padding-top: 0; color: #FFF; "
        );
        assert_eq!(changed("", &[("--gap", "0px")]), " --gap: 0px; ");
    }

    #[test]
    fn taking_a_value_out_removes_its_line() {
        let body = "\n  color: red; /* why */\n  margin: 1px 2px 3px;\n  border: 1px solid;\n";
        assert_eq!(
            changed(body, &[("color", "")]),
            "\n  margin: 1px 2px 3px;\n  border: 1px solid;\n"
        );
        assert_eq!(changed(body, &[("padding-top", "")]), body);
        // The other sides stay.
        assert_eq!(
            changed(body, &[("margin-top", "")]),
            "\n  color: red; /* why */\n  margin-right: 2px;\n  margin-bottom: 3px;\n  margin-left: 2px;\n  border: 1px solid;\n"
        );
        let sides = ["margin-top", "margin-right", "margin-bottom", "margin-left"];
        assert_eq!(
            changed(body, &sides.map(|side| (side, ""))),
            "\n  color: red; /* why */\n  border: 1px solid;\n"
        );
        // Part of something that can't be split is set to what it'd be.
        assert_eq!(
            changed("\n  border: 1px solid;\n", &[("border-top-width", "")]),
            "\n  border: 1px solid;\n  border-top-width: unset;\n"
        );
        assert_eq!(changed(" color: red; color: blue ", &[("color", "")]), " ");
        assert_eq!(
            changed("a: 1; color: red; b: 2", &[("color", "")]),
            "a: 1; b: 2"
        );
    }

    #[test]
    fn resetting_brings_back_what_was_taken_out() {
        let original = "\n  color: red;\n  margin: 1px 2px;\n  top: 0;\n";
        let current = changed(original, &[("color", ""), ("margin-top", "")]);
        let written = WrittenStyles {
            original: original.to_owned(),
            current: current.clone(),
            head: None,
        };
        assert_eq!(without(&current, &written, None), original);
        let theirs = current.replace("top: 0", "top: 9px");
        assert_eq!(
            without(&theirs, &written, None),
            "\n  top: 9px;\n  color: red;\n  margin: 1px 2px;\n"
        );
    }

    #[test]
    fn resetting_puts_back_what_wins_too() {
        // An override added after what it beats goes; the original stays.
        let original = "\n  background-color: red;\n  background: none !important;\n  top: 0;\n";
        let current = changed(original, &[("background-color", "blue")]);
        assert_eq!(
            current,
            "\n  background-color: red;\n  background: none !important;\n  top: 0;\n  background-color: blue !important;\n"
        );
        let written = WrittenStyles {
            original: original.to_owned(),
            current: current.clone(),
            head: None,
        };
        let theirs = current.replace("top: 0", "top: 9px");
        assert_eq!(
            without(&theirs, &written, None),
            original.replace("top: 0", "top: 9px")
        );
        // A value changed along with how it wins gets both back.
        let original = "\n  color: red;\n  top: 0;\n";
        let written = WrittenStyles {
            original: original.to_owned(),
            current: "\n  color: blue !important;\n  top: 0;\n".to_owned(),
            head: None,
        };
        assert_eq!(
            without("\n  color: blue !important;\n  top: 9px;\n", &written, None),
            "\n  color: red;\n  top: 9px;\n"
        );
    }

    #[test]
    fn a_change_since_is_noticed_in_any_shorthand() {
        let since = |ours: &str, now: &str, property: &str, value: &str| {
            let written = WrittenStyles {
                original: String::new(),
                current: ours.to_owned(),
                head: None,
            };
            let change = StyleChange {
                property: property.to_owned(),
                value: Some(value.to_owned()),
            };
            !changed_since(now, &written, &[change]).is_empty()
        };
        let top = |now| since("margin: 4px 1px 1px;", now, "margin-top", "4px");
        assert!(top("margin: 9px 1px 1px;"));
        assert!(top("margin: 4px 1px 1px; margin-top: 9px;"));
        assert!(top("margin: 9px !important; margin-top: 4px;"));
        assert!(top("margin: var(--m);"));
        assert!(top(""));
        // Another side, or the same value said another way, isn't a change to it.
        assert!(!top("margin: 4px 8px 1px;"));
        assert!(!top("margin-top: 4px;"));
        // A whole border says its width, style and color.
        let width = |now| since("border: 2px solid #F00;", now, "border-top-width", "2px");
        assert!(width("border: 5px solid #F00;"));
        assert!(!width("border: 2px solid #00F;"));
        // A color with spaces in it is still one word.
        for color in ["rgb(0, 0, 0)", "rgb(0 0 0 / 50%)"] {
            let ours = format!("border: 2px solid {color};");
            let side = |now: &str, part: &str, value: &str| since(&ours, now, part, value);
            assert!(side("border: 2px solid red;", "border-top-color", color));
            assert!(!side("border: 5px solid red;", "border-top-style", "solid"));
            assert!(side(
                &format!("border: 5px solid {color};"),
                "border-top-width",
                "2px"
            ));
            assert!(!side(
                &format!("border: 2px dashed {color};"),
                "border-top-color",
                color
            ));
        }
        // What's newly asked for goes in, whatever anyone else did.
        assert!(!since(
            "margin: 4px 1px 1px;",
            "margin: 9px 1px 1px;",
            "margin-top",
            "6px"
        ));
    }

    #[test]
    fn refuses_anything_but_one_value() {
        for (property, value) in [
            ("color", "red; top: 0"),
            ("color", "red } .b { top: 0"),
            ("color", "red /*"),
            ("color", "\"red"),
            ("color", "url(x"),
            ("color", ""),
            ("co lor", "red"),
            ("color", "red\n"),
        ] {
            let change = StyleChange {
                property: property.to_owned(),
                value: Some(value.to_owned()),
            };
            assert!(apply("", &[change], &[]).is_err(), "{property}: {value}");
        }
    }
}
