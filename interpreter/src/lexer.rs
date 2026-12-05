//! Splits source text into tokens and applies the line-end rule.
//!
//! Line-end rule: a line end terminates the statement. Three exceptions: inside `(` or `[`,
//! when the line ends with an operator, a comma, a dot or an opening bracket, and when the
//! next line starts with a dot, the statement continues on the next line.

use crate::ast::{Letter, Spec};
use crate::diag::{Diag, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(u64),
    /// A fractional number as written, without the `_`: `1.5`, `2e-3`.
    Float(String),
    Str(String),
    Char(char),
    Interp(Vec<Part>),
    Ident(String),

    Var,
    If,
    Else,
    While,
    For,
    In,
    Return,
    Break,
    Continue,
    True,
    False,
    Null,
    Is,
    /// `or`: joins the patterns of an arm.
    Or,
    New,
    Read,
    Ref,
    Public,
    Readonly,
    Use,
    Struct,
    Enum,
    Match,
    Try,

    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Dot,
    DotDot,
    /// `..=`: a range that takes its end too, in a pattern.
    DotDotEq,

    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Assign,
    FatArrow,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Question,
    QuestionQuestion,
    Amp,
    Pipe,
    Caret,
    Tilde,
    /// `<<`. There is no token for `>>`: inside a type, `List<List<int>>` ends with two `>`,
    /// so the parser reads two `>` with nothing between them as the shift.
    Shl,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,

    Newline,
    Eof,
    /// Where a file that does not read had text no token could be made of, and what was wrong
    /// with it, by its number among the mistakes of the lexer (`lex_all`, choice 2516).
    Broken(usize),
}

/// A piece of `$"..."`: plain text, or the source range of an expression inside `{ }`.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    /// The code of a value, and what is written after it (`,8`, `:X2`).
    Code(Span, Option<Spec>),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

impl Tok {
    /// A line ending with this token continues on the next line.
    pub fn continues_line(&self) -> bool {
        matches!(
            self,
            Tok::Comma
                | Tok::Dot
                | Tok::DotDot
                | Tok::DotDotEq
                | Tok::Or
                | Tok::Plus
                | Tok::Minus
                | Tok::Star
                | Tok::Slash
                | Tok::Percent
                | Tok::Assign
                | Tok::FatArrow
                | Tok::PlusEq
                | Tok::MinusEq
                | Tok::StarEq
                | Tok::SlashEq
                | Tok::PercentEq
                | Tok::Eq
                | Tok::Ne
                | Tok::Lt
                | Tok::Le
                | Tok::Gt
                | Tok::Ge
                | Tok::AndAnd
                | Tok::OrOr
                | Tok::Bang
                | Tok::QuestionQuestion
                | Tok::Question
                | Tok::Colon
                | Tok::Amp
                | Tok::Pipe
                | Tok::Caret
                | Tok::Tilde
                | Tok::Shl
                | Tok::AmpEq
                | Tok::PipeEq
                | Tok::CaretEq
                | Tok::ShlEq
                | Tok::ShrEq
                | Tok::LParen
                | Tok::LBracket
                | Tok::LBrace
        )
    }

    /// A word of the language that has a token of its own (`read`, `match`), not a name.
    pub fn is_word(&self) -> bool {
        matches!(
            self,
            Tok::Var
                | Tok::If
                | Tok::Else
                | Tok::While
                | Tok::For
                | Tok::In
                | Tok::Return
                | Tok::Break
                | Tok::Continue
                | Tok::True
                | Tok::False
                | Tok::Null
                | Tok::Is
                | Tok::Or
                | Tok::New
                | Tok::Read
                | Tok::Ref
                | Tok::Public
                | Tok::Readonly
                | Tok::Use
                | Tok::Struct
                | Tok::Enum
                | Tok::Match
                | Tok::Try
        )
    }

    pub fn describe(&self) -> String {
        match self {
            Tok::Int(v) => format!("`{v}`"),
            Tok::Float(text) => format!("`{text}`"),
            Tok::Str(_) | Tok::Interp(_) => "a string".to_string(),
            Tok::Char(_) => "a character".to_string(),
            Tok::Ident(name) => format!("`{name}`"),
            Tok::Newline => "end of line".to_string(),
            Tok::Eof => "end of file".to_string(),
            Tok::Broken(_) => "text that could not be read".to_string(),
            other => format!("`{}`", other.text()),
        }
    }

    fn text(&self) -> &'static str {
        match self {
            Tok::Var => "var",
            Tok::If => "if",
            Tok::Else => "else",
            Tok::While => "while",
            Tok::For => "for",
            Tok::In => "in",
            Tok::Return => "return",
            Tok::Break => "break",
            Tok::Continue => "continue",
            Tok::True => "true",
            Tok::False => "false",
            Tok::Null => "null",
            Tok::Is => "is",
            Tok::Or => "or",
            Tok::New => "new",
            Tok::Read => "read",
            Tok::Ref => "ref",
            Tok::Public => "public",
            Tok::Readonly => "readonly",
            Tok::Use => "use",
            Tok::Struct => "struct",
            Tok::Enum => "enum",
            Tok::Match => "match",
            Tok::Try => "try",
            Tok::FatArrow => "=>",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::Comma => ",",
            Tok::Colon => ":",
            Tok::Dot => ".",
            Tok::DotDot => "..",
            Tok::DotDotEq => "..=",
            Tok::Plus => "+",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::Slash => "/",
            Tok::Percent => "%",
            Tok::Assign => "=",
            Tok::PlusEq => "+=",
            Tok::MinusEq => "-=",
            Tok::StarEq => "*=",
            Tok::SlashEq => "/=",
            Tok::PercentEq => "%=",
            Tok::Eq => "==",
            Tok::Ne => "!=",
            Tok::Lt => "<",
            Tok::Le => "<=",
            Tok::Gt => ">",
            Tok::Ge => ">=",
            Tok::AndAnd => "&&",
            Tok::OrOr => "||",
            Tok::Bang => "!",
            Tok::Question => "?",
            Tok::QuestionQuestion => "??",
            Tok::Amp => "&",
            Tok::Pipe => "|",
            Tok::Caret => "^",
            Tok::Tilde => "~",
            Tok::Shl => "<<",
            Tok::AmpEq => "&=",
            Tok::PipeEq => "|=",
            Tok::CaretEq => "^=",
            Tok::ShlEq => "<<=",
            Tok::ShrEq => ">>=",
            _ => "",
        }
    }
}

/// Tokenizes `range`. `nested` is for an expression inside `$"..."`, where line ends
/// carry no meaning.
pub fn lex(src: &str, range: Span, nested: bool) -> Result<Vec<Token>, Diag> {
    let mut lexer = Lexer::new(src, range, nested, None);
    lexer.run()?;
    Ok(lexer.toks)
}

