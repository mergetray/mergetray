//! Just enough of JSX to find elements in a file and change them in place.
//!
//! It reads the element tree a component returns: tags, attributes (strings,
//! `{…}` expressions and spreads), text, expressions and nested elements,
//! with strings, template literals and comments skipped properly. Changes are
//! splices of the original text, so everything else stays byte for byte.

use std::ops::Range;

/// An element, by where its parts are in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    /// The `<` that opens it.
    pub start: usize,
    /// Just past its closing `>` (or the `/>` of a self-closing one).
    pub end: usize,
    /// The tag, empty for a fragment.
    pub name: String,
    pub name_end: usize,
    pub attrs: Vec<Attr>,
    /// Where the opening tag's `/>` or `>` is, past any space before it.
    pub tag_close: usize,
    pub self_closing: bool,
    /// Just past the opening tag's `>`; `end` when self-closing.
    pub open_end: usize,
    /// The `</` of the closing tag; `end` when self-closing.
    pub close_start: usize,
    pub children: Vec<Child>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Child {
    Element(Element),
    Text(Range<usize>),
    /// Braces included.
    Expression(Range<usize>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attr {
    /// Empty for a spread, `{...props}`.
    pub name: String,
    pub range: Range<usize>,
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    /// A quoted string: what's between the quotes, and its text.
    Text { inner: Range<usize>, text: String },
    /// Anything in braces, braces included.
    Expression(Range<usize>),
}

fn byte(source: &str, at: usize) -> u8 {
    source.as_bytes().get(at).copied().unwrap_or(0)
}

fn starts(source: &str, at: usize, with: &str) -> bool {
    source.get(at..).is_some_and(|rest| rest.starts_with(with))
}

const fn is_name(letter: u8) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, b'_' | b'-' | b'.' | b':' | b'$')
}

/// Past spaces and comments.
fn skip_space(source: &str, mut at: usize) -> usize {
    loop {
        let letter = byte(source, at);
        if letter.is_ascii_whitespace() {
            at += 1;
        } else if starts(source, at, "//") {
            at = source
                .get(at..)
                .and_then(|rest| rest.find('\n'))
                .map_or(source.len(), |end| at + end + 1);
        } else if starts(source, at, "/*") {
            at = source
                .get(at + 2..)
                .and_then(|rest| rest.find("*/"))
                .map_or(source.len(), |end| at + 2 + end + 2);
        } else {
            return at;
        }
    }
}

/// Just past the string or template literal starting at `at`.
fn string_end(source: &str, at: usize) -> Option<usize> {
    let quote = byte(source, at);
    let mut next = at + 1;
    while next < source.len() {
        let letter = byte(source, next);
        if letter == b'\\' {
            next += 2;
        } else if letter == quote {
            return Some(next + 1);
        } else if quote == b'`' && starts(source, next, "${") {
            next = expression_end(source, next + 1)?;
        } else if quote != b'`' && letter == b'\n' {
            return None;
        } else {
            next += 1;
        }
    }
    None
}

/// Whether a `<` after `before` starts JSX rather than a comparison.
const fn jsx_may_follow(before: u8) -> bool {
    matches!(
        before,
        0 | b'(' | b',' | b'?' | b':' | b'&' | b'|' | b'=' | b'>' | b'{' | b'[' | b'!' | b'}'
    )
}

/// Just past the `}` closing the `{` at `at`, nested JSX included.
pub(crate) fn expression_end(source: &str, at: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut next = at;
    let mut before = 0_u8;
    while next < source.len() {
        let letter = byte(source, next);
        match letter {
            b'"' | b'\'' | b'`' => {
                next = string_end(source, next)?;
                before = b'"';
                continue;
            }
            b'/' if starts(source, next, "//") || starts(source, next, "/*") => {
                next = skip_space(source, next);
                continue;
            }
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(next + 1);
                }
            }
            b'<' if jsx_may_follow(before)
                && (byte(source, next + 1).is_ascii_alphabetic()
                    || byte(source, next + 1) == b'>') =>
            {
                next = parse_element(source, next).ok()?.end;
                before = b')';
                continue;
            }
            _ => {}
        }
        if !letter.is_ascii_whitespace() {
            before = letter;
        }
        // Words like `return` let JSX follow too.
        if letter.is_ascii_alphanumeric() {
            let word_end = source
                .get(next..)
                .and_then(|rest| rest.find(|c: char| !c.is_ascii_alphanumeric()))
                .map_or(source.len(), |end| next + end);
            if source.get(next..word_end) == Some("return") {
                before = 0;
            }
            next = word_end;
            continue;
        }
        next += 1;
    }
    None
}

