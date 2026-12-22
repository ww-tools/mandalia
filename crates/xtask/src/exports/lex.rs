//! A tokenizer just deep enough to tell names and brackets from comments and literals.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Ident(String),
    Punct(char),
    /// A string, character or number. Only a `#[path]` value is ever read.
    Lit(String),
}

pub(crate) struct Lexed {
    /// Each token with its line, counted from 1.
    pub tokens: Vec<(Tok, usize)>,
    /// Names written in code blocks of documentation comments. Documentation
    /// tests are built as crates of their own.
    pub doc_idents: Vec<String>,
}

fn is_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: usize,
    in_doc_block: bool,
    out: Lexed,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> char {
        self.chars.get(self.at + ahead).copied().unwrap_or('\0')
    }

    fn bump(&mut self) -> char {
        let c = self.peek(0);
        if c == '\n' {
            self.line += 1;
        }
        self.at += 1;
        c
    }

    fn done(&self) -> bool {
        self.at >= self.chars.len()
    }

    fn rest_of_line(&mut self) -> String {
        let mut text = String::new();
        while !self.done() && self.peek(0) != '\n' {
            text.push(self.bump());
        }
        text
    }

    fn line_comment(&mut self) {
        let text = self.rest_of_line();
        if let Some(doc) = text
            .strip_prefix("///")
            .or_else(|| text.strip_prefix("//!"))
        {
            self.doc_line(doc);
        }
    }

    /// One line of a documentation comment, without its comment marks.
    fn doc_line(&mut self, doc: &str) {
        if doc.trim_start().starts_with("```") {
            self.in_doc_block = !self.in_doc_block;
        } else if self.in_doc_block {
            let words = doc.split(|c: char| !is_part(c)).filter(|w| !w.is_empty());
            self.out.doc_idents.extend(words.map(str::to_string));
        }
    }

    fn block_comment(&mut self) {
        let start = self.at;
        self.past_block_comment();
        let text: String = self.chars[start..self.at].iter().collect();
        let doc = text.starts_with("/**") && !text.starts_with("/***") && text != "/**/";
        if doc || text.starts_with("/*!") {
            for line in text[3..].trim_end_matches("*/").lines() {
                let line = line.trim_start();
                self.doc_line(line.strip_prefix('*').unwrap_or(line));
            }
        }
    }

    fn past_block_comment(&mut self) {
        let mut depth = 0;
        while !self.done() {
            if self.peek(0) == '/' && self.peek(1) == '*' {
                depth += 1;
                self.at += 2;
            } else if self.peek(0) == '*' && self.peek(1) == '/' {
                depth -= 1;
                self.at += 2;
                if depth == 0 {
                    return;
                }
            } else {
                self.bump();
            }
        }
    }

    /// A quoted literal whose opening quote is next; `raw` ones have no escapes
    /// and close on the quote followed by `hashes` hash signs.
    fn quoted(&mut self, quote: char, raw: bool, hashes: usize) -> String {
        self.bump();
        let mut text = String::new();
        while !self.done() {
            let c = self.bump();
            if c == '\\' && !raw {
                text.push(self.bump());
            } else if c == quote && (0..hashes).all(|i| self.peek(i) == '#') {
                self.at += hashes;
                break;
            } else {
                text.push(c);
            }
        }
        text
    }

    /// `r"…"`, `r#"…"#`, `b"…"`, `br"…"`, `c"…"`, `b'…'`; `r#name` is a name.
    fn prefixed(&mut self, word: &str) -> Option<Tok> {
        let raw = word.ends_with('r');
        if !matches!(word, "r" | "b" | "br" | "c" | "cr") {
            return None;
        }
        let hashes = (0..).take_while(|i| self.peek(*i) == '#').count();
        if raw && self.peek(hashes) == '"' {
            self.at += hashes;
            return Some(Tok::Lit(self.quoted('"', true, hashes)));
        }
        if self.peek(0) == '"' || (word == "b" && self.peek(0) == '\'') {
            let quote = self.peek(0);
            return Some(Tok::Lit(self.quoted(quote, false, 0)));
        }
        None
    }

    fn word(&mut self) -> String {
        let mut word = String::new();
        while is_part(self.peek(0)) {
            word.push(self.bump());
        }
        word
    }

    fn next_token(&mut self) {
        let c = self.peek(0);
        let line = self.line;
        let token = if c.is_whitespace() {
            self.bump();
            return;
        } else if c == '/' && self.peek(1) == '/' {
            self.line_comment();
            return;
        } else if c == '/' && self.peek(1) == '*' {
            self.block_comment();
            return;
        } else if c == '"' {
            Tok::Lit(self.quoted('"', false, 0))
        } else if c == '\'' {
            // `'a'` and `'\n'` are characters; `'a` alone is a lifetime.
            if self.peek(1) == '\\' || self.peek(2) == '\'' {
                Tok::Lit(self.quoted('\'', false, 0))
            } else {
                self.bump();
                self.word();
                return;
            }
        } else if is_start(c) {
            let word = self.word();
            match self.prefixed(&word) {
                Some(literal) => literal,
                None if word == "r" && self.peek(0) == '#' && is_start(self.peek(1)) => {
                    self.bump();
                    Tok::Ident(self.word())
                }
                None => Tok::Ident(word),
            }
        } else if c.is_ascii_digit() {
            Tok::Lit(self.word())
        } else {
            Tok::Punct(self.bump())
        };
        self.out.tokens.push((token, line));
    }
}

pub(crate) fn lex(text: &str) -> Lexed {
    let mut lexer = Lexer {
        chars: text.chars().collect(),
        at: 0,
        line: 1,
        in_doc_block: false,
        out: Lexed {
            tokens: Vec::new(),
            doc_idents: Vec::new(),
        },
    };
    while !lexer.done() {
        lexer.next_token();
    }
    lexer.out
}
