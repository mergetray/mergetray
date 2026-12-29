//! Whether a TypeScript or JSX module reads as whole, not cut off partway
//! while an agent writes it. A light scan, not a parser: it follows strings,
//! template literals, comments, regular expressions and JSX (tags, text and
//! `{}` expressions), so brackets and quotes in JSX text or a string don't
//! count, and the module must end outside all of them and not on a token that
//! waits for more (`=>`, `=`, `,`, `const Name`).

/// What the scan is inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// Code inside `(`, `[` or `{`, closed by this.
    Code(char),
    /// A template literal's text.
    Template,
    /// A template literal's `${` expression.
    TemplateExpr,
    /// A `{` expression in JSX: an attribute's value or a child.
    JsxExpr,
    /// A JSX tag, `<Tag ...` or `</Tag`.
    JsxTag { closing: bool },
    /// A JSX element's children, between its tags.
    JsxChildren,
}

/// The last thing read in code.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// An operator or an opening bracket, which waits for what follows.
    Punct(String),
    /// A name or keyword.
    Word(String),
    /// A whole value: a literal, a closed bracket, a JSX element.
    Value,
}

/// Keywords after which an expression starts, so `<` opens JSX and `/` a
/// regular expression.
const EXPRESSION_KEYWORDS: &[&str] = &[
    "return",
    "yield",
    "await",
    "default",
    "case",
    "else",
    "do",
    "typeof",
    "void",
    "delete",
    "in",
    "of",
    "throw",
    "new",
    "instanceof",
];

/// Keywords a module can't end on.
const DANGLING_KEYWORDS: &[&str] = &[
    "export",
    "import",
    "from",
    "const",
    "let",
    "var",
    "function",
    "class",
    "interface",
    "type",
    "enum",
    "return",
    "new",
    "typeof",
    "keyof",
    "await",
    "yield",
    "async",
    "as",
    "satisfies",
    "extends",
    "implements",
    "in",
    "of",
    "instanceof",
    "default",
    "case",
    "if",
    "else",
    "while",
    "for",
    "do",
    "throw",
    "delete",
    "void",
];

/// Keywords that need more than the one name after them: `const Name` has no
/// value yet, `function Name` no body.
const DECLARING_KEYWORDS: &[&str] = &[
    "const",
    "let",
    "var",
    "function",
    "class",
    "interface",
    "type",
    "enum",
    "import",
];

/// Operators longer than one character, longest first.
const OPERATORS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "**", "<<", ">>",
];

/// Whether `source` reads as a whole module.
pub(crate) fn is_whole_module(source: &str) -> bool {
    Scanner {
        chars: source.chars().collect(),
        at: 0,
        stack: Vec::new(),
        last: None,
        before_last: None,
        angles: 0,
    }
    .run()
}

struct Scanner {
    chars: Vec<char>,
    at: usize,
    stack: Vec<Frame>,
    last: Option<Token>,
    before_last: Option<Token>,
    /// Type arguments' `<` read in code (`Name<`, no space) and not yet
    /// matched by a `>`, so the `>` that closes them
    /// (`ComponentProps<typeof Button>`) reads as a whole value. Starts over
    /// at each `;`.
    angles: usize,
}