fn read_name(source: &str, at: usize) -> usize {
    let mut next = at;
    while is_name(byte(source, next)) {
        next += 1;
    }
    next
}

/// Reads the element starting at the `<` at `at`.
#[expect(
    clippy::too_many_lines,
    reason = "One reader for an element: its tag, attributes and children."
)]
pub(crate) fn parse_element(source: &str, at: usize) -> Result<Element, String> {
    if byte(source, at) != b'<' {
        return Err(format!("No element at {at}."));
    }
    let name_end = read_name(source, at + 1);
    let name = source.get(at + 1..name_end).unwrap_or_default().to_owned();
    let mut attrs = Vec::new();
    let mut next = name_end;
    let (tag_close, self_closing, open_end) = loop {
        next = skip_space(source, next);
        let letter = byte(source, next);
        if starts(source, next, "/>") {
            break (next, true, next + 2);
        }
        if letter == b'>' {
            break (next, false, next + 1);
        }
        if letter == b'{' {
            let end = expression_end(source, next).ok_or("An attribute never ends.")?;
            attrs.push(Attr {
                name: String::new(),
                range: next..end,
                value: Some(Value::Expression(next..end)),
            });
            next = end;
            continue;
        }
        if !is_name(letter) {
            return Err(format!("<{name}> has something it can't read at {next}."));
        }
        let attr_start = next;
        let attr_name_end = read_name(source, next);
        let attr_name = source
            .get(attr_start..attr_name_end)
            .unwrap_or_default()
            .to_owned();
        next = skip_space(source, attr_name_end);
        if byte(source, next) != b'=' {
            attrs.push(Attr {
                name: attr_name,
                range: attr_start..attr_name_end,
                value: None,
            });
            continue;
        }
        next = skip_space(source, next + 1);
        let (value, end) = match byte(source, next) {
            b'"' | b'\'' => {
                let quote = byte(source, next);
                let close = source
                    .get(next + 1..)
                    .and_then(|rest| rest.find(char::from(quote)))
                    .map(|end| next + 1 + end)
                    .ok_or("A string attribute never ends.")?;
                let inner = next + 1..close;
                let text = decode_entities(source.get(inner.clone()).unwrap_or_default());
                (Value::Text { inner, text }, close + 1)
            }
            b'{' => {
                let end = expression_end(source, next).ok_or("An attribute never ends.")?;
                (Value::Expression(next..end), end)
            }
            b'<' => {
                let element = parse_element(source, next)?;
                (Value::Expression(next..element.end), element.end)
            }
            _ => return Err(format!("{attr_name} has a value it can't read.")),
        };
        attrs.push(Attr {
            name: attr_name,
            range: attr_start..end,
            value: Some(value),
        });
        next = end;
    };
    if self_closing {
        return Ok(Element {
            start: at,
            end: open_end,
            name,
            name_end,
            attrs,
            tag_close,
            self_closing,
            open_end,
            close_start: open_end,
            children: Vec::new(),
        });
    }
    let mut children = Vec::new();
    let mut next = open_end;
    loop {
        if next >= source.len() {
            return Err(format!("<{name}> is never closed."));
        }
        if starts(source, next, "</") {
            let close_name_end = read_name(source, next + 2);
            let closing = source.get(next + 2..close_name_end).unwrap_or_default();
            if closing != name {
                return Err(format!("<{name}> is closed by </{closing}>."));
            }
            let gt = skip_space(source, close_name_end);
            if byte(source, gt) != b'>' {
                return Err(format!("</{name}> isn't finished."));
            }
            return Ok(Element {
                start: at,
                end: gt + 1,
                name,
                name_end,
                attrs,
                tag_close,
                self_closing,
                open_end,
                close_start: next,
                children,
            });
        }
        match byte(source, next) {
            b'<' => {
                let child = parse_element(source, next)?;
                next = child.end;
                children.push(Child::Element(child));
            }
            b'{' => {
                let end = expression_end(source, next).ok_or("An expression never ends.")?;
                children.push(Child::Expression(next..end));
                next = end;
            }
            _ => {
                let end = source
                    .get(next..)
                    .and_then(|rest| rest.find(['<', '{']))
                    .map_or(source.len(), |end| next + end);
                children.push(Child::Text(next..end));
                next = end;
            }
        }
    }
}

