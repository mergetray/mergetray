//! A small reader for CSS and SCSS: every declaration, with its line and the
//! selectors and at-rules it sits in. Enough to find tokens and literal
//! values; not a full parser.

/// One `property: value` (or an at-rule statement such as `@apply …`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declaration {
    /// Lowercase, except custom properties, which keep their case.
    pub property: String,
    pub value: String,
    pub line: u32,
    /// The selectors and at-rules around it, outermost first.
    pub within: Vec<String>,
}

impl Declaration {
    /// Inside `@theme` (Tailwind v4).
    pub(crate) fn in_theme(&self) -> bool {
        self.within
            .iter()
            .any(|prelude| prelude.starts_with("@theme"))
    }

    /// Whether `@theme inline` (its values are read where they're used).
    pub(crate) fn in_inline_theme(&self) -> bool {
        self.within
            .iter()
            .any(|prelude| prelude.starts_with("@theme") && prelude.contains("inline"))
    }

    /// Under a dark-mode selector or media query.
    pub(crate) fn in_dark(&self) -> bool {
        self.within.iter().any(|prelude| is_dark(prelude))
    }

    /// Where an app defines its variables: the root, or a mode's selector.
    pub(crate) fn in_root(&self) -> bool {
        self.within.iter().any(|prelude| {
            let lower = prelude.to_ascii_lowercase();
            [
                ":root",
                ":host",
                "[data-theme",
                "[data-mode",
                "[data-color-scheme",
            ]
            .iter()
            .any(|root| lower.contains(root))
                || has_class(&lower, "dark")
                || has_class(&lower, "light")
                || has_type(&lower, "html")
                || lower.starts_with("@theme")
        })
    }
}

/// Whether a character can continue a CSS identifier.
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// Whether a lowercase selector has the class `.name` as a whole class,
/// not as the start of a longer one (`.darken`, `.dark-card`).
fn has_class(lower: &str, name: &str) -> bool {
    let needle = format!(".{name}");
    lower.match_indices(&needle).any(|(at, _)| {
        !lower
            .get(at.saturating_add(needle.len())..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(is_ident)
    })
}

/// Whether a lowercase selector has the type selector `name`: not a class,
/// id or part of a longer name.
fn has_type(lower: &str, name: &str) -> bool {
    lower.match_indices(name).any(|(at, _)| {
        let before = lower.get(..at).and_then(|rest| rest.chars().next_back());
        let after = lower
            .get(at.saturating_add(name.len())..)
            .and_then(|rest| rest.chars().next());
        !before
            .is_some_and(|c| is_ident(c) || matches!(c, '.' | '#' | ':' | '[' | '=' | '"' | '\''))
            && !after.is_some_and(is_ident)
    })
}

/// A selector or media query that's for dark mode.
pub(crate) fn is_dark(prelude: &str) -> bool {
    let lower = prelude.to_ascii_lowercase().replace([' ', '"', '\''], "");
    has_class(&lower, "dark")
        || lower.contains("theme=dark")
        || lower.contains("mode=dark")
        || lower.contains("scheme=dark")
        || lower.contains("prefers-color-scheme:dark")
}

/// The text with comments blanked out, keeping every line where it was.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quote: Option<char> = None;
    let mut depth = 0_u32;
    let mut previous = '\n';
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == open || c == '\n' {
                quote = None;
            }
            previous = c;
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('*')) => {
                let _star = chars.next();
                out.push_str("  ");
                let mut last = ' ';
                for inner in chars.by_ref() {
                    out.push(if inner == '\n' { '\n' } else { ' ' });
                    if last == '*' && inner == '/' {
                        break;
                    }
                    last = inner;
                }
            }
            // An SCSS line comment, but not `url(http://…)`.
            ('/', Some('/'))
                if depth == 0
                    && (previous.is_whitespace()
                        || previous == ';'
                        || previous == '{'
                        || previous == '}') =>
            {
                for inner in chars.by_ref() {
                    if inner == '\n' {
                        out.push('\n');
                        break;
                    }
                    out.push(' ');
                }
            }
            _ => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == '(' {
                    depth = depth.saturating_add(1);
                } else if c == ')' {
                    depth = depth.saturating_sub(1);
                }
                out.push(c);
            }
        }
        previous = c;
    }
    out
}

/// Every declaration in a stylesheet.
pub(crate) fn declarations(text: &str) -> Vec<Declaration> {
    let clean = without_comments(text);
    let mut found = Vec::new();
    let mut within: Vec<String> = Vec::new();
    let mut segment = String::new();
    let mut segment_line = 1_u32;
    let mut line = 1_u32;
    let mut quote: Option<char> = None;
    let mut depth = 0_u32;
    let mut chars = clean.chars();
    while let Some(c) = chars.next() {
        if c == '\n' {
            line = line.saturating_add(1);
        }
        if let Some(open) = quote {
            segment.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    segment.push(next);
                }
            } else if c == open || c == '\n' {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                segment.push(c);
            }
            '(' => {
                depth = depth.saturating_add(1);
                segment.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                segment.push(c);
            }
            '{' if depth == 0 => {
                within.push(collapse(&segment));
                segment.clear();
            }
            '}' if depth == 0 => {
                if let Some(declaration) = declaration(&segment, segment_line, &within) {
                    found.push(declaration);
                }
                let _closed = within.pop();
                segment.clear();
            }
            ';' if depth == 0 => {
                if let Some(declaration) = declaration(&segment, segment_line, &within) {
                    found.push(declaration);
                }
                segment.clear();
            }
            _ => {
                if segment.trim().is_empty() && !c.is_whitespace() {
                    segment_line = line;
                }
                segment.push(c);
            }
        }
    }
    found
}

