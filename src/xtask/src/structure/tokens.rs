//! A small lexer for Rust, TypeScript, and JSON. The source checks work on tokens so that comments and
//! string contents are never mistaken for code.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Rust,
    TypeScript,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Word,
    /// The text is the content without quotes.
    Text,
    Number,
    Punctuation,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    pub line: usize,
}

impl Token {
    /// True for the word or punctuation `text`, never for a string with the same content.
    pub fn is(&self, text: &str) -> bool {
        self.kind != Kind::Text && self.text == text
    }
}

/// Longest first, so that a prefix never wins.
const OPERATORS: [&str; 22] = [
    ">>>=", "===", "!==", "...", ">>>", "<<=", ">>=", "==", "!=", "<=", ">=", "=>", "->", "::",
    "&&", "||", "<<", ">>", "??", "?.", "+=", "-=",
];

pub fn lex(source: &str, language: Language) -> Vec<Token> {
    let mut lexer = Lexer {
        characters: source.chars().collect(),
        position: 0,
        line: 1,
        language,
        tokens: Vec::new(),
    };
    lexer.run(None);
    lexer.tokens
}

struct Lexer {
    characters: Vec<char>,
    position: usize,
    line: usize,
    language: Language,
    tokens: Vec<Token>,
}

impl Lexer {
    fn peek(&self, offset: usize) -> char {
        *self.characters.get(self.position + offset).unwrap_or(&'\0')
    }

    fn bump(&mut self) -> char {
        let character = self.peek(0);
        self.position += 1;
        if character == '\n' {
            self.line += 1;
        }
        character
    }

    fn done(&self) -> bool {
        self.position >= self.characters.len()
    }

    fn push(&mut self, kind: Kind, text: String, line: usize) {
        self.tokens.push(Token { kind, text, line });
    }

    fn word(&mut self) -> String {
        let mut word = String::new();
        while self.peek(0).is_alphanumeric() || matches!(self.peek(0), '_' | '$') {
            word.push(self.bump());
        }
        word
    }