/// The element a component returns: the first after a `return`.
pub(crate) fn root(source: &str) -> Option<Element> {
    let mut next = 0;
    while next < source.len() {
        let letter = byte(source, next);
        if matches!(letter, b'"' | b'\'' | b'`') {
            next = string_end(source, next)?;
            continue;
        }
        if starts(source, next, "//") || starts(source, next, "/*") {
            next = skip_space(source, next);
            continue;
        }
        let boundary = next == 0 || !is_name(byte(source, next.saturating_sub(1)));
        if boundary && starts(source, next, "return") && !is_name(byte(source, next + 6)) {
            let mut after = skip_space(source, next + 6);
            while byte(source, after) == b'(' {
                after = skip_space(source, after + 1);
            }
            if byte(source, after) == b'<' {
                return parse_element(source, after).ok();
            }
        }
        next += 1;
    }
    None
}

impl Element {
    pub(crate) fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|attr| attr.name == name)
    }

    /// A string attribute's text.
    pub(crate) fn text_attr(&self, name: &str) -> Option<&str> {
        match &self.attr(name)?.value {
            Some(Value::Text { text, .. }) => Some(text),
            Some(Value::Expression(_)) | None => None,
        }
    }

    pub(crate) fn elements(&self) -> impl Iterator<Item = &Self> {
        self.children.iter().filter_map(|child| match child {
            Child::Element(element) => Some(element),
            Child::Text(_) | Child::Expression(_) => None,
        })
    }

    /// The element with this `data-mt-node`, here or inside.
    pub(crate) fn find(&self, id: &str) -> Option<&Self> {
        if self.text_attr("data-mt-node") == Some(id) {
            return Some(self);
        }
        self.elements().find_map(|child| child.find(id))
    }

    /// Its text, when all it holds is text and string expressions.
    pub(crate) fn text(&self, source: &str) -> Option<String> {
        if self.children.is_empty() {
            return None;
        }
        let mut text = String::new();
        for child in &self.children {
            match child {
                Child::Element(_) => return None,
                Child::Text(range) => {
                    text.push_str(&jsx_text_value(
                        source.get(range.clone()).unwrap_or_default(),
                    ));
                }
                Child::Expression(range) => {
                    let inner = source
                        .get(range.start + 1..range.end.saturating_sub(1))
                        .unwrap_or_default()
                        .trim();
                    text.push_str(&string_literal(inner)?);
                }
            }
        }
        Some(text)
    }
}

/// A JavaScript string literal's value, when `literal` is one literal and nothing
/// else (`'a' + b` isn't), and a template one has no `${…}`.
fn string_literal(literal: &str) -> Option<String> {
    if literal.starts_with('"') {
        return serde_json::from_str(literal).ok();
    }
    let mut letters = literal.chars();
    let quote = letters
        .next()
        .filter(|quote| *quote == '\'' || *quote == '`')?;
    let mut value = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                other => value.push(other),
            },
            // Its closing quote has to be the last thing.
            _ if letter == quote => return letters.as_str().is_empty().then_some(value),
            '$' if quote == '`' && letters.as_str().starts_with('{') => return None,
            _ => value.push(letter),
        }
    }
    None
}

/// What a JSX text shows: lines trimmed, blank ones dropped, joined by spaces.
fn jsx_text_value(raw: &str) -> String {
    let lines: Vec<&str> = raw.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    let mut kept = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let spaced = line.replace('\t', " ");
        let mut line = spaced.as_str();
        if index != 0 {
            line = line.trim_start();
        }
        if index != last {
            line = line.trim_end();
        }
        let line = line.to_owned();
        if !line.is_empty() {
            kept.push(line);
        }
    }
    decode_entities(&kept.join(" "))
}

/// The entities a string attribute's text is read with, `&amp;` last.
const ENTITIES: [(&str, &str); 9] = [
    ("&lt;", "<"),
    ("&gt;", ">"),
    ("&quot;", "\""),
    ("&apos;", "'"),
    ("&#39;", "'"),
    ("&nbsp;", "\u{a0}"),
    ("&#123;", "{"),
    ("&#125;", "}"),
    ("&amp;", "&"),
];

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    ENTITIES
        .iter()
        .fold(text.to_owned(), |text, (entity, letter)| {
            text.replace(entity, letter)
        })
}