impl Scanner {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at.saturating_add(ahead)).copied()
    }

    fn advance(&mut self, by: usize) {
        self.at = self.at.saturating_add(by);
    }

    fn push(&mut self, token: Token) {
        self.before_last = self.last.take();
        self.last = Some(token);
    }

    /// Back in code after JSX or a template literal: a whole value.
    fn resume_code(&mut self) {
        self.push(Token::Value);
    }

    /// Entering code from JSX or a template literal: an expression starts.
    fn start_expression(&mut self, opener: &str) {
        self.before_last = None;
        self.last = Some(Token::Punct(opener.to_owned()));
    }

    fn run(mut self) -> bool {
        while let Some(letter) = self.peek(0) {
            let read = match self.stack.last().copied() {
                None | Some(Frame::Code(_) | Frame::TemplateExpr | Frame::JsxExpr) => {
                    self.code(letter)
                }
                Some(Frame::Template) => self.template(letter),
                Some(Frame::JsxTag { closing }) => self.jsx_tag(letter, closing),
                Some(Frame::JsxChildren) => {
                    self.jsx_children(letter);
                    true
                }
            };
            if !read {
                return false;
            }
        }
        self.stack.is_empty() && !self.dangling()
    }

    /// Whether the module ends on something waiting for more.
    fn dangling(&self) -> bool {
        let waits = |token: &Token, keywords: &[&str]| match token {
            Token::Punct(punct) => punct != ";",
            Token::Word(word) => keywords.contains(&word.as_str()),
            Token::Value => false,
        };
        match &self.last {
            None => true,
            Some(last) => {
                waits(last, DANGLING_KEYWORDS)
                    || (matches!(last, Token::Word(_))
                        && self.before_last.as_ref().is_some_and(|before| {
                            matches!(before, Token::Word(word) if DECLARING_KEYWORDS.contains(&word.as_str()))
                        }))
            }
        }
    }

    /// Whether what comes next starts an expression, so `<` is JSX and `/` a
    /// regular expression rather than less-than and division.
    fn expression_position(&self) -> bool {
        match &self.last {
            None | Some(Token::Punct(_)) => true,
            Some(Token::Word(word)) => EXPRESSION_KEYWORDS.contains(&word.as_str()),
            Some(Token::Value) => false,
        }
    }

    /// Reads one thing in code. `false` when the source can't be whole.
    fn code(&mut self, letter: char) -> bool {
        let next = self.peek(1);
        match letter {
            _ if letter.is_whitespace() => self.advance(1),
            '/' if next == Some('/') => self.line_comment(),
            '/' if next == Some('*') => return self.block_comment(),
            '\'' | '"' => {
                if !self.string(letter) {
                    return false;
                }
                self.push(Token::Value);
            }
            '`' => {
                self.advance(1);
                self.stack.push(Frame::Template);
            }
            '/' if self.expression_position() => {
                if !self.regex() {
                    return false;
                }
                self.push(Token::Value);
            }
            '<' if self.expression_position()
                && next.is_some_and(|next| {
                    next == '>' || next.is_alphabetic() || next == '_' || next == '$'
                }) =>
            {
                self.advance(1);
                if self.type_parameters() {
                    self.angles = self.angles.saturating_add(1);
                    self.push(Token::Punct("<".to_owned()));
                } else {
                    self.stack.push(Frame::JsxTag { closing: false });
                }
            }
            '(' | '[' | '{' => {
                let close = match letter {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                self.advance(1);
                self.stack.push(Frame::Code(close));
                self.push(Token::Punct(letter.to_string()));
            }
            ')' | ']' | '}' => return self.close(letter),
            _ if letter.is_alphabetic() || letter == '_' || letter == '$' => {
                let word =
                    self.take_while(|each| each.is_alphanumeric() || each == '_' || each == '$');
                if word == "const" && self.last == Some(Token::Word("as".to_owned())) {
                    // `as const` is a whole type.
                    self.push(Token::Value);
                } else {
                    self.push(Token::Word(word));
                }
            }
            _ if letter.is_ascii_digit() => {
                let _number =
                    self.take_while(|each| each.is_alphanumeric() || each == '.' || each == '_');
                self.push(Token::Value);
            }
            _ => {
                let operator = OPERATORS
                    .iter()
                    .find(|operator| {
                        operator
                            .chars()
                            .enumerate()
                            .all(|(ahead, wanted)| self.peek(ahead) == Some(wanted))
                    })
                    .map_or_else(|| letter.to_string(), |operator| (*operator).to_owned());
                // Type arguments follow their name with no space, `Name<`;
                // a comparison's `a < b` doesn't count as one.
                let after_name = matches!(self.last, Some(Token::Word(_)))
                    && self
                        .at
                        .checked_sub(1)
                        .and_then(|before| self.chars.get(before))
                        .is_some_and(|before| {
                            before.is_alphanumeric() || *before == '_' || *before == '$'
                        });
                self.advance(operator.chars().count());
                let closes = match operator.as_str() {
                    ">" => 1,
                    ">>" => 2,
                    ">>>" => 3,
                    _ => 0,
                };
                match operator.as_str() {
                    "++" | "--" => self.push(Token::Value),
                    _ if closes > 0 && self.angles >= closes => {
                        self.angles = self.angles.saturating_sub(closes);
                        self.push(Token::Value);
                    }
                    "<" if after_name => {
                        self.angles = self.angles.saturating_add(1);
                        self.push(Token::Punct(operator));
                    }
                    ";" => {
                        self.angles = 0;
                        self.push(Token::Punct(operator));
                    }
                    _ => self.push(Token::Punct(operator)),
                }
            }
        }
        true
    }

    /// Whether the `<` just read opens a generic's type parameters,
    /// `<T extends ...>`, rather than a tag: one name, then `extends` and
    /// something other than an attribute's `=` or the tag's end.
    fn type_parameters(&self) -> bool {
        let mut ahead = 0;
        let name = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '$';
        while self.peek(ahead).is_some_and(name) {
            ahead = ahead.saturating_add(1);
        }
        let spaces = |ahead: &mut usize| {
            let from = *ahead;
            while self.peek(*ahead).is_some_and(char::is_whitespace) {
                *ahead = ahead.saturating_add(1);
            }
            *ahead > from
        };
        if ahead == 0 || !spaces(&mut ahead) {
            return false;
        }
        for wanted in "extends".chars() {
            if self.peek(ahead) != Some(wanted) {
                return false;
            }
            ahead = ahead.saturating_add(1);
        }
        spaces(&mut ahead)
            && self
                .peek(ahead)
                .is_some_and(|next| !matches!(next, '=' | '>' | '/'))
    }

    /// Closes the innermost bracket, `${` or JSX `{`.
    fn close(&mut self, letter: char) -> bool {
        self.advance(1);
        match self.stack.last().copied() {
            Some(Frame::Code(close)) if close == letter => {
                let _closed = self.stack.pop();
                self.push(Token::Value);
                true
            }
            Some(Frame::TemplateExpr | Frame::JsxExpr) if letter == '}' => {
                let _closed = self.stack.pop();
                true
            }
            None
            | Some(
                Frame::Code(_)
                | Frame::TemplateExpr
                | Frame::JsxExpr
                | Frame::Template
                | Frame::JsxTag { .. }
                | Frame::JsxChildren,
            ) => false,
        }
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) -> String {
        let mut taken = String::new();
        while let Some(letter) = self.peek(0).filter(|letter| keep(*letter)) {
            taken.push(letter);
            self.advance(1);
        }
        taken
    }

    fn line_comment(&mut self) {
        while self.peek(0).is_some_and(|letter| letter != '\n') {
            self.advance(1);
        }
    }

    /// Skips `/* ... */`; `false` when it never closes.
    fn block_comment(&mut self) -> bool {
        self.advance(2);
        loop {
            match (self.peek(0), self.peek(1)) {
                (None, _) => return false,
                (Some('*'), Some('/')) => {
                    self.advance(2);
                    return true;
                }
                (Some(_), _) => self.advance(1),
            }
        }
    }

    /// A `'` or `"` string in code; `false` when it never closes or runs past
    /// its line.
    fn string(&mut self, quote: char) -> bool {
        self.advance(1);
        loop {
            match self.peek(0) {
                None | Some('\n') => return false,
                Some('\\') => self.advance(2),
                Some(letter) => {
                    self.advance(1);
                    if letter == quote {
                        return true;
                    }
                }
            }
        }
    }

    /// A regular expression literal and its flags; `false` when it never
    /// closes on its line.
    fn regex(&mut self) -> bool {
        self.advance(1);
        let mut in_class = false;
        loop {
            match self.peek(0) {
                None | Some('\n') => return false,
                Some('\\') => self.advance(2),
                Some(letter) => {
                    self.advance(1);
                    match letter {
                        '[' => in_class = true,
                        ']' => in_class = false,
                        '/' if !in_class => break,
                        _ => {}
                    }
                }
            }
        }
        let _flags = self.take_while(char::is_alphanumeric);
        true
    }

    fn template(&mut self, letter: char) -> bool {
        match letter {
            '\\' => self.advance(2),
            '`' => {
                self.advance(1);
                let _closed = self.stack.pop();
                self.resume_code();
            }
            '$' if self.peek(1) == Some('{') => {
                self.advance(2);
                self.stack.push(Frame::TemplateExpr);
                self.start_expression("${");
            }
            _ => self.advance(1),
        }
        true
    }

    /// Reads one thing in a JSX tag. `false` when the source can't be whole.
    fn jsx_tag(&mut self, letter: char, closing: bool) -> bool {
        let next = self.peek(1);
        match letter {
            '{' => {
                self.advance(1);
                self.stack.push(Frame::JsxExpr);
                self.start_expression("{");
            }
            '\'' | '"' => {
                // Attribute strings have no escapes and may span lines.
                self.advance(1);
                loop {
                    match self.peek(0) {
                        None => return false,
                        Some(each) => {
                            self.advance(1);
                            if each == letter {
                                break;
                            }
                        }
                    }
                }
            }
            '/' if next == Some('*') => return self.block_comment(),
            '/' if next == Some('/') => self.line_comment(),
            '/' if next == Some('>') && !closing => {
                self.advance(2);
                let _tag = self.stack.pop();
                self.element_closed();
            }
            '>' => {
                self.advance(1);
                let _tag = self.stack.pop();
                if closing {
                    if self.stack.pop() != Some(Frame::JsxChildren) {
                        return false;
                    }
                    self.element_closed();
                } else {
                    self.stack.push(Frame::JsxChildren);
                }
            }
            // `<T,>`: a generic's type parameters, not a tag.
            ',' if !closing => {
                let _tag = self.stack.pop();
                self.angles = self.angles.saturating_add(1);
                self.push(Token::Punct("<".to_owned()));
            }
            _ => self.advance(1),
        }
        true
    }

    /// A whole element has been read: the parent's children go on, or code
    /// resumes with it as a value.
    fn element_closed(&mut self) {
        if self.stack.last() != Some(&Frame::JsxChildren) {
            self.resume_code();
        }
    }

    fn jsx_children(&mut self, letter: char) {
        match letter {
            '{' => {
                self.advance(1);
                self.stack.push(Frame::JsxExpr);
                self.start_expression("{");
            }
            '<' if self.peek(1) == Some('/') => {
                self.advance(2);
                self.stack.push(Frame::JsxTag { closing: true });
            }
            '<' => {
                self.advance(1);
                self.stack.push(Frame::JsxTag { closing: false });
            }
            _ => self.advance(1),
        }
    }
}
