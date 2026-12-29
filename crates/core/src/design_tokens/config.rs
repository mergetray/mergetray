//! A static read of a Tailwind v3 `tailwind.config.*`: its `theme` and
//! `theme.extend` object literals. Nothing is executed. A value that's
//! computed (a `require`, a spread, a function, a variable) is reported as
//! unread rather than guessed.

/// A value in the config, as far as reading it without running it goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Text(String),
    Number(String),
    Object(Vec<Entry>),
    List(Vec<Value>),
    /// Anything that needs the config to run.
    Computed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub key: String,
    pub value: Value,
    pub line: u32,
}

struct Reader {
    chars: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at.saturating_add(ahead)).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at = self.at.saturating_add(1);
        Some(c)
    }

    fn line(&self) -> u32 {
        let newlines = self
            .chars
            .iter()
            .take(self.at)
            .filter(|c| **c == '\n')
            .count();
        u32::try_from(newlines)
            .unwrap_or(u32::MAX)
            .saturating_add(1)
    }

    /// Skips whitespace and comments.
    fn skip(&mut self) {
        loop {
            match (self.peek(), self.peek_at(1)) {
                (Some(c), _) if c.is_whitespace() => self.at = self.at.saturating_add(1),
                (Some('/'), Some('/')) => {
                    while let Some(c) = self.bump() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
                (Some('/'), Some('*')) => {
                    self.at = self.at.saturating_add(2);
                    while let Some(c) = self.bump() {
                        if c == '*' && self.peek() == Some('/') {
                            self.at = self.at.saturating_add(1);
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn string(&mut self, quote: char) -> Option<String> {
        let mut out = String::new();
        while let Some(c) = self.bump() {
            if c == '\\' {
                out.push(self.bump()?);
            } else if c == quote {
                return Some(out);
            } else if quote == '`' && c == '$' && self.peek() == Some('{') {
                // A template with a value in it is computed.
                return None;
            } else {
                out.push(c);
            }
        }
        None
    }

    /// Skips a value it can't read, to the `,` or closing bracket after it.
    fn skip_expression(&mut self) {
        let mut depth = 0_u32;
        while let Some(c) = self.peek() {
            match c {
                '"' | '\'' | '`' => {
                    let _ = self.bump();
                    let _skipped = self.string(c);
                    continue;
                }
                '(' | '{' | '[' => depth = depth.saturating_add(1),
                ')' | '}' | ']' => {
                    if depth == 0 {
                        return;
                    }
                    depth = depth.saturating_sub(1);
                }
                ',' if depth == 0 => return,
                _ => {}
            }
            self.at = self.at.saturating_add(1);
        }
    }

    fn value(&mut self) -> Value {
        self.skip();
        match self.peek() {
            Some('{') => {
                let _ = self.bump();
                self.object()
            }
            Some('[') => {
                let _ = self.bump();
                self.list()
            }
            Some(quote @ ('"' | '\'' | '`')) => {
                let _ = self.bump();
                if let Some(text) = self.string(quote) {
                    Value::Text(text)
                } else {
                    self.skip_expression();
                    Value::Computed
                }
            }
            Some(c) if c.is_ascii_digit() || c == '.' || c == '-' => {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                {
                    self.at = self.at.saturating_add(1);
                }
                let number: String = self
                    .chars
                    .get(start..self.at)
                    .map_or_default(|chars| chars.iter().collect());
                self.skip();
                if matches!(self.peek(), Some(',' | '}' | ']') | None) {
                    Value::Number(number)
                } else {
                    self.skip_expression();
                    Value::Computed
                }
            }
            _ => {
                self.skip_expression();
                Value::Computed
            }
        }
    }

    fn list(&mut self) -> Value {
        let mut items = Vec::new();
        loop {
            self.skip();
            match self.peek() {
                Some(']') => {
                    let _ = self.bump();
                    return Value::List(items);
                }
                Some(',') => {
                    let _ = self.bump();
                }
                None => return Value::List(items),
                Some(_) => items.push(self.value()),
            }
        }
    }

    fn key(&mut self) -> Option<String> {
        match self.peek()? {
            quote @ ('"' | '\'') => {
                let _ = self.bump();
                self.string(quote)
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' => {
                let mut key = String::new();
                while let Some(c) = self.peek() {
                    if c.is_alphanumeric() || c == '_' || c == '$' || c == '-' || c == '.' {
                        key.push(c);
                        self.at = self.at.saturating_add(1);
                    } else {
                        break;
                    }
                }
                Some(key)
            }
            _ => None,
        }
    }

    fn object(&mut self) -> Value {
        let mut entries = Vec::new();
        loop {
            self.skip();
            match self.peek() {
                Some('}') => {
                    let _ = self.bump();
                    return Value::Object(entries);
                }
                Some(',') => {
                    let _ = self.bump();
                    continue;
                }
                None => return Value::Object(entries),
                Some(_) => {}
            }
            let line = self.line();
            if self.peek() == Some('.') {
                // A spread: what it adds can't be known.
                self.skip_expression();
                entries.push(Entry {
                    key: "...".to_owned(),
                    value: Value::Computed,
                    line,
                });
                continue;
            }
            let Some(key) = self.key() else {
                self.skip_expression();
                continue;
            };
            self.skip();
            if self.peek() == Some(':') {
                let _ = self.bump();
                let value = self.value();
                entries.push(Entry { key, value, line });
            } else {
                // A shorthand `{ colors }` or a method: computed.
                self.skip_expression();
                entries.push(Entry {
                    key,
                    value: Value::Computed,
                    line,
                });
            }
        }
    }
}

/// The config's `theme` object, found where it's written as `theme:`, with
/// the line it's on. `Computed` when it isn't an object literal there.
pub(crate) fn theme_of(text: &str) -> Option<(Value, u32)> {
    let mut reader = Reader {
        chars: text.chars().collect(),
        at: 0,
    };
    // Find `theme` as a key: a word followed by `:`, outside strings and comments.
    loop {
        reader.skip();
        let c = reader.peek()?;
        if matches!(c, '"' | '\'' | '`') {
            let _ = reader.bump();
            let _skipped = reader.string(c);
            continue;
        }
        if c.is_alphabetic() {
            let before = reader
                .at
                .checked_sub(1)
                .and_then(|at| reader.chars.get(at).copied());
            let word = reader.key().unwrap_or_default();
            if word == "theme" && !before.is_some_and(|c| c.is_alphanumeric() || c == '.') {
                reader.skip();
                if reader.peek() == Some(':') {
                    let _ = reader.bump();
                    let line = reader.line();
                    return Some((reader.value(), line));
                }
            }
            continue;
        }
        let _ = reader.bump();
    }
}

impl Value {
    pub(crate) fn get(&self, key: &str) -> Option<&Entry> {
        match self {
            Self::Object(entries) => entries.iter().find(|entry| entry.key == key),
            Self::Text(_) | Self::Number(_) | Self::List(_) | Self::Computed => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_theme_object_and_marks_what_it_cant_read() {
        let (theme, line) = theme_of("// theme: 'no'\nmodule.exports = {\n  theme: {\n    colors: { brand: '#fff', ...other, 'a-b': [\"x\", 2], fn: () => ({}), tpl: `a${b}` },\n  },\n}").unwrap();
        assert_eq!(line, 3);
        let colors = &theme.get("colors").unwrap().value;
        let Value::Object(entries) = colors else {
            panic!("{colors:?}");
        };
        let keys: Vec<(&str, &Value)> = entries
            .iter()
            .map(|entry| (entry.key.as_str(), &entry.value))
            .collect();
        assert_eq!(
            keys,
            [
                ("brand", &Value::Text("#fff".to_owned())),
                ("...", &Value::Computed),
                (
                    "a-b",
                    &Value::List(vec![
                        Value::Text("x".to_owned()),
                        Value::Number("2".to_owned())
                    ])
                ),
                ("fn", &Value::Computed),
                ("tpl", &Value::Computed),
            ]
        );
        assert_eq!(entries[0].line, 4);
    }
}