/// Text to write between an attribute's `quote`s that reads back as itself:
/// the quote is written as an entity, and so is an `&` that would start one.
/// Any other `&` stays, so a class like `[&>*]:p-2` is still in the file as
/// Tailwind reads it.
pub(crate) fn attr_value(text: &str, quote: u8) -> String {
    let mut written = String::with_capacity(text.len());
    for (at, letter) in text.char_indices() {
        match letter {
            '"' if quote == b'"' => written.push_str("&quot;"),
            '\'' if quote == b'\'' => written.push_str("&apos;"),
            '&' if ENTITIES
                .iter()
                .any(|(entity, _)| text.get(at..).is_some_and(|rest| rest.starts_with(entity))) =>
            {
                written.push_str("&amp;");
            }
            _ => written.push(letter),
        }
    }
    written
}

/// Text as JSX children: plain when it reads back the same, else a string.
pub(crate) fn text_children(text: &str) -> String {
    let plain = !text.is_empty()
        && text.trim() == text
        && !text.contains("  ")
        && !text.contains(['{', '}', '<', '>', '&', '\n', '\r', '\t']);
    if plain {
        text.to_owned()
    } else {
        format!("{{{}}}", serde_json::Value::String(text.to_owned()))
    }
}

/// An attribute's text as it can be written between double quotes.
pub(crate) fn attr_text(text: &str) -> String {
    text.replace(['"', '\n', '\r'], "'")
        .replace('{', "(")
        .replace('}', ")")
}

/// The spaces a line starts with.
pub(crate) fn indent_at(source: &str, at: usize) -> String {
    let line_start = source
        .get(..at)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |newline| newline + 1);
    source
        .get(line_start..)
        .unwrap_or_default()
        .chars()
        .take_while(|letter| *letter == ' ' || *letter == '\t')
        .collect()
}

/// An element's text moved from `from` indentation to `to`.
pub(crate) fn reindent(text: &str, from: &str, to: &str) -> String {
    text.split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index == 0 {
                line.to_owned()
            } else if line.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "{to}{}",
                    line.strip_prefix(from).unwrap_or(line.trim_start())
                )
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The range to remove for an element on its own line: the line itself.
pub(crate) fn removal(source: &str, element: &Element) -> Range<usize> {
    let line_start = source
        .get(..element.start)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |newline| newline + 1);
    let alone_before = source
        .get(line_start..element.start)
        .is_some_and(|before| before.trim().is_empty());
    let line_end = source
        .get(element.end..)
        .and_then(|after| after.find('\n'))
        .map(|newline| element.end + newline);
    let alone_after = line_end.is_some_and(|end| {
        source
            .get(element.end..end)
            .is_some_and(|after| after.trim().is_empty())
    });
    match (alone_before, alone_after, line_end) {
        // From the end of the line before, through its own end.
        (true, true, Some(end)) if line_start > 0 => line_start - 1..end,
        (true, true, Some(end)) => line_start..end + 1,
        _ => element.start..element.end,
    }
}

/// Tags a pasted layer can't be: they run or load something rather than draw.
const UNPASTABLE: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "link", "meta", "base", "form", "frame",
    "frameset", "template",
];

/// Reads one element as markup MergeTray draws: plain tags with string
/// attributes, text and nested elements. Nothing that runs: no expressions
/// but strings, no spreads, no event handlers, no `javascript:` addresses,
/// and no components but those `imported` says the sketch already imports.
pub(crate) fn plain(source: &str, imported: &dyn Fn(&str) -> bool) -> Result<Element, String> {
    let start = source.len() - source.trim_start().len();
    if byte(source, start) != b'<' {
        return Err("it isn't an element".to_owned());
    }
    let element = parse_element(source, start)?;
    if !source
        .get(element.end..)
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Err("it's more than one element".to_owned());
    }
    check_plain(source, &element, imported)?;
    Ok(element)
}