/// Tokenizes a file that may not read, for the parser to tell every mistake it has (choices
/// 2516-2518): what `lex` gives up to the first mistake, and after it what can be read again.
/// Text that makes no token is told, kept as a `Tok::Broken` where it starts, and passed over
/// to the end of its line. After `after`, the place of the first mistake found in the file,
/// or after the first such text, a line written no further right than the line that opened a
/// `(` or a `[` still open is taken to begin after it, as though it were closed: one that is
/// never closed then leaves the lines after it apart. Before that place the tokens are those
/// of `lex`.
pub fn lex_all(src: &str, range: Span, after: Option<usize>) -> (Vec<Token>, Vec<Diag>) {
    let mut lexer = Lexer::new(src, range, false, Some(after.unwrap_or(usize::MAX)));
    while let Err(wrong) = lexer.run() {
        // The mistake is kept where the token it is in starts: a mistake in a raw text is in a
        // line of it, which may stand at the start of a line, where a declaration would. What is
        // read next is the line after the one the mistake ends in, and the lines of the raw text
        // before it are passed over with it.
        let at = lexer.token.min(wrong.span.start).max(lexer.toks.last().map_or(range.start, |last| last.span.end));
        if let Some(after) = &mut lexer.after {
            *after = (*after).min(wrong.span.start);
        }
        lexer.pos = lexer.pos.max(wrong.span.end).max(at).min(range.end);
        lexer.toks.push(Token { tok: Tok::Broken(lexer.wrong.len()), span: Span::new(at, at) });
        lexer.wrong.push(wrong);
        while lexer.at(0).is_some_and(|c| c != b'\n') {
            lexer.pos += 1;
        }
    }
    (lexer.toks, lexer.wrong)
}