/// Whitespace runs as one space, trimmed.
pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn declaration(segment: &str, line: u32, within: &[String]) -> Option<Declaration> {
    let text = segment.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(rule) = text.strip_prefix('@') {
        let (name, rest) = rule.split_once(char::is_whitespace).unwrap_or((rule, ""));
        return Some(Declaration {
            property: format!("@{}", name.to_ascii_lowercase()),
            value: collapse(rest),
            line,
            within: within.to_vec(),
        });
    }
    let (property, value) = text.split_once(':')?;
    let property = property.trim();
    if property.is_empty() || property.contains(char::is_whitespace) {
        return None;
    }
    let value = collapse(value);
    let value = value
        .strip_suffix("!important")
        .map_or(value.as_str(), str::trim_end)
        .to_owned();
    Some(Declaration {
        property: if property.starts_with("--") {
            property.to_owned()
        } else {
            property.to_ascii_lowercase()
        },
        value,
        line,
        within: within.to_vec(),
    })
}

/// The `<style>` blocks of a single-file component or HTML page, with the
/// line each starts on, so their declarations keep the file's lines.
pub(crate) fn style_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let lower = text.to_ascii_lowercase();
    let mut at = 0_usize;
    while let Some(open) = lower.get(at..).and_then(|rest| rest.find("<style")) {
        let start = at.saturating_add(open);
        let Some(body) = lower.get(start..).and_then(|rest| rest.find('>')) else {
            break;
        };
        let body_start = start.saturating_add(body).saturating_add(1);
        let Some(close) = lower
            .get(body_start..)
            .and_then(|rest| rest.find("</style"))
        else {
            break;
        };
        let body_end = body_start.saturating_add(close);
        // Everything before it as blank lines.
        let before = text.get(at..body_start).unwrap_or_default();
        out.extend(before.chars().filter(|c| *c == '\n'));
        out.push_str(text.get(body_start..body_end).unwrap_or_default());
        at = body_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_keep_their_lines_and_what_they_sit_in() {
        let found = declarations(
            "/* a { color: red } */\n:root {\n  --x: 1px;\n}\n@media (prefers-color-scheme: dark) {\n  :root { --x: 2px; }\n}\n.a:hover { color: #FFF !important; background: url(\"a;b.png\") }\n// scss comment\n.b { @apply p-4 text-[#333]; }\n",
        );
        let shown: Vec<(String, String, u32, bool)> = found
            .iter()
            .map(|each| {
                (
                    each.property.clone(),
                    each.value.clone(),
                    each.line,
                    each.in_dark(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("--x".to_owned(), "1px".to_owned(), 3, false),
                ("--x".to_owned(), "2px".to_owned(), 6, true),
                ("color".to_owned(), "#FFF".to_owned(), 8, false),
                (
                    "background".to_owned(),
                    "url(\"a;b.png\")".to_owned(),
                    8,
                    false
                ),
                ("@apply".to_owned(), "p-4 text-[#333]".to_owned(), 10, false),
            ]
        );
        assert!(found[0].in_root());
        assert_eq!(found[2].within, [".a:hover"]);
    }

    #[test]
    fn mode_and_root_selectors_match_whole_classes_and_types() {
        for dark in [
            ".dark",
            ":root.dark",
            ".dark .card",
            "html.dark",
            ".dark,.light",
            ":is(.dark *)",
            "[data-theme=\"dark\"]",
            "@media (prefers-color-scheme: dark)",
        ] {
            assert!(is_dark(dark), "{dark}");
        }
        for not in [
            ".darken-btn",
            ".dark-text",
            ".card.darker",
            ".light",
            "#dark",
        ] {
            assert!(!is_dark(not), "{not}");
        }
        let root = |prelude: &str| Declaration {
            property: "--x".to_owned(),
            value: "1px".to_owned(),
            line: 1,
            within: vec![prelude.to_owned()],
        };
        for yes in [
            ":root",
            "html",
            "html.dark",
            "html[data-theme=dark]",
            ".light",
            ".dark",
            "body.light",
            ":host",
        ] {
            assert!(root(yes).in_root(), "{yes}");
        }
        for no in [
            ".lightbox",
            ".html-content",
            ".dark-card",
            "#html",
            ".card",
            "xhtml",
        ] {
            assert!(!root(no).in_root(), "{no}");
        }
    }

    #[test]
    fn a_components_style_blocks_keep_the_files_lines() {
        let text = "<template>\n<p/>\n</template>\n<style scoped>\n.a { color: #111; }\n</style>\n";
        let found = declarations(&style_blocks(text));
        assert_eq!(found[0].line, 5);
    }
}