fn check_plain(
    source: &str,
    element: &Element,
    imported: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let name = element.name.as_str();
    if name.is_empty() {
        return Err("a fragment isn't a layer".to_owned());
    }
    let component = name.starts_with(|letter: char| letter.is_ascii_uppercase());
    if component && !name.contains(['.', ':']) && !imported(name) {
        return Err(format!(
            "<{name}> is a component this sketch doesn't use yet, so it has no import here"
        ));
    }
    if !component && !name.starts_with(|letter: char| letter.is_ascii_lowercase()) {
        return Err(format!("<{name}> isn't something a sketch draws"));
    }
    if UNPASTABLE.contains(&name) || name.contains(['.', ':']) {
        return Err(format!("<{name}> isn't something a sketch draws"));
    }
    for attr in &element.attrs {
        let lower = attr.name.to_ascii_lowercase();
        if attr.name.is_empty() {
            return Err("it spreads props".to_owned());
        }
        if lower.starts_with("on") || lower == "dangerouslysetinnerhtml" {
            return Err(format!("it has {}", attr.name));
        }
        match &attr.value {
            None => {}
            Some(Value::Text { text, .. }) => {
                let address = text
                    .trim()
                    .to_ascii_lowercase()
                    .replace(['\t', '\n', '\r'], "");
                if address.starts_with("javascript:") || address.starts_with("vbscript:") {
                    return Err(format!("its {} runs script", attr.name));
                }
            }
            Some(Value::Expression(_)) => {
                return Err(format!("its {} is code, not text", attr.name));
            }
        }
    }
    for child in &element.children {
        match child {
            Child::Element(inner) => check_plain(source, inner, imported)?,
            Child::Text(_) => {}
            Child::Expression(range) => {
                let inner = source
                    .get(range.start + 1..range.end.saturating_sub(1))
                    .unwrap_or_default()
                    .trim();
                if string_literal(inner).is_none() {
                    return Err("it has code in its text".to_owned());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "// a comment with <tags> and 'quotes\nexport default function Draft() {\n  const x = a < b ? \"}\" : '{';\n  return (\n    <div className=\"flex gap-[4px]\" data-mt-node=\"n1\">\n      <p data-mt-node=\"n2\">Don't {\"stop\"}</p>\n      {items.map((item) => <span key={item}>{item}</span>)}\n      <Card {...rest} on />\n    </div>\n  );\n}\n";

    #[test]
    fn finds_the_returned_tree() {
        let root = root(DRAFT).unwrap();
        assert_eq!(root.name, "div");
        assert_eq!(root.text_attr("className"), Some("flex gap-[4px]"));
        let names: Vec<_> = root.elements().map(|child| child.name.as_str()).collect();
        assert_eq!(names, ["p", "Card"]);
        let p = root.find("n2").unwrap();
        assert_eq!(p.text(DRAFT).as_deref(), Some("Don't stop"));
        let card = root.elements().nth(1).unwrap();
        assert!(card.self_closing);
        assert_eq!(card.attrs.len(), 2);
        assert_eq!(DRAFT.get(root.start..root.end).unwrap().lines().count(), 5);
        assert_eq!(DRAFT.get(root.close_start..root.end), Some("</div>"));
    }

    #[test]
    fn writes_text_that_reads_back_the_same() {
        assert_eq!(text_children("Hello there"), "Hello there");
        assert_eq!(text_children("a {b}"), "{\"a {b}\"}");
        assert_eq!(text_children("two\nlines"), "{\"two\\nlines\"}");
        assert_eq!(
            jsx_text_value("\n      Hello\n      there  \n    "),
            "Hello there"
        );
        assert_eq!(string_literal("'it\\'s'").as_deref(), Some("it's"));
    }

    #[test]
    fn a_string_is_one_literal_and_nothing_after_it() {
        assert_eq!(string_literal("`a\\`b`").as_deref(), Some("a`b"));
        for code in [
            "'hello' + (globalThis.probe = 1) + 'world'",
            "`hello` + (globalThis.probe = 1) + `world`",
            "\"hello\" + (globalThis.probe = 1) + \"world\"",
            "'a' + 'b'",
            "'it\\'",
        ] {
            assert_eq!(string_literal(code), None, "{code}");
        }
        assert!(
            plain(
                "<p>{'hello' + (globalThis.probe = 1) + 'world'}</p>",
                &|_| false
            )
            .is_err()
        );
    }

    #[test]
    fn removes_an_element_with_its_line() {
        let source = "<div>\n  <p />\n  <b />\n</div>";
        let root = root(&format!("return {source}")).unwrap();
        let whole = format!("return {source}");
        let p = root.elements().next().unwrap();
        let range = removal(&whole, p);
        let mut after = whole.clone();
        after.replace_range(range, "");
        assert_eq!(after, "return <div>\n  <b />\n</div>");
        assert_eq!(
            reindent("<a>\n    <b />\n  </a>", "  ", "      "),
            "<a>\n        <b />\n      </a>"
        );
    }
}