/// What holds a character that is not code: a comment, a text or a character in quotes (which
/// take an escape), a raw text, and a raw text with `$` in front, which takes a value.
#[derive(Clone, Copy)]
enum Held {
    Comment,
    Text,
    Raw,
    RawWithValues,
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    end: usize,
    toks: Vec<Token>,
    /// Open brackets; the innermost one decides whether a line end is significant.
    nest: Vec<Tok>,
    nested: bool,
    /// Reading a file that may not read (`lex_all`): the place after which a line written no
    /// further right than the line of an open bracket closes it.
    after: Option<usize>,
    /// How far right the line that opened each of `nest` starts, kept only by `lex_all`.
    indents: Vec<usize>,
    /// The mistakes `lex_all` found, each kept where it was as a `Tok::Broken`.
    wrong: Vec<Diag>,
    /// Where the token being read starts.
    token: usize,
    /// The start of the last line `indent_of` looked at, and how far it looked: the text is read
    /// forward, so a long line is not searched again for each bracket opened in it.
    line: (usize, usize),
    /// The last run of blank and comment lines `next_code` passed over: from where it looked,
    /// the first character of code after it and the start of that character's line. Each line
    /// end of the run looks ahead to the same place, so the run is read once and not once for
    /// each of its lines.
    ahead: (usize, usize, usize),
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, range: Span, nested: bool, after: Option<usize>) -> Self {
        Lexer { src, bytes: src.as_bytes(), pos: range.start, end: range.end, toks: Vec::new(), nest: Vec::new(), nested, after, indents: Vec::new(), wrong: Vec::new(), token: range.start, line: (0, 0), ahead: (usize::MAX, 0, 0) }
    }

    /// How far right the line `at` is in starts: the spaces and tabs before its first character.
    fn indent_of(&mut self, at: usize) -> usize {
        let (known, looked) = self.line;
        let from = if looked <= at { looked } else { 0 };
        let start = self.bytes[from..at].iter().rposition(|&c| c == b'\n').map_or(if from == 0 { 0 } else { known }, |line| from + line + 1);
        self.line = (start, at);
        self.bytes[start..].iter().take_while(|&&c| c == b' ' || c == b'\t').count()
    }

    /// In a file being read for all its mistakes, past the first: the brackets the next line
    /// closes by being written no further right than the lines that opened them (choice 2518).
    fn close_by_line(&mut self) {
        let Some(after) = self.after else { return };
        if self.nest.is_empty() {
            return;
        }
        // The first character of the next line that holds code.
        let (i, line) = self.next_code();
        if i >= self.end || i <= after || matches!(self.bytes[i], b')' | b']' | b'}' | b'.') {
            return;
        }
        let indent = self.bytes[line..i].iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        if indent != i - line {
            return;
        }
        while self.indents.last().is_some_and(|&opened| opened >= indent) {
            self.indents.pop();
            self.nest.pop();
        }
    }
    /// Bytes of the character at the current position (1 at the end of the source).
    fn char_len(&self) -> usize {
        self.at(0).map_or(1, utf8_len)
    }

    fn at(&self, offset: usize) -> Option<u8> {
        let i = self.pos + offset;
        if i < self.end {
            Some(self.bytes[i])
        } else {
            None
        }
    }

    fn push(&mut self, tok: Tok, start: usize) {
        self.toks.push(Token { tok, span: Span::new(start, self.pos) });
    }

    fn run(&mut self) -> Result<(), Diag> {
        while let Some(c) = self.at(0) {
            let start = self.pos;
            self.token = start;
            match c {
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'\n' => {
                    self.pos += 1;
                    self.newline(start);
                }
                b'/' if self.at(1) == Some(b'/') => {
                    // The comment is passed over whole, and read again only when a byte of it
                    // starts a character as those that turn the text start.
                    let rest = &self.bytes[self.pos..self.end];
                    let rest = &rest[..rest.iter().position(|&byte| byte == b'\n').unwrap_or(rest.len())];
                    if rest.contains(&0xE2) {
                        for (at, byte) in rest.iter().enumerate() {
                            if *byte == 0xE2 {
                                self.pos = start + at;
                                self.no_turn(Held::Comment)?;
                            }
                        }
                    }
                    self.pos = start + rest.len();
                }
                b'0'..=b'9' => self.number()?,
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.word(),
                b'"' if self.quotes_at(self.pos) >= 3 => self.raw(start, false)?,
                b'$' if self.quotes_at(self.pos + 1) >= 3 => {
                    self.pos += 1;
                    self.raw(start, true)?
                }
                b'"' => {
                    self.pos += 1;
                    let text = self.string_body(start)?;
                    self.push(Tok::Str(text), start);
                }
                b'$' if self.at(1) == Some(b'"') => self.interpolated()?,
                b'\'' => self.character()?,
                _ => self.punct()?,
            }
        }
        let end = self.end;
        self.toks.push(Token { tok: Tok::Eof, span: Span::new(end, end) });
        Ok(())
    }

    fn newline(&mut self, start: usize) {
        self.close_by_line();
        let significant = !self.nested && matches!(self.nest.last(), None | Some(Tok::LBrace));
        if !significant || self.next_line_starts_with_dot() {
            return;
        }
        if let Some(last) = self.toks.last() {
            if last.tok != Tok::Newline && !last.tok.continues_line() {
                self.toks.push(Token { tok: Tok::Newline, span: Span::new(start, start + 1) });
            }
        }
    }

    /// A line starting with `.` continues the previous one, so method chains can be
    /// written one call per line.
    fn next_line_starts_with_dot(&mut self) -> bool {
        let (i, _) = self.next_code();
        i < self.end && self.bytes[i] == b'.' && self.bytes.get(i + 1) != Some(&b'.')
    }

    /// The first character of code from the start of a line on, past blank lines and comments
    /// (`self.end` when there is none), and the start of its line. Asked at each line end of a
    /// run of blank and comment lines, it reads the run once (C7-F3).
    fn next_code(&mut self) -> (usize, usize) {
        let (from, code, line) = self.ahead;
        if from <= self.pos && self.pos <= line {
            return (code, line);
        }
        let mut i = self.pos;
        let mut line = i;
        while i < self.end {
            match self.bytes[i] {
                b' ' | b'\t' | b'\r' => i += 1,
                b'\n' => {
                    i += 1;
                    line = i;
                }
                b'/' if self.bytes.get(i + 1) == Some(&b'/') => {
                    while i < self.end && self.bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                _ => break,
            }
        }
        self.ahead = (self.pos, i, line);
        (i, line)
    }

    /// `42`, `0xde`, `0o755`, `0b1010`, and `_` between digits: `1_000_000`, `0xdead_beef`. A
    /// fractional number has digits on both sides of the point, an exponent, or both:
    /// `1.5`, `1e9`, `6.674_30e-11`.
    fn number(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        // `pair.0`, `pair.0.1`: right after a `.`, digits are the place of an item of a tuple
        // (choice 2745), never a fractional number, which `0.1` would be.
        if self.toks.last().is_some_and(|last| last.tok == Tok::Dot && last.span.end == start) {
            while self.at(0).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
            let place = self.src[start..self.pos].parse::<u64>().map_err(|_| Diag::error(Span::new(start, self.pos), "a tuple has no item this far"))?;
            self.push(Tok::Int(place), start);
            return Ok(());
        }
        let (radix, name) = match (self.at(0), self.at(1)) {
            (Some(b'0'), Some(b'x')) => (16, "a hex "),
            (Some(b'0'), Some(b'o')) => (8, "an octal "),
            (Some(b'0'), Some(b'b')) => (2, "a binary "),
            _ => (10, ""),
        };
        if radix == 10 {
            return self.decimal();
        }
        self.pos += 2;
        let digits = self.pos;
        while self.at(0).is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.pos += 1;
        }
        let span = Span::new(start, self.pos);
        let text = &self.src[digits..self.pos];
        if text.is_empty() {
            let prefix = &self.src[start..digits];
            return Err(Diag::error(span, format!("`{prefix}` needs digits after it")).hint(match radix {
                16 => "a hex number: `0xff`",
                8 => "an octal number: `0o755`",
                _ => "a binary number: `0b1010`",
            }));
        }
        if let Some(bad) = text.bytes().find(|c| *c != b'_' && !(*c as char).is_digit(radix)) {
            return Err(Diag::error(span, format!("`{}` is not {name}digit", bad as char)));
        }
        if text.starts_with('_') || text.ends_with('_') || text.contains("__") {
            return Err(Diag::error(span, "`_` in a number stands between two digits").hint("`1_000_000`"));
        }
        if self.at(0) == Some(b'.') && self.at(1).is_some_and(|c| c.is_ascii_digit()) {
            return Err(Diag::error(span, format!("{name}number has no fractional part")));
        }
        let plain: String = text.chars().filter(|c| *c != '_').collect();
        match u64::from_str_radix(&plain, radix) {
            Ok(value) => {
                self.push(Tok::Int(value), start);
                Ok(())
            }
            Err(_) => Err(Diag::error(span, "number does not fit in any integer type")),
        }
    }

    /// Digits and `_`; the caller checks where the `_` stand.
    fn digits(&mut self) {
        while self.at(0).is_some_and(|c| c.is_ascii_digit() || c == b'_') {
            self.pos += 1;
        }
    }

    fn decimal(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        self.digits();
        let mut fractional = false;
        if self.at(0) == Some(b'.') && self.at(1).is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
            self.digits();
            fractional = true;
        } else if self.at(0) == Some(b'.') && self.at(1).is_none_or(|c| c.is_ascii_whitespace() || matches!(c, b';' | b')' | b']' | b'}' | b',')) {
            // `5.` at the end of a line would call a method on 5 with the name on the next line.
            let written = &self.src[start..self.pos];
            return Err(Diag::error(Span::new(start, self.pos + 1), "a fractional number has a digit after its point").hint_fix(Span::new(start, self.pos + 1), format!("{written}.0")));
        }
        let exponent = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_digit());
        if matches!(self.at(0), Some(b'e' | b'E'))
            && (exponent(self.at(1)) || (matches!(self.at(1), Some(b'+' | b'-')) && exponent(self.at(2))))
        {
            if self.at(0) == Some(b'E') {
                let at = Span::new(self.pos, self.pos + 1);
                let after = self.pos + 1 + self.src[self.pos + 1..].bytes().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'_')).count();
                return Err(Diag::error(at, "the exponent is written with a small `e`").hint_fix(Span::new(start, after), format!("{}e{}", &self.src[start..self.pos], &self.src[self.pos + 1..after])));
            }
            self.pos += 1;
            if matches!(self.at(0), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            self.digits();
            fractional = true;
        }
        let end = self.pos;
        while self.at(0).is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.pos += 1;
        }
        let span = Span::new(start, self.pos);
        let text = &self.src[start..end];
        if end != self.pos {
            if !fractional && (text == "0" && matches!(self.bytes.get(end), Some(b'X' | b'B'))) {
                let written = &self.src[start..self.pos];
                let lower = written[..2].to_ascii_lowercase();
                return Err(Diag::error(span, format!("`{}` is written with a small letter", &written[..2])).hint_fix(span, format!("{lower}{}", &written[2..])));
            }
            let suffix = &self.src[end..self.pos];
            if fractional && matches!(suffix, "f" | "d" | "F" | "D" | "m" | "M") {
                let diag = Diag::error(span, format!("a number has no `{suffix}` at its end; it takes the type it is used as"));
                return Err(match self.without_suffix(start, suffix, text) {
                    (hint, true) => diag.hint(hint).fix(Span::new(end, self.pos), ""),
                    (hint, false) => diag.hint(hint),
                });
            }
            return Err(Diag::error(span, "a number cannot be followed by a letter"));
        }
        // Each run of digits: `_` only between two digits.
        let runs = text.split(['.', 'e', '+', '-']);
        if runs.into_iter().any(|run| run.starts_with('_') || run.ends_with('_') || run.contains("__")) {
            return Err(Diag::error(span, "`_` in a number stands between two digits").hint("`1_000_000`"));
        }
        let plain: String = text.chars().filter(|c| *c != '_').collect();
        if fractional {
            self.push(Tok::Float(plain), start);
            return Ok(());
        }
        match plain.parse::<u64>() {
            Ok(value) => {
                self.push(Tok::Int(value), start);
                Ok(())
            }
            Err(_) => Err(Diag::error(span, "number does not fit in any integer type")),
        }
    }

    fn word(&mut self) {
        let start = self.pos;
        while self.at(0).is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.pos += 1;
        }
        let tok = match &self.src[start..self.pos] {
            "var" => Tok::Var,
            "if" => Tok::If,
            "else" => Tok::Else,
            "while" => Tok::While,
            "for" => Tok::For,
            "in" => Tok::In,
            "return" => Tok::Return,
            "break" => Tok::Break,
            "continue" => Tok::Continue,
            "true" => Tok::True,
            "false" => Tok::False,
            "null" => Tok::Null,
            "is" => Tok::Is,
            "or" => Tok::Or,
            "new" => Tok::New,
            "read" => Tok::Read,
            "ref" => Tok::Ref,
            "public" => Tok::Public,
            "readonly" => Tok::Readonly,
            "use" => Tok::Use,
            "struct" => Tok::Struct,
            "enum" => Tok::Enum,
            "match" => Tok::Match,
            "try" => Tok::Try,
            name => Tok::Ident(name.to_string()),
        };
        self.push(tok, start);
    }

    /// Reads what follows the opening quote and consumes the closing quote.
    fn string_body(&mut self, start: usize) -> Result<String, Diag> {
        let mut text = Vec::new();
        loop {
            match self.at(0) {
                None | Some(b'\n') => return Err(self.unterminated(start)),
                Some(b'"') => {
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    let value = self.escape()?;
                    text.extend_from_slice(value.encode_utf8(&mut [0; 4]).as_bytes());
                }
                Some(c) => {
                    if c == 0xE2 {
                        self.no_turn(Held::Text)?;
                    }
                    text.push(c);
                    self.pos += 1;
                }
            }
        }
        Ok(String::from_utf8(text).expect("source is valid UTF-8"))
    }

    /// How many `"` stand one after the other from `at`, within the range.
    fn quotes_at(&self, at: usize) -> usize {
        self.bytes[at.min(self.end)..self.end].iter().take_while(|&&byte| byte == b'"').count()
    }

    /// A raw text, C#'s: `"""a "quoted" word"""` on one line, or `"""` at the end of a line,
    /// lines, and `"""` on a line of its own, whose indentation is taken off every line. Nothing
    /// is an escape; more quotes open and close a text that holds `"""`. With `$` in front
    /// (`interpolated`), `{value}` and `{{` are read as in `$"..."`.
    fn raw(&mut self, start: usize, interpolated: bool) -> Result<(), Diag> {
        let quotes = self.quotes_at(self.pos);
        self.pos += quotes;
        let line_end = self.bytes[self.pos..self.end].iter().position(|&byte| byte == b'\n').map_or(self.end, |at| self.pos + at);
        let (mut parts, mut text) = (Vec::new(), Vec::new());
        let blank = |bytes: &[u8]| bytes.iter().all(|&byte| matches!(byte, b' ' | b'\t' | b'\r'));
        if !blank(&self.bytes[self.pos..line_end]) {
            // One line: the text ends at the first `"""`.
            if !self.raw_piece(line_end, quotes, true, interpolated, start, &mut parts, &mut text)? {
                return Err(Diag::error(Span::new(start, line_end), "unterminated raw text")
                    .hint(format!("close it with `{}` on the same line, or start its lines on the next one", "\"".repeat(quotes))));
            }
        } else {
            // Lines: find the one that closes the text first, for the indentation.
            let mut lines = Vec::new();
            let mut at = line_end;
            let close = loop {
                if at >= self.end {
                    return Err(Diag::error(Span::new(start, self.pos), "unterminated raw text")
                        .hint(format!("close it with `{}` on a line of its own", "\"".repeat(quotes))));
                }
                let begin = at + 1;
                let end = self.bytes[begin..self.end].iter().position(|&byte| byte == b'\n').map_or(self.end, |n| begin + n);
                let indent = self.bytes[begin..end].iter().take_while(|&&byte| byte == b' ' || byte == b'\t').count();
                let run = self.quotes_at(begin + indent);
                if run >= quotes {
                    if run > quotes {
                        return Err(Diag::error(Span::new(begin + indent, begin + indent + run), format!("{run} quotes close a raw text opened with {quotes}"))
                            .hint("open and close it with as many quotes"));
                    }
                    break (begin, indent);
                }
                lines.push((begin, end));
                at = end;
            };
            let (close_line, indent) = close;
            let prefix = &self.bytes[close_line..close_line + indent];
            for (number, &(begin, end)) in lines.iter().enumerate() {
                if number > 0 {
                    text.push(b'\n');
                }
                let end = if end > begin && self.bytes[end - 1] == b'\r' { end - 1 } else { end };
                if blank(&self.bytes[begin..end]) && end - begin <= indent {
                    continue;
                }
                if !self.bytes[begin..end].starts_with(prefix) {
                    let written = self.bytes[begin..end].iter().take_while(|&&byte| byte == b' ' || byte == b'\t').count();
                    return Err(Diag::error(Span::new(begin, begin + written.max(utf8_len(self.bytes[begin]))), "this line is indented less than the closing quotes of its raw text")
                        .hint("indent every line at least as far as the closing quotes, with the same spaces or tabs"));
                }
                self.pos = begin + indent;
                self.raw_piece(end, quotes, false, interpolated, start, &mut parts, &mut text)?;
            }
            self.pos = close_line + indent + quotes;
        }
        if !interpolated {
            self.push(Tok::Str(String::from_utf8(text).expect("source is valid UTF-8")), start);
            return Ok(());
        }
        if !text.is_empty() {
            parts.push(Part::Text(String::from_utf8(text).expect("source is valid UTF-8")));
        }
        self.push(Tok::Interp(parts), start);
        Ok(())
    }

    /// Reads a raw text up to `end`, the end of a line, into `text` and `parts`. `one_line`: the
    /// text is on one line and ends at its closing quotes, after which the position stands and
    /// `true` is given.
    #[allow(clippy::too_many_arguments)]
    fn raw_piece(&mut self, end: usize, quotes: usize, one_line: bool, interpolated: bool, start: usize, parts: &mut Vec<Part>, text: &mut Vec<u8>) -> Result<bool, Diag> {
        while self.pos < end {
            match self.bytes[self.pos] {
                b'"' => {
                    let run = self.quotes_at(self.pos).min(end - self.pos);
                    if run == quotes && one_line {
                        self.pos += run;
                        return Ok(true);
                    }
                    if run >= quotes {
                        let span = Span::new(self.pos, self.pos + run);
                        return Err(if one_line {
                            Diag::error(span, format!("{run} quotes close a raw text opened with {quotes}"))
                                .hint("a raw text on one line neither starts nor ends with `\"`; open and close it with more quotes than it holds")
                        } else {
                            Diag::error(span, format!("{run} quotes inside a raw text opened with {quotes}"))
                                .hint(format!("open and close it with {} quotes, and the closing ones stand on a line of their own", run + 1))
                        });
                    }
                    text.extend(std::iter::repeat_n(b'"', run));
                    self.pos += run;
                }
                b'{' if interpolated && self.at(1) == Some(b'{') => {
                    text.push(b'{');
                    self.pos += 2;
                }
                b'}' if interpolated && self.at(1) == Some(b'}') => {
                    text.push(b'}');
                    self.pos += 2;
                }
                b'}' if interpolated => {
                    let at = Span::new(self.pos, self.pos + 1);
                    return Err(Diag::error(at, "unmatched `}`").hint("write `}}` for a literal brace").fix(at, "}}"));
                }
                b'{' if interpolated => {
                    if !text.is_empty() {
                        parts.push(Part::Text(String::from_utf8(std::mem::take(text)).expect("source is valid UTF-8")));
                    }
                    let (code, spec) = self.interpolation_code(start)?;
                    parts.push(Part::Code(code, spec));
                }
                byte => {
                    if byte == 0xE2 {
                        self.no_turn(if interpolated { Held::RawWithValues } else { Held::Raw })?;
                    }
                    text.push(byte);
                    self.pos += 1;
                }
            }
        }
        Ok(false)
    }

    /// A mistake when one of the nine characters that turn the direction of the text around them
    /// starts here: the embeddings and overrides (U+202A to U+202E) and the isolates (U+2066 to
    /// U+2069). A comment or a text that holds one is shown with its letters in another order
    /// than the one they are compiled in, so what is read is not what the program does; a source
    /// file has none as itself, and a text that needs one has it by its code (choice 2653). The
    /// marks that turn nothing around them (U+200E, U+200F, U+061C) stay, as in Rust's list.
    #[inline]
    fn no_turn(&self, held: Held) -> Result<(), Diag> {
        let code = match self.bytes[self.pos..self.end] {
            [0xE2, 0x80, last @ 0xAA..=0xAE, ..] => 0x202A + u32::from(last - 0xAA),
            [0xE2, 0x81, last @ 0xA6..=0xA9, ..] => 0x2066 + u32::from(last - 0xA6),
            _ => return Ok(()),
        };
        // The rest of a comment without any of them: one edit clears the comment.
        let cleared = || {
            let rest = &self.src[self.pos..self.end];
            let rest = &rest[..rest.find('\n').unwrap_or(rest.len())];
            (Span::new(self.pos, self.pos + rest.len()), rest.chars().filter(|c| !turns(*c)).collect::<String>())
        };
        let at = Span::new(self.pos, self.pos + 3);
        let written = format!("\\u{{{code:x}}}");
        let diag = Diag::error(at, format!("a source file has no character that turns the direction of the text as itself; this one is `{written}`"))
            .note("it shows the letters after it in another order, so what is read here is not what is compiled");
        Err(match held {
            Held::Comment => {
                let (rest, without) = cleared();
                diag.hint("a comment is written without it").fix(rest, without)
            }
            Held::Text => diag.hint(format!("by its code: `{written}`")).fix(at, written),
            Held::RawWithValues => diag.hint(format!("a raw text has no escapes; as a value in it: `{{\"{written}\"}}`")).fix(at, format!("{{\"{written}\"}}")),
            Held::Raw => diag.hint(format!("a raw text has no escapes; with `$` in front of the text it is a value in it: `{{\"{written}\"}}`")),
        })
    }

    fn unterminated(&self, start: usize) -> Diag {
        Diag::error(Span::new(start, self.pos), "unterminated string").hint("close it with `\"` before the line ends")
    }

    fn escape(&mut self) -> Result<char, Diag> {
        let start = self.pos;
        self.pos += 1;
        let value = match self.at(0) {
            Some(b'n') => '\n',
            Some(b't') => '\t',
            Some(b'r') => '\r',
            Some(b'0') => '\0',
            Some(b'\\') => '\\',
            Some(b'"') => '"',
            Some(b'\'') => '\'',
            // `\u{1F600}`: a character by its code, in hex, as `print` writes one it cannot show.
            Some(b'u') if self.at(1) == Some(b'{') => {
                let digits_start = self.pos + 2;
                let mut end = digits_start;
                let bytes = self.src.as_bytes();
                while bytes.get(end).is_some_and(u8::is_ascii_hexdigit) {
                    end += 1;
                }
                let digits = &self.src[digits_start..end];
                let closed = bytes.get(end) == Some(&b'}');
                let span = Span::new(start, if closed { end + 1 } else { end });
                if !closed || digits.is_empty() || digits.len() > 6 {
                    return Err(Diag::error(span, "a character by its code is written `\\u{...}` with one to six hex digits").hint("`\\u{e9}` is `é`"));
                }
                let code = u32::from_str_radix(digits, 16).expect("checked to be hex");
                let Some(value) = char::from_u32(code) else {
                    return Err(Diag::error(span, format!("0x{digits} is not the code of a character"))
                        .note("a character is from 0 to 0x10FFFF, and not from 0xD800 to 0xDFFF"));
                };
                self.pos = end;
                value
            }
            _ => {
                return Err(Diag::error(Span::new(start, self.pos + self.char_len()), "unknown escape sequence")
                    .hint("valid ones: \\n \\t \\r \\0 \\\\ \\\" \\' \\u{...}"))
            }
        };
        self.pos += 1;
        Ok(value)
    }

    /// `'+'`, `'\n'`, `'é'`: exactly one character between single quotes.
    fn character(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        self.pos += 1;
        let unterminated = |lexer: &Self| {
            Diag::error(Span::new(start, lexer.pos), "unterminated character").hint("close it with `'`: `'+'`")
        };
        let value = match self.at(0) {
            None | Some(b'\n') => return Err(unterminated(self)),
            Some(b'\'') => {
                self.pos += 1;
                return Err(Diag::error(Span::new(start, self.pos), "there is no character between the quotes")
                    .hint("a space is written `' '`"));
            }
            Some(b'\\') => self.escape()?,
            Some(_) => {
                self.no_turn(Held::Text)?;
                let ch = self.src[self.pos..self.end].chars().next().expect("a character starts here");
                self.pos += ch.len_utf8();
                ch
            }
        };
        if self.at(0) != Some(b'\'') {
            // More than one character: find the closing quote to mark the whole of it.
            let mut end = self.pos;
            while end < self.end && self.bytes[end] != b'\n' && self.bytes[end] != b'\'' {
                end += 1;
            }
            if end == self.end || self.bytes[end] == b'\n' {
                return Err(unterminated(self));
            }
            let text = &self.src[start + 1..end];
            let at = Span::new(start, end + 1);
            let diag = Diag::error(at, "single quotes hold exactly one character").hint(format!("text is written with double quotes: `\"{text}\"`"));
            // A `"` inside would end the text.
            return Err(match text.contains('"') {
                true => diag,
                false => diag.fix(at, format!("\"{text}\"")),
            });
        }
        self.pos += 1;
        self.push(Tok::Char(value), start);
        Ok(())
    }

    fn interpolated(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        self.pos += 2;
        let mut parts = Vec::new();
        let mut text = Vec::new();
        loop {
            match self.at(0) {
                None | Some(b'\n') => return Err(self.unterminated(start)),
                Some(b'"') => {
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    let value = self.escape()?;
                    text.extend_from_slice(value.encode_utf8(&mut [0; 4]).as_bytes());
                }
                Some(b'{') if self.at(1) == Some(b'{') => {
                    text.push(b'{');
                    self.pos += 2;
                }
                Some(b'}') if self.at(1) == Some(b'}') => {
                    text.push(b'}');
                    self.pos += 2;
                }
                Some(b'}') => {
                    let at = Span::new(self.pos, self.pos + 1);
                    return Err(Diag::error(at, "unmatched `}`").hint("write `}}` for a literal brace").fix(at, "}}"));
                }
                Some(b'{') => {
                    if !text.is_empty() {
                        let done = std::mem::take(&mut text);
                        parts.push(Part::Text(String::from_utf8(done).expect("source is valid UTF-8")));
                    }
                    let (code, spec) = self.interpolation_code(start)?;
                    parts.push(Part::Code(code, spec));
                }
                Some(c) => {
                    if c == 0xE2 {
                        self.no_turn(Held::Text)?;
                    }
                    text.push(c);
                    self.pos += 1;
                }
            }
        }
        if !text.is_empty() {
            parts.push(Part::Text(String::from_utf8(text).expect("source is valid UTF-8")));
        }
        self.push(Tok::Interp(parts), start);
        Ok(())
    }

    /// Called on `{`; moves past the matching `}` and returns the range of the value in
    /// between, with what is written after it. `:` and `,` belong to the value only inside a
    /// bracket of its own: `c ? a : b` is written in parentheses there, as in C#, and a `,`
    /// outside brackets is a width when a number follows it (`{n,5}`) and part of a type
    /// otherwise (`{HashMap<string, int>()...}`).
    fn interpolation_code(&mut self, string_start: usize) -> Result<(Span, Option<Spec>), Diag> {
        let open = self.pos;
        self.pos += 1;
        let code_start = self.pos;
        let (mut depth, mut nest) = (0, 0);
        let (mut comma, mut colon) = (None, None);
        // A `?` outside brackets that is not `??`, `?.` or the end of a type (`List<int?>`,
        // `int?[4]`): the `:` after it ends `c ? a : b`.
        let mut question = None;
        loop {
            match self.at(0) {
                None | Some(b'\n') => return Err(self.unterminated(string_start)),
                Some(b'"') => {
                    let inner = self.pos;
                    self.pos += 1;
                    self.string_body(inner)?;
                }
                Some(b'\'') => {
                    self.pos += 1;
                    while !matches!(self.at(0), None | Some(b'\n' | b'\'')) {
                        self.pos += if self.at(0) == Some(b'\\') { 2 } else { 1 };
                    }
                    if self.at(0) == Some(b'\'') {
                        self.pos += 1;
                    }
                }
                Some(b'{') => {
                    depth += 1;
                    self.pos += 1;
                }
                Some(b'}') if depth == 0 => break,
                Some(b'}') => {
                    depth -= 1;
                    self.pos += 1;
                }
                Some(b'(' | b'[') => {
                    nest += 1;
                    self.pos += 1;
                }
                Some(b')' | b']') => {
                    nest -= 1;
                    self.pos += 1;
                }
                Some(b'?') if self.at(1) == Some(b'?') => self.pos += 2,
                Some(b'?') if depth == 0 && nest <= 0 && !matches!(self.at(1), Some(b'.' | b'>' | b',' | b'[' | b']' | b')')) && question.is_none() => {
                    question = Some(self.pos);
                    self.pos += 1;
                }
                Some(b':') if depth == 0 && nest <= 0 && colon.is_none() => {
                    if let Some(at) = question {
                        return Err(Diag::error(Span::new(at, self.pos + 1), "`c ? a : b` inside `{ }` is written in parentheses")
                            .note("a `:` there starts the format, as in `{x:X}`")
                            .hint("write `{(c ? a : b)}`"));
                    }
                    colon = Some(self.pos);
                    self.pos += 1;
                }
                Some(b',') if depth == 0 && nest <= 0 && colon.is_none() => {
                    comma = Some(self.pos);
                    self.pos += 1;
                }
                Some(_) => self.pos += 1,
            }
        }
        let close = self.pos;
        self.pos += 1;
        let mut code_end = colon.unwrap_or(close);
        let mut width = 0;
        let mut spec_start = colon;
        if let Some(at) = comma {
            let written = self.src[at + 1..code_end].trim();
            let digits = written.strip_prefix('-').unwrap_or(written);
            if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
                let span = Span::new(at, code_end);
                if digits.len() > 3 {
                    return Err(Diag::error(span, "a width is at most 999 characters"));
                }
                width = written.parse::<i32>().expect("checked to be a number");
                (code_end, spec_start) = (at, Some(at));
            }
        }
        let code = Span::new(code_start, code_end);
        if self.src[code.start..code.end].trim().is_empty() {
            return Err(Diag::error(Span::new(open, self.pos), "no expression inside `{ }`")
                .hint("write `{{` for a literal brace"));
        }
        let letter = match colon {
            Some(at) => Some(self.format_letter(Span::new(at + 1, close), self.src[code.start..code.end].trim())?),
            None => None,
        };
        let spec = spec_start.map(|start| Spec { width, letter, span: Span::new(start, close) });
        Ok((code, spec))
    }

    /// The hint for `0.5f`: the number without its letter, in the declaration it is written in
    /// when there is one (`float half = 0.5`).
    /// The hint for a number written with a suffix, and whether it is to take the suffix away,
    /// which is then its fix.
    fn without_suffix(&self, start: usize, suffix: &str, text: &str) -> (String, bool) {
        let line = &self.src[self.src[..start].rfind('\n').map_or(0, |at| at + 1)..start];
        let words: Vec<&str> = line.trim_end().strip_suffix('=').unwrap_or("").split_whitespace().collect();
        let float = matches!(suffix, "f" | "F");
        match words[..] {
            [.., ty @ ("float" | "double"), name] => (format!("drop the `{suffix}`: `{ty} {name} = {text}`"), true),
            [.., "var", name] if float => (format!("`float {name} = {text}`"), false),
            [.., "var", name] => (format!("drop the `{suffix}`: `var {name} = {text}`"), true),
            _ => (format!("drop the `{suffix}`: `{text}`"), true),
        }
    }

    /// What follows `:` inside `{ }`: one letter and the number of digits, as in C#.
    fn format_letter(&self, span: Span, code: &str) -> Result<(Letter, Option<u32>), Diag> {
        const KNOWN: &str = "formats: `x` and `X` (hex), `b` (binary), `D` (at least so many digits), `F` (so many digits after the point), `e` and `E` (C's `%e`), `g` and `G` (C's `%g`)";
        let written = &self.src[span.start..span.end];
        let Some(first) = written.chars().next() else {
            return Err(Diag::error(Span::new(span.start - 1, span.end), "nothing after `:`").note(KNOWN));
        };
        let digits = &written[first.len_utf8()..];
        let letter = match first {
            'x' => Letter::Hex,
            'X' => Letter::HexUpper,
            'b' | 'B' => Letter::Binary,
            'd' | 'D' => Letter::Decimal,
            'f' | 'F' => Letter::Fixed,
            'e' => Letter::Exponent,
            'E' => Letter::ExponentUpper,
            'g' => Letter::General,
            'G' => Letter::GeneralUpper,
            'n' | 'N' => {
                return Err(Diag::error(span, format!("`{first}` is not a format here"))
                    .note("`N` would put separators between groups of digits, which change from one country to another")
                    .hint(format!("an integer is written as it is: `{{{code}}}`; a fractional number with so many digits after the point: `{{{code}:F{}}}`", if digits.is_empty() { "2" } else { digits })))
            }
            _ => return Err(Diag::error(span, format!("`{written}` is not a format")).note(KNOWN)),
        };
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Diag::error(span, format!("`{written}` is not a format"))
                .note(format!("after `{first}` comes a number of digits, and nothing else: `{first}2`")));
        }
        if digits.len() > 3 {
            return Err(Diag::error(span, "the number after the letter is at most 999"));
        }
        let count = (!digits.is_empty()).then(|| digits.parse::<u32>().expect("checked to be a number"));
        if letter == Letter::Fixed && count.is_none() {
            return Err(Diag::error(span, "`F` needs the number of digits after the point").hint_fix(span, format!("{first}2")));
        }
        Ok((letter, count))
    }

    fn punct(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        let next = self.at(1);
        let (tok, len) = match (self.bytes[start], next) {
            (b'<', Some(b'<')) if self.at(2) == Some(b'=') => (Tok::ShlEq, 3),
            (b'>', Some(b'>')) if self.at(2) == Some(b'=') => (Tok::ShrEq, 3),
            (b'<', Some(b'<')) => (Tok::Shl, 2),
            (b'&', Some(b'=')) => (Tok::AmpEq, 2),
            (b'|', Some(b'=')) => (Tok::PipeEq, 2),
            (b'^', Some(b'=')) => (Tok::CaretEq, 2),
            (b'=', Some(b'=')) => (Tok::Eq, 2),
            (b'=', Some(b'>')) => (Tok::FatArrow, 2),
            (b'!', Some(b'=')) => (Tok::Ne, 2),
            (b'<', Some(b'=')) => (Tok::Le, 2),
            (b'>', Some(b'=')) => (Tok::Ge, 2),
            (b'&', Some(b'&')) => (Tok::AndAnd, 2),
            (b'|', Some(b'|')) => (Tok::OrOr, 2),
            (b'+', Some(b'=')) => (Tok::PlusEq, 2),
            (b'-', Some(b'=')) => (Tok::MinusEq, 2),
            (b'*', Some(b'=')) => (Tok::StarEq, 2),
            (b'/', Some(b'=')) => (Tok::SlashEq, 2),
            (b'%', Some(b'=')) => (Tok::PercentEq, 2),
            (b'.', Some(b'.')) if self.at(2) == Some(b'=') => (Tok::DotDotEq, 3),
            (b'.', Some(b'.')) => (Tok::DotDot, 2),
            (b'?', Some(b'?')) => (Tok::QuestionQuestion, 2),
            (b'?', _) => (Tok::Question, 1),
            (b'=', _) => (Tok::Assign, 1),
            (b'!', _) => (Tok::Bang, 1),
            (b'&', _) => (Tok::Amp, 1),
            (b'|', _) => (Tok::Pipe, 1),
            (b'^', _) => (Tok::Caret, 1),
            (b'~', _) => (Tok::Tilde, 1),
            (b'<', _) => (Tok::Lt, 1),
            (b'>', _) => (Tok::Gt, 1),
            (b'+', _) => (Tok::Plus, 1),
            (b'-', _) => (Tok::Minus, 1),
            (b'*', _) => (Tok::Star, 1),
            (b'/', _) => (Tok::Slash, 1),
            (b'%', _) => (Tok::Percent, 1),
            (b'.', _) => (Tok::Dot, 1),
            (b',', _) => (Tok::Comma, 1),
            (b':', _) => (Tok::Colon, 1),
            (b'(', _) => (Tok::LParen, 1),
            (b')', _) => (Tok::RParen, 1),
            (b'{', _) => (Tok::LBrace, 1),
            (b'}', _) => (Tok::RBrace, 1),
            (b'[', _) => (Tok::LBracket, 1),
            (b']', _) => (Tok::RBracket, 1),
            _ => {
                let ch = self.src[start..].chars().next().unwrap_or('?');
                let span = Span::new(start, start + ch.len_utf8());
                // `#include <stdio.h>`, the line of C (choice 2703): a header of the system
                // stands for the library, and a header of the program's own for a module.
                if let Some(after) = self.src[span.end..].strip_prefix("include").filter(|after| ch == '#' && !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')) {
                    let named = after.split('\n').next().unwrap_or("").trim().strip_prefix('"').and_then(|rest| rest.split_once('"')).map(|(name, _)| name.strip_suffix(".h").unwrap_or(name));
                    let own = named.filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                    let diag = Diag::error(Span::new(start, span.end + "include".len()), "a module is named with `use`, not `#include`").note(crate::source::STD_NEEDS_NO_LINE);
                    return Err(match own {
                        Some(name) => diag.hint(format!("`use {name}`")),
                        None => diag.hint("take the line away: `print`, `File` and `List` need no line, and a function of C is declared in an `extern` block, `extern { int abs(int value) }`"),
                    });
                }
                let diag = Diag::error(span, format!("unexpected character `{ch}`"));
                // At the end of its line, it is only taken away.
                let rest = self.src[span.end..].split('\n').next().unwrap_or("");
                let ends = rest.trim().is_empty() || rest.trim_start().starts_with("//");
                return Err(match ch {
                    ';' if ends => diag.hint("there are no semicolons; a statement ends at the end of the line").fix(span, ""),
                    ';' => diag.hint("there are no semicolons; a statement ends at the end of the line"),
                    _ => diag,
                });
            }
        };
        self.pos += len;
        match tok {
            Tok::LParen | Tok::LBracket | Tok::LBrace => {
                self.nest.push(tok.clone());
                if self.after.is_some() {
                    let indent = self.indent_of(start);
                    // The `{` of a function whose `where` starts a line of its own, further in
                    // than its head: the body is no further left than that line, and still inside.
                    let first = self.line.0 + indent;
                    let asks = tok == Tok::LBrace && indent > 0 && self.bytes[first..self.end].starts_with(b"where ");
                    self.indents.push(if asks { indent - 1 } else { indent });
                }
            }
            Tok::RParen | Tok::RBracket | Tok::RBrace => {
                self.nest.pop();
                self.indents.pop();
            }
            _ => {}
        }
        self.push(tok, start);
        Ok(())
    }
}

