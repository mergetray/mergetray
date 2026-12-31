//! Reads a skin's module for what breaks the contract. The interface runs the
//! same check before a skin starts (`apps/desktop/src/lib/dingus/source.ts`);
//! both are held to `source_cases.json`.
//!
//! It reads tokens, not words: comments, strings, and template text are
//! skipped, so "// require a soft shadow" is fine. A regular expression is
//! skipped too, unless it holds `import(`, since without a parser a `/` can't
//! always be told from division. It's a check for mistakes, not a wall against
//! code written to get past it: the worker's content security policy and its
//! removal of loading globals are the real guard. This catches a module that
//! wouldn't fit the contract before it runs, with a clear reason.

use super::MAX_SOURCE_BYTES;

/// One way a module breaks the contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceProblem {
    Empty,
    TooLarge,
    NoDefaultExport,
    /// An import declaration, `import()`, or `export … from`.
    Import,
    ImportScripts,
    Require,
}

impl SourceProblem {
    /// The name `source_cases.json` uses.
    pub fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLarge => "too_large",
            Self::NoDefaultExport => "no_default_export",
            Self::Import => "import",
            Self::ImportScripts => "import_scripts",
            Self::Require => "require",
        }
    }

    pub fn message(self) -> String {
        match self {
            Self::Empty => "The module is empty.".to_owned(),
            Self::TooLarge => format!("The module is larger than {} KB.", MAX_SOURCE_BYTES / 1024),
            Self::NoDefaultExport => "The module has no default export.".to_owned(),
            Self::Import => {
                "The module imports something. Skins get three.js from their context and load nothing."
                    .to_owned()
            }
            Self::ImportScripts => {
                "The module calls `importScripts`. Skins get three.js from their context and load nothing."
                    .to_owned()
            }
            Self::Require => {
                "The module calls `require`. Skins get three.js from their context and load nothing."
                    .to_owned()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Punct(char),
    /// A string or a template literal's text; what's in it doesn't matter.
    Text,
    Number,
    /// A regular expression, and whether its body would read as `import(` were it code.
    Regex {
        calls_import: bool,
    },
}

/// Words after which a `/` starts a regular expression rather than dividing.
const BEFORE_REGEX: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
];

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Whether skipped text reads as `import(`. Telling a regular expression from
/// division takes a parser (`{} / import(…) / 1` divides), so a regular
/// expression that holds this counts as a load. The cost of a wrong guess is a retry.
fn calls_import(text: &[char]) -> bool {
    const WORD: [char; 6] = ['i', 'm', 'p', 'o', 'r', 't'];
    text.windows(WORD.len()).enumerate().any(|(at, window)| {
        // Not part of a longer name, or a property like `loader.import(`.
        let starts = at
            .checked_sub(1)
            .and_then(|before| text.get(before))
            .is_none_or(|&c| !is_word_char(c) && c != '.');
        let mut rest = text
            .iter()
            .skip(at + WORD.len())
            .skip_while(|c| c.is_whitespace());
        window == WORD && starts && rest.next() == Some(&'(')
    })
}

/// Whether a `/` after `previous` starts a regular expression.
fn regex_allowed(previous: Option<&Token>) -> bool {
    match previous {
        None => true,
        Some(Token::Punct(c)) => !matches!(c, ')' | ']'),
        Some(Token::Word(word)) => BEFORE_REGEX.contains(&word.as_str()),
        Some(Token::Text | Token::Number | Token::Regex { .. }) => false,
    }
}

/// The module's tokens, without comments.
fn tokens(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    // How deep in `{` each open template expression (`${`) is.
    let mut templates: Vec<usize> = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        if c.is_whitespace() {
            at += 1;
        } else if c == '/' && next == Some('/') {
            while chars.get(at).is_some_and(|&c| c != '\n') {
                at += 1;
            }
        } else if c == '/' && next == Some('*') {
            at += 2;
            while at < chars.len()
                && !(chars.get(at) == Some(&'*') && chars.get(at + 1) == Some(&'/'))
            {
                at += 1;
            }
            at += 2;
        } else if c == '\'' || c == '"' {
            at = skip_string(&chars, at + 1, c);
            out.push(Token::Text);
        } else if c == '`' {
            at = skip_template(&chars, at + 1, &mut templates, &mut out);
        } else if c == '}' && templates.last() == Some(&0) {
            // The end of a template expression: back to its text.
            let _closed = templates.pop();
            at = skip_template(&chars, at + 1, &mut templates, &mut out);
        } else if c == '/' && regex_allowed(out.last()) {
            let start = at + 1;
            at = skip_regex(&chars, start);
            let body = chars.get(start..at).unwrap_or_default();
            out.push(Token::Regex {
                calls_import: calls_import(body),
            });
        } else if is_word_start(c) || c == '#' {
            let start = at;
            at += 1;
            while chars.get(at).copied().is_some_and(is_word_char) {
                at += 1;
            }
            out.push(Token::Word(
                chars.get(start..at).unwrap_or_default().iter().collect(),
            ));
        } else if c.is_ascii_digit() {
            while chars
                .get(at)
                .is_some_and(|&c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
            {
                at += 1;
            }
            out.push(Token::Number);
        } else {
            if let Some(depth) = templates.last_mut() {
                if c == '{' {
                    *depth += 1;
                } else if c == '}' {
                    *depth = depth.saturating_sub(1);
                }
            }
            out.push(Token::Punct(c));
            at += 1;
        }
    }
    out
}

/// Past the end of a string that opened with `quote`, from just inside it.
fn skip_string(chars: &[char], mut at: usize, quote: char) -> usize {
    while let Some(&c) = chars.get(at) {
        at += 1;
        if c == '\\' {
            at += 1;
        } else if c == quote || c == '\n' {
            break;
        }
    }
    at
}

/// Past a template literal's text, from just inside it: to its closing
/// backtick, or into a `${` expression, which is read as code.
fn skip_template(
    chars: &[char],
    mut at: usize,
    templates: &mut Vec<usize>,
    out: &mut Vec<Token>,
) -> usize {
    out.push(Token::Text);
    while let Some(&c) = chars.get(at) {
        at += 1;
        if c == '\\' {
            at += 1;
        } else if c == '`' {
            break;
        } else if c == '$' && chars.get(at) == Some(&'{') {
            templates.push(0);
            out.push(Token::Punct('('));
            return at + 1;
        }
    }
    at
}

/// Past a regular expression's closing `/` and flags, from just inside it.
fn skip_regex(chars: &[char], mut at: usize) -> usize {
    let mut in_class = false;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '\\' => at += 1,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => break,
            '\n' => break,
            _ => {}
        }
    }
    while chars.get(at).copied().is_some_and(is_word_char) {
        at += 1;
    }
    at
}