    /// Lexes to the end, or to the `}` that closes a template interpolation.
    fn run(&mut self, closing: Option<char>) {
        let mut depth = 0usize;
        while !self.done() {
            let (character, next, line) = (self.peek(0), self.peek(1), self.line);
            if character.is_whitespace() {
                self.bump();
            } else if character == '/' && next == '/' {
                while !self.done() && self.peek(0) != '\n' {
                    self.bump();
                }
            } else if character == '/' && next == '*' {
                self.block_comment();
            } else if character == '"'
                || (character == '\'' && self.language == Language::TypeScript)
            {
                self.bump();
                let text = self.quoted(character);
                self.push(Kind::Text, text, line);
            } else if character == '\'' {
                self.character_or_lifetime();
            } else if character == '`' && self.language == Language::TypeScript {
                self.template();
            } else if character == '/'
                && self.language == Language::TypeScript
                && self.expects_value()
            {
                self.regular_expression();
            } else if character.is_ascii_digit() {
                let mut number = self.word();
                if self.peek(0) == '.' && self.peek(1).is_ascii_digit() {
                    self.bump();
                    number = format!("{number}.{}", self.word());
                }
                self.push(Kind::Number, number, line);
            } else if character.is_alphabetic() || matches!(character, '_' | '$') {
                self.word_or_raw_string();
            } else {
                if closing == Some('}') && character == '}' && depth == 0 {
                    self.bump();
                    return;
                }
                match character {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                let operator = OPERATORS
                    .iter()
                    .find(|operator| operator.chars().enumerate().all(|(i, c)| self.peek(i) == c));
                let text = match operator {
                    Some(operator) => (0..operator.len()).map(|_| self.bump()).collect(),
                    None => self.bump().to_string(),
                };
                self.push(Kind::Punctuation, text, line);
            }
        }
    }

    fn block_comment(&mut self) {
        let mut depth = 0usize;
        while !self.done() {
            if self.peek(0) == '/'
                && self.peek(1) == '*'
                && (depth == 0 || self.language == Language::Rust)
            {
                depth += 1;
                self.position += 2;
            } else if self.peek(0) == '*' && self.peek(1) == '/' {
                depth -= 1;
                self.position += 2;
                if depth == 0 {
                    return;
                }
            } else {
                self.bump();
            }
        }
    }

    fn quoted(&mut self, quote: char) -> String {
        let mut text = String::new();
        while !self.done() {
            let character = self.bump();
            if character == quote {
                break;
            }
            text.push(character);
            if character == '\\' {
                text.push(self.bump());
            }
        }
        text
    }

    fn character_or_lifetime(&mut self) {
        let line = self.line;
        self.bump();
        if self.peek(0) == '\\' || self.peek(1) == '\'' {
            let text = self.quoted('\'');
            self.push(Kind::Text, text, line);
        }
        // Otherwise it is a lifetime, and the following word is lexed as usual.
    }

    fn word_or_raw_string(&mut self) {
        let line = self.line;
        let word = self.word();
        let raw = self.language == Language::Rust && matches!(word.as_str(), "r" | "br" | "cr");
        if raw && matches!(self.peek(0), '"' | '#') {
            let mut hashes = 0;
            while self.peek(hashes) == '#' {
                hashes += 1;
            }
            if self.peek(hashes) == '"' {
                self.position += hashes + 1;
                let mut text = String::new();
                while !self.done()
                    && !(self.peek(0) == '"' && (1..=hashes).all(|i| self.peek(i) == '#'))
                {
                    text.push(self.bump());
                }
                self.position += hashes + 1;
                self.push(Kind::Text, text, line);
                return;
            }
        }
        self.push(Kind::Word, word, line);
    }

    /// A template without interpolation is one string; interpolated code is lexed in parentheses.
    fn template(&mut self) {
        let line = self.line;
        self.bump();
        let mut text = String::new();
        while !self.done() {
            match self.bump() {
                '`' => break,
                '\\' => {
                    text.push('\\');
                    text.push(self.bump());
                }
                '$' if self.peek(0) == '{' => {
                    self.bump();
                    self.push(Kind::Punctuation, "(".into(), self.line);
                    self.run(Some('}'));
                    self.push(Kind::Punctuation, ")".into(), self.line);
                }
                character => text.push(character),
            }
        }
        self.push(Kind::Text, text, line);
    }

    /// Whether a `/` at this point starts a regular expression and not a division.
    fn expects_value(&self) -> bool {
        self.tokens.last().is_none_or(|token| match token.kind {
            Kind::Punctuation => !matches!(token.text.as_str(), ")" | "]" | "}" | "<"),
            Kind::Word => matches!(token.text.as_str(), "return" | "typeof" | "case"),
            Kind::Text | Kind::Number => false,
        })
    }

    fn regular_expression(&mut self) {
        let line = self.line;
        self.bump();
        let mut in_class = false;
        while !self.done() && self.peek(0) != '\n' {
            match self.bump() {
                '\\' => {
                    self.bump();
                }
                '[' => in_class = true,
                ']' => in_class = false,
                '/' if !in_class => break,
                _ => {}
            }
        }
        self.word();
        self.push(Kind::Punctuation, "/regex/".into(), line);
    }
}

/// Index of the bracket that closes the one at `open`, or the last token when it is not closed.
pub fn closing(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if token.is("(") || token.is("[") || token.is("{") {
            depth += 1;
        } else if token.is(")") || token.is("]") || token.is("}") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index;
            }
        }
    }
    tokens.len().saturating_sub(1)
}

/// True when the tokens starting at `index` are exactly `expected`.
pub fn follows(tokens: &[Token], index: usize, expected: &[&str]) -> bool {
    expected
        .iter()
        .enumerate()
        .all(|(i, text)| tokens.get(index + i).is_some_and(|token| token.is(text)))
}