/// Whether `c` turns the direction of the text around it: the nine a source file does not hold
/// as themselves (`Lexer::no_turn`).
fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Bytes of the UTF-8 character that starts with `lead`.
fn utf8_len(lead: u8) -> usize {
    match lead {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each line end looks ahead past the empty lines and comments after it, for a line that
    /// starts with `.` and, in a file read for all its mistakes, for one that closes a bracket:
    /// a long run of them is read once, not once for each of its lines (C7-F3).
    #[test]
    fn a_long_run_of_empty_lines_or_comments_is_read_once() {
        let started = std::time::Instant::now();
        for run in ["\n".repeat(1 << 20), "// c\n".repeat(1 << 18)] {
            let src = format!("void main() {{\n    print(1)\n{run}    print(2)\n        .x()\n{run}}}\n");
            let toks = lex(&src, Span::new(0, src.len()), false).unwrap();
            let newlines = toks.iter().filter(|tok| tok.tok == Tok::Newline).count();
            // After `{`, after `print(1)` and after `.x()`; none before `.x()`.
            assert_eq!(newlines, 3, "{:?}", toks.iter().map(|tok| &tok.tok).collect::<Vec<_>>());
            let open = format!("void main() {{\n    print(1,\n{run}    print(2)\n}}\n");
            let (_, wrong) = lex_all(&open, Span::new(0, open.len()), Some(0));
            assert!(wrong.is_empty());
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    }

    /// The text of a program as its tokens hold it: each text, each character and each part
    /// of a text with values.
    fn held(toks: &[Token]) -> String {
        let mut all = String::new();
        for tok in toks {
            match &tok.tok {
                Tok::Str(text) => all.push_str(text),
                Tok::Char(c) => all.push(*c),
                Tok::Interp(parts) => parts.iter().for_each(|part| match part {
                    Part::Text(text) => all.push_str(text),
                    Part::Code(..) => {}
                }),
                _ => {}
            }
        }
        all
    }

    /// Each of the nine characters that turn the direction of the text is a mistake as itself
    /// in a comment, a text, a character, a text with values and a raw text, named by its code
    /// and marked where it stands; the edit the mistake carries makes a program that reads, and
    /// whose text holds the character where one was written. In a raw text without `$` there
    /// is no edit. The characters beside them in Unicode, and the marks that turn nothing
    /// around them, are read as before (choice 2653).
    #[test]
    fn what_turns_the_text_is_not_written_as_itself() {
        let nine: Vec<char> = ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}').collect();
        assert_eq!(nine.len(), 9);
        assert!((0..=0x10FFFFu32).filter_map(char::from_u32).all(|c| turns(c) == nine.contains(&c)));
        let lexed = |src: &str| lex(src, Span::new(0, src.len()), false);
        // The program with `M` in it, whether its edit is certain, and what the edit writes.
        let places = [
            ("x = 1 // a M b M c\ny = 2\n", true, ""),
            ("x = \"a M b\"\n", true, "\\u{CODE}"),
            ("x = 'M'\n", true, "\\u{CODE}"),
            ("x = $\"a {n} M b\"\n", true, "\\u{CODE}"),
            ("x = $\"a {\"M\"} b\"\n", true, "\\u{CODE}"),
            ("x = $\"\"\"a {n} M b\"\"\"\n", true, "{\"\\u{CODE}\"}"),
            ("x = $\"\"\"\n    a M\n    \"\"\"\n", true, "{\"\\u{CODE}\"}"),
            ("x = \"\"\"a M b\"\"\"\n", false, ""),
            ("x = \"\"\"\n    a\n    M b\n    \"\"\"\n", false, ""),
        ];
        for mark in &nine {
            let code = format!("{:x}", *mark as u32);
            for (program, certain, edit) in places {
                let src = program.replace('M', &mark.to_string());
                let wrong = lexed(&src).expect_err(&src);
                let at = src.find(*mark).unwrap();
                assert_eq!(wrong.span, Span::new(at, at + mark.len_utf8()), "{src:?}");
                assert!(wrong.msg.ends_with(&format!("this one is `\\u{{{code}}}`")), "{}", wrong.msg);
                let Some(fix) = &wrong.fix else {
                    assert!(!certain, "{src:?}");
                    assert!(wrong.hint.as_deref().is_some_and(|hint| hint.contains(&format!("{{\"\\u{{{code}}}\"}}"))), "{:?}", wrong.hint);
                    continue;
                };
                assert!(certain, "{src:?}");
                assert_eq!(fix.span.start, at, "{src:?}");
                let fixed = format!("{}{}{}", &src[..fix.span.start], fix.text, &src[fix.span.end..]);
                assert!(!fixed.contains(*mark), "{fixed:?}");
                let toks = lexed(&fixed).unwrap_or_else(|wrong| panic!("{fixed:?}: {}", wrong.msg));
                if edit.is_empty() {
                    // A comment: both of its marks are gone, and the next line is where it was.
                    assert_eq!(fixed, "x = 1 // a  b  c\ny = 2\n");
                    continue;
                }
                assert!(fixed.contains(&edit.replace("CODE", &code)), "{fixed:?}");
                // A value of a text with values is read where the text is parsed.
                let mut inside = String::new();
                for tok in &toks {
                    let Tok::Interp(parts) = &tok.tok else { continue };
                    for part in parts {
                        if let Part::Code(span, _) = part {
                            inside.push_str(&held(&lex(&fixed, *span, true).unwrap()));
                        }
                    }
                }
                assert!(held(&toks).contains(*mark) || inside.contains(*mark), "{fixed:?}");
            }
            // In code it is a character no token starts with, as before.
            let src = format!("x = 1 {mark}\n");
            assert!(lexed(&src).expect_err(&src).msg.starts_with("unexpected character"), "{src:?}");
        }
        // Written by their codes, and the characters that turn nothing around them as
        // themselves: read as they are.
        let stays = "// \u{200E} \u{200F} \u{061C} \u{2029} \u{202F} \u{2065} \u{206A}\nx = \"\\u{202e}\u{200E}\u{200F}\u{061C}\u{2029}\u{202F}\u{2065}\u{206A}\" + '\\u{2066}'\n";
        assert_eq!(held(&lexed(stays).unwrap()), "\u{202E}\u{200E}\u{200F}\u{061C}\u{2029}\u{202F}\u{2065}\u{206A}\u{2066}");
        // A file read for all its mistakes tells each line's, and reads on.
        let two = "// a \u{202E}\nx = \"b\u{2066}\"\ny = 2\n";
        let (toks, wrong) = lex_all(two, Span::new(0, two.len()), None);
        assert_eq!(wrong.len(), 2);
        assert!(toks.iter().any(|tok| tok.tok == Tok::Int(2)) && toks.iter().any(|tok| matches!(&tok.tok, Tok::Ident(name) if name == "y")), "{toks:?}");
    }
}