/// What breaks the contract in `source`, in the order `source_cases.json` lists them.
pub fn source_findings(source: &str) -> Vec<SourceProblem> {
    if source.trim().is_empty() {
        return vec![SourceProblem::Empty];
    }
    let mut found = Vec::new();
    if source.len() > MAX_SOURCE_BYTES {
        found.push(SourceProblem::TooLarge);
    }
    let tokens = tokens(source);
    let word = |at: usize| match tokens.get(at) {
        Some(Token::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let punct = |at: usize| match tokens.get(at) {
        Some(Token::Punct(c)) => Some(*c),
        _ => None,
    };
    let mut default_export = false;
    let (mut import, mut import_scripts, mut require) = (false, false, false);
    for (at, token) in tokens.iter().enumerate() {
        if matches!(token, Token::Regex { calls_import: true }) {
            import = true;
        }
        let Token::Word(name) = token else { continue };
        // `options.require` and `{ import: true }` name properties, not loads.
        let property = at > 0 && punct(at - 1) == Some('.');
        let next = tokens.get(at + 1);
        match name.as_str() {
            "export" if word(at + 1) == Some("default") => default_export = true,
            "import" if !property => {
                import |= matches!(next, Some(Token::Punct('(' | '{' | '*') | Token::Text))
                    || matches!(next, Some(Token::Word(_)));
            }
            "from" if !property && next == Some(&Token::Text) => import = true,
            "importScripts" if punct(at + 1) == Some('(') => import_scripts = true,
            "require" if !property && punct(at + 1) == Some('(') => require = true,
            _ => {}
        }
    }
    if !default_export {
        found.push(SourceProblem::NoDefaultExport);
    }
    if import {
        found.push(SourceProblem::Import);
    }
    if import_scripts {
        found.push(SourceProblem::ImportScripts);
    }
    if require {
        found.push(SourceProblem::Require);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        source: String,
        problems: Vec<String>,
    }

    #[test]
    fn meets_every_shared_case() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("source_cases.json")).unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let found: Vec<_> = source_findings(&case.source)
                .into_iter()
                .map(SourceProblem::code)
                .collect();
            assert_eq!(found, case.problems, "{}", case.name);
        }
    }

    #[test]
    fn refuses_a_module_larger_than_a_skin_can_be() {
        let source = format!(
            "export default function skin(context) {{ return {{}}; }}\n//{}",
            "x".repeat(300 * 1024)
        );
        assert_eq!(source_findings(&source), [SourceProblem::TooLarge]);
    }
}
