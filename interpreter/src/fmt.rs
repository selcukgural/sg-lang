//! `sg fmt` (choices 2432, 2452-2467): writes a program in the layout its `sg.format` asks for,
//! the layout of the language's own files where it asks for nothing.
//!
//! The lines are the author's: a line end ends a statement in SG, so a line is never split or
//! joined. What changes is the space at the start of a line, the space between two tokens,
//! the empty lines, the column of a comment at the end of a line, the order of the `use` lines
//! and the `use` lines that bring nothing. What a token is written as never changes: a text, a
//! number or a comment is copied as it is. The text that comes out is read again, and it must
//! give the same tokens, the same line ends and the same comments as the text that went in, or
//! nothing is written.
//!
//! It also tells of each name written against the naming rule (2470-2475): camelCase for what
//! holds or does something, PascalCase for a type, a variant, a const and a static. It never
//! renames: the program is the author's, and a name is known in other files too.

use std::path::{Path, PathBuf};

use crate::diag::{Diag, Span};
use crate::lexer::{lex, Tok, Token};
use crate::parser::{Named, Role};
use crate::plain;

/// The name of the file of settings.
pub const FILE: &str = "sg.format";

/// The most an `sg.format` may have: it is a few lines.
pub const MAX_SETTINGS_BYTES: u64 = 64 << 10;

/// The most warnings an `sg.format` is given: past them its lines are not read (choice 2606).
pub const MAX_WARNINGS: usize = 100;

/// How many folders up an `sg.format` is looked for.
const MAX_UP: usize = 64;

/// How the start of a line is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Indent {
    Spaces(u8),
    Tabs,
}

/// What an `sg.format` can set (2452). The default is the layout of the language's own files.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub indent: Indent,
    /// How many steps a line that goes on with a statement is further in.
    pub continuation_indent: u8,
    /// The most empty lines in a row.
    pub blank_lines: u8,
    /// Whether an empty line may follow `{` and come before `}`.
    pub blank_after_open: bool,
    pub crlf: bool,
    pub space_around_operators: bool,
    pub space_in_parens: bool,
    pub space_in_brackets: bool,
    pub space_in_braces: bool,
    /// The fewest spaces before a comment at the end of a line.
    pub comment_gap: u8,
    pub align_comments: bool,
    pub sort_uses: bool,
    pub remove_unused_uses: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            indent: Indent::Spaces(4),
            continuation_indent: 1,
            blank_lines: 1,
            blank_after_open: false,
            crlf: false,
            space_around_operators: true,
            space_in_parens: false,
            space_in_brackets: false,
            space_in_braces: true,
            comment_gap: 2,
            align_comments: true,
            sort_uses: true,
            // Off unless asked (2468): it checks the program of each file, and a `use` being
            // written, not yet used, would go on each save.
            remove_unused_uses: false,
        }
    }
}

/// A line of an `sg.format` that could not be taken, and why (2452b).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Warning {
    /// From 1; 0 for the file as a whole.
    pub line: usize,
    pub message: String,
}

/// Each setting: its name, the values it takes as the template writes them, and what it does.
const SETTINGS: &[(&str, &str, &str)] = &[
    ("indent", "4", "spaces at each step in, 1 to 8, or `tabs`"),
    ("continuationIndent", "1", "steps further in for a line that goes on with a statement, 0 to 4"),
    ("blankLines", "1", "the most empty lines in a row, 0 to 5"),
    ("blankAfterOpen", "no", "an empty line may follow `{` and come before `}`: yes or no"),
    ("lineEnd", "lf", "lf or crlf"),
    ("spaceAroundOperators", "yes", "`a + b` (yes) or `a+b` (no)"),
    ("spaceInParens", "no", "`f( a )` (yes) or `f(a)` (no)"),
    ("spaceInBrackets", "no", "`xs[ i ]` (yes) or `xs[i]` (no)"),
    ("spaceInBraces", "yes", "`Point { x = 1 }` (yes) or `Point {x = 1}` (no)"),
    ("commentGap", "2", "the fewest spaces before a comment at the end of a line, 1 to 8"),
    ("alignComments", "yes", "comments at the end of lines that follow each other start in one column: yes or no"),
    ("sortUses", "yes", "`use` lines that follow each other in the order of their names: yes or no"),
    ("removeUnusedUses", "no", "a `use` that brings no name goes, when the program has no error: yes or no; it checks the program of each file, so a run over many files takes longer"),
];

/// What `sg fmt --init` writes: every setting, at its default, with what it does.
pub fn template() -> String {
    let mut text = String::from("// The layout `sg fmt` writes the .sg files of this folder and the folders inside it in.\n// One setting a line; a setting left out keeps the value written here.\n\n");
    let width = SETTINGS.iter().map(|(name, value, _)| name.len() + 1 + value.len()).max().unwrap_or(0);
    for (name, value, what) in SETTINGS {
        let setting = format!("{name} {value}");
        text.push_str(&format!("{setting:<width$}  // {what}\n"));
    }
    text
}

/// The settings an `sg.format` gives: what is wrong in a line is told and left at its default,
/// the other lines are taken (2452b).
pub fn parse_settings(text: &str) -> (Settings, Vec<Warning>) {
    let mut settings = Settings::default();
    let mut warnings = Vec::new();
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let number = at + 1;
        if warnings.len() >= MAX_WARNINGS {
            warnings.push(Warning { line: number, message: format!("more than {MAX_WARNINGS} lines are wrong: this line and those after it are not read") });
            break;
        }
        let mut warn = |message: String| warnings.push(Warning { line: number, message });
        // `//` starts a comment anywhere: no value has one.
        let line = line.split_once("//").map_or(line, |(code, _)| code);
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&name, values)) = words.split_first() else { continue };
        let Some(&(known, _, what)) = SETTINGS.iter().find(|(known, _, _)| *known == name) else {
            let near = SETTINGS.iter().find(|(known, _, _)| known.eq_ignore_ascii_case(name));
            match near {
                Some((known, _, _)) => warn(format!("there is no setting `{name}`: it is written `{known}`")),
                None => warn(format!("there is no setting `{name}`; the settings are {}", SETTINGS.iter().map(|(known, _, _)| format!("`{known}`")).collect::<Vec<_>>().join(", "))),
            }
            continue;
        };
        if let Some((_, first)) = seen.iter().find(|(seen, _)| *seen == known) {
            warn(format!("`{known}` is set on line {first} already; this line is left out"));
            continue;
        }
        seen.push((known, number));
        let [value] = values else {
            match values.len() {
                0 => warn(format!("`{known}` needs a value: {what}")),
                _ => warn(format!("`{known}` takes one value: {what}")),
            }
            continue;
        };
        let number_in = |low: u8, high: u8| value.parse::<u8>().ok().filter(|n| (low..=high).contains(n));
        let yes_no = || match *value {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        let taken = match known {
            "indent" => match *value {
                "tabs" => {
                    settings.indent = Indent::Tabs;
                    Some(())
                }
                _ => number_in(1, 8).map(|n| settings.indent = Indent::Spaces(n)),
            },
            "continuationIndent" => number_in(0, 4).map(|n| settings.continuation_indent = n),
            "blankLines" => number_in(0, 5).map(|n| settings.blank_lines = n),
            "blankAfterOpen" => yes_no().map(|on| settings.blank_after_open = on),
            "lineEnd" => match *value {
                "lf" | "crlf" => {
                    settings.crlf = *value == "crlf";
                    Some(())
                }
                _ => None,
            },
            "spaceAroundOperators" => yes_no().map(|on| settings.space_around_operators = on),
            "spaceInParens" => yes_no().map(|on| settings.space_in_parens = on),
            "spaceInBrackets" => yes_no().map(|on| settings.space_in_brackets = on),
            "spaceInBraces" => yes_no().map(|on| settings.space_in_braces = on),
            "commentGap" => number_in(1, 8).map(|n| settings.comment_gap = n),
            "alignComments" => yes_no().map(|on| settings.align_comments = on),
            "sortUses" => yes_no().map(|on| settings.sort_uses = on),
            "removeUnusedUses" => yes_no().map(|on| settings.remove_unused_uses = on),
            _ => unreachable!("every setting is read"),
        };
        if taken.is_none() {
            warn(format!("`{value}` is not a value of `{known}`: {what}; the default is kept"));
        }
    }
    (settings, warnings)
}

/// The `sg.format` a file of `folder` takes: the nearest one in it or above it, not above a
/// folder with an `sg.project`, whose package keeps its own layout (2452a).
pub fn find_settings(folder: &Path) -> Option<PathBuf> {
    let mut folder = Some(folder);
    for _ in 0..MAX_UP {
        let dir = folder?;
        let file = dir.join(FILE);
        if file.is_file() {
            return Some(file);
        }
        if dir.join(crate::project::FILE).is_file() {
            return None;
        }
        folder = dir.parent();
    }
    None
}

/// Reads the settings of the file `path`; an `sg.format` that cannot be read gives the
/// defaults and says so.
pub fn read_settings(path: &Path) -> (Settings, Vec<Warning>) {
    match settings_text(path) {
        Ok(text) => parse_settings(&text),
        Err(warning) => (Settings::default(), vec![warning]),
    }
}

/// The text of the `sg.format` at `path`, read once and no further than `MAX_SETTINGS_BYTES`, or
/// the warning that says why the defaults are taken in its place.
fn settings_text(path: &Path) -> Result<String, Warning> {
    use crate::reading::Unread;
    let whole = |message: String| Warning { line: 0, message };
    // A file of the disk only, never a pipe or a device, as every file of a project (choice 2606).
    let bytes = crate::reading::read(path, MAX_SETTINGS_BYTES, None).map_err(|unread| match unread {
        Unread::TooLarge(_) => too_large(),
        unread => whole(format!("cannot be read ({}); the defaults are taken", unread.why())),
    })?;
    String::from_utf8(bytes).map_err(|_| whole("it is not UTF-8; the defaults are taken".to_string()))
}

/// The warning of an `sg.format` larger than `MAX_SETTINGS_BYTES`.
pub fn too_large() -> Warning {
    Warning { line: 0, message: format!("it has more than the {} KB an `{FILE}` may have; the defaults are taken", MAX_SETTINGS_BYTES >> 10) }
}

/// A line of the source as `fmt` sees it: its code, the comment at its end, or nothing.
struct Row {
    /// The first and the last line of the source it holds: more than one when a token in it
    /// (a text between three quotes) goes over several lines.
    first: usize,
    last: usize,
    /// Its tokens, as indexes into the tokens of the file.
    toks: std::ops::Range<usize>,
    /// The comment at its end, or the comment that is the whole line, as written.
    comment: Option<String>,
}

impl Row {
    fn is_blank(&self) -> bool {
        self.toks.is_empty() && self.comment.is_none()
    }
}

/// One piece of the result: the lines `first..last` of the source written as `text` (each
/// line with its end). `sg lsp` turns the pieces that changed into edits (2462).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub first: usize,
    pub last: usize,
    pub text: String,
}

/// The lines of `src`: where each starts and where its text ends, before `\r\n` or `\n`.
fn lines_of(src: &str) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, byte) in src.bytes().enumerate() {
        if byte == b'\n' {
            let end = if at > start && src.as_bytes()[at - 1] == b'\r' { at - 1 } else { at };
            lines.push((start, end));
            start = at + 1;
        }
    }
    if start < src.len() {
        let end = if src.ends_with('\r') { src.len() - 1 } else { src.len() };
        lines.push((start, end));
    }
    lines
}

/// The line `offset` is on.
fn line_at(lines: &[(usize, usize)], offset: usize) -> usize {
    lines.partition_point(|(start, _)| *start <= offset).saturating_sub(1)
}

/// The rows of a file, from its tokens (without the line ends the lexer adds).
fn rows_of(src: &str, lines: &[(usize, usize)], toks: &[Token]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut next = 0;
    let mut line = 0;
    while line < lines.len() {
        let first = line;
        let from = next;
        let mut last = line;
        // The tokens that start on this line, and on the line where a token of it ends.
        loop {
            let (_, end) = lines[last];
            while next < toks.len() && toks[next].tok != Tok::Eof && toks[next].span.start <= end {
                next += 1;
            }
            if next > from {
                let tail = &toks[next - 1];
                let end_line = line_at(lines, tail.span.end.saturating_sub(1).max(tail.span.start));
                if end_line > last {
                    last = end_line;
                    continue;
                }
            }
            break;
        }
        let after = if next > from { toks[next - 1].span.end } else { lines[last].0 };
        let rest = src[after.min(lines[last].1)..lines[last].1].trim();
        let comment = rest.starts_with("//").then(|| rest.trim_end().to_string());
        rows.push(Row { first, last, toks: from..next, comment });
        line = last + 1;
    }
    rows
}

/// The tokens of `src` the rows are made of: the lexer's without the line ends it adds.
fn plain(toks: Vec<Token>, roles: Vec<Role>) -> (Vec<Token>, Vec<Role>) {
    toks.into_iter().zip(roles).filter(|(token, _)| token.tok != Tok::Newline).unzip()
}

fn is_open(tok: &Tok) -> bool {
    matches!(tok, Tok::LParen | Tok::LBracket | Tok::LBrace)
}

fn is_close(tok: &Tok) -> bool {
    matches!(tok, Tok::RParen | Tok::RBracket | Tok::RBrace)
}

fn is_keyword(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Var | Tok::If | Tok::Else | Tok::While | Tok::For | Tok::In | Tok::Return | Tok::Break | Tok::Continue | Tok::Is | Tok::Or | Tok::New | Tok::Read | Tok::Ref | Tok::Public | Tok::Readonly | Tok::Use | Tok::Struct | Tok::Enum | Tok::Match | Tok::Try
    )
}

/// Words the parser reads where they stand besides `parser::WORDS`, after which `(` may start
/// what they take: `when (a ?? 0) > 0`, `as (x)`.
const WORDS_READ_WHERE_THEY_STAND: &[&str] = &["when", "as", "not", "from", "select", "with", "and", "cancelled", "ended", "align", "packed", "union", "alias", "distinct", "test", "embed"];

/// A token a value ends with: after it, `-` takes two values and `(` calls.
fn ends_value(tok: &Tok, role: Role) -> bool {
    matches!(tok, Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) | Tok::Interp(_) | Tok::True | Tok::False | Tok::Null | Tok::RParen | Tok::RBracket)
        || (role == Role::Type && matches!(tok, Tok::Gt | Tok::Question | Tok::Star))
}

/// An operator `spaceAroundOperators` spaces, when it takes two values.
fn is_binary(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Plus | Tok::Minus | Tok::Star | Tok::Slash | Tok::Percent | Tok::Eq | Tok::Ne | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge | Tok::AndAnd | Tok::OrOr | Tok::Amp | Tok::Pipe | Tok::Caret | Tok::Shl | Tok::QuestionQuestion
    )
}

/// What is always spaced: an assignment, `=>`, and `?` and `:` of `c ? a : b`.
fn is_spaced(tok: &Tok) -> bool {
    matches!(tok, Tok::Assign | Tok::FatArrow | Tok::PlusEq | Tok::MinusEq | Tok::StarEq | Tok::SlashEq | Tok::PercentEq | Tok::AmpEq | Tok::PipeEq | Tok::CaretEq | Tok::ShlEq | Tok::ShrEq | Tok::Question | Tok::Colon)
}

/// Whether a space comes between the tokens `a` and `b` of a line; `None` keeps what the author
/// wrote (one space for any).
fn space(settings: &Settings, file: &Tokens, row_start: usize, at: usize) -> Option<bool> {
    let (toks, roles) = (file.toks, file.roles);
    let (a, ra) = (&toks[at - 1].tok, roles[at - 1]);
    let (b, rb) = (&toks[at].tok, roles[at]);
    // A line never starts with an operator that takes two values: the first token is a sign.
    let before_a = (at >= row_start + 2).then(|| (&toks[at - 2].tok, roles[at - 2]));
    let after_b = toks.get(at + 1).map(|token| &token.tok);
    // `-` and `^` are signs of one value where no value comes before them.
    let a_unary = match a {
        Tok::Bang | Tok::Tilde => true,
        Tok::Minus | Tok::Caret => !before_a.is_some_and(|(tok, role)| ends_value(tok, role)),
        _ => false,
    };
    let b_unary = matches!(b, Tok::Bang | Tok::Tilde) || (matches!(b, Tok::Minus | Tok::Caret) && !ends_value(a, ra));
    if *b == Tok::Comma {
        return Some(false);
    }
    if *a == Tok::Comma {
        return Some(true);
    }
    if matches!(a, Tok::Dot | Tok::DotDot | Tok::DotDotEq) || matches!(b, Tok::Dot | Tok::DotDot | Tok::DotDotEq) {
        return Some(false);
    }
    // `x?.name`.
    if *b == Tok::Question && rb != Role::Type && after_b == Some(&Tok::Dot) {
        return Some(false);
    }
    if rb == Role::Label {
        return Some(false);
    }
    // `) from a`, `) where T : IComparable`: a word of the head of a function, which is no name
    // there, so it does not keep what the author wrote as a name after `)` does.
    if rb == Role::Clause {
        return Some(true);
    }
    if ra == Role::Label {
        return Some(true);
    }
    // `>>` is two `>` with nothing between them, so between two `>` what the author wrote stays;
    // but the `>` that closes a type stands against the one before it: `List<List<int>>`.
    if *a == Tok::Gt && *b == Tok::Gt {
        return (rb == Role::Type).then_some(false);
    }
    // The signs of a type: `List<int>`, `int?`, `byte*`, `byte[16]`.
    if rb == Role::Type && matches!(b, Tok::Lt | Tok::Gt | Tok::Question | Tok::Star | Tok::LBracket | Tok::RBracket) {
        return Some(false);
    }
    if ra == Role::Type && matches!(a, Tok::Lt | Tok::LBracket) {
        return Some(false);
    }
    if ra == Role::Type && *a == Tok::Gt && *b == Tok::LParen {
        return Some(false);
    }
    match (a, b) {
        (Tok::LParen, Tok::RParen) | (Tok::LBracket, Tok::RBracket) | (Tok::LBrace, Tok::RBrace) => return Some(false),
        (Tok::LParen, _) | (_, Tok::RParen) => return Some(settings.space_in_parens),
        (Tok::LBracket, _) | (_, Tok::RBracket) => return Some(settings.space_in_brackets),
        // The braces of an item of a list (`{ {"x", 10} }`) hold it tight.
        (Tok::LBrace, _) => return Some(settings.space_in_braces && !file.item[at - 1]),
        (_, Tok::RBrace) => return Some(settings.space_in_braces && !file.item[at]),
        (_, Tok::LBrace) => return Some(true),
        _ => {}
    }
    if a_unary {
        return Some(false);
    }
    // `(long)count` is a cast, `(a) - b` a difference: what follows `)` keeps what the author
    // wrote.
    if *a == Tok::RParen && (is_keyword(b) || matches!(b, Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) | Tok::Interp(_) | Tok::True | Tok::False | Tok::Null | Tok::Minus | Tok::Caret | Tok::Tilde | Tok::Bang)) {
        return None;
    }
    // `(long)-1` and `(a) - 1` alike: after `)`, `-` keeps what the author wrote on both sides.
    if matches!(a, Tok::Minus | Tok::Caret) && before_a.is_some_and(|(tok, _)| *tok == Tok::RParen) {
        return None;
    }
    if matches!(b, Tok::LParen | Tok::LBracket) {
        if ends_value(a, ra) {
            // `await (x)`, `lock (x) as c`: a word of the language read where it stands keeps
            // what the author wrote.
            if let Tok::Ident(word) = a {
                if crate::parser::WORDS.contains(&word.as_str()) || WORDS_READ_WHERE_THEY_STAND.contains(&word.as_str()) {
                    return None;
                }
            }
            return Some(false);
        }
        if is_keyword(a) {
            return Some(true);
        }
    }
    let binary_a = is_binary(a) && ra != Role::Type && !a_unary;
    let binary_b = is_binary(b) && rb != Role::Type && !b_unary;
    if binary_a || binary_b {
        return Some(settings.space_around_operators);
    }
    if is_spaced(a) || is_spaced(b) {
        return Some(true);
    }
    if is_keyword(a) || is_keyword(b) {
        return Some(true);
    }
    if b_unary {
        return None;
    }
    if ends_value(a, ra) && matches!(b, Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) | Tok::Interp(_) | Tok::True | Tok::False | Tok::Null) {
        return Some(true);
    }
    None
}

/// The tokens of a file and what `fmt` knows of each.
struct Tokens<'a> {
    toks: &'a [Token],
    roles: &'a [Role],
    /// The brace is of an item of a list that holds no braces: `{` after `{` or `,`, and its `}`.
    item: Vec<bool>,
    /// The token that closes each bracket, or `usize::MAX`.
    closer: Vec<usize>,
}

impl<'a> Tokens<'a> {
    fn new(toks: &'a [Token], roles: &'a [Role]) -> Tokens<'a> {
        let mut item = vec![false; toks.len()];
        let mut closer = vec![usize::MAX; toks.len()];
        let mut open: Vec<usize> = Vec::new();
        for (at, token) in toks.iter().enumerate() {
            if is_open(&token.tok) {
                open.push(at);
                item[at] = token.tok == Tok::LBrace && at > 0 && matches!(toks[at - 1].tok, Tok::LBrace | Tok::Comma);
            } else if is_close(&token.tok) {
                if let Some(opener) = open.pop() {
                    closer[opener] = at;
                    // An item that holds items (`{ {1, 2}, {3, 4} }` of an array of arrays of
                    // arrays) is spaced as the list around it.
                    if item[opener] && toks[opener + 1..at].iter().any(|inner| inner.tok == Tok::LBrace) {
                        item[opener] = false;
                    }
                    item[at] = item[opener];
                }
            }
        }
        Tokens { toks, roles, item, closer }
    }
}

/// A level of brackets open at the end of a line: what is inside it is written `inside` steps
/// in, the line that closes it `close` steps.
struct Level {
    open: usize,
    inside: usize,
    close: usize,
    /// Opened by `{` alone: a line end inside it ends a statement.
    braces: bool,
    /// The state of the statement around it, taken back when it closes.
    continuing: bool,
    statement: usize,
}

fn indent_text(settings: &Settings, steps: usize) -> String {
    match settings.indent {
        Indent::Spaces(n) => " ".repeat(steps * n as usize),
        Indent::Tabs => "\t".repeat(steps),
    }
}

/// The width a line shows at, a tab as four columns.
fn width(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// What a file is written as: the pieces of its lines, given the spans of the `use` lines that
/// bring nothing (2464), which go. The file must parse.
pub fn pieces(src: &str, settings: &Settings, unused: &[Span]) -> Result<Vec<Piece>, Diag> {
    Ok(laid_out(src, settings, unused)?.0)
}

/// The pieces of `pieces`, and where each `>` that closes a type starts in `src`: `check_same`
/// lets such a one come to touch the `>` before it.
fn laid_out(src: &str, settings: &Settings, unused: &[Span]) -> Result<(Vec<Piece>, Vec<usize>), Diag> {
    // A file nested deep is read as the checker reads it, on a stack large enough.
    let crate::parser::Marked { toks, roles, .. } = crate::on_large_stack(|| crate::parser::roles(src))?;
    let (toks, roles) = plain(toks, roles);
    let closes: Vec<usize> = toks.iter().zip(&roles).filter(|(token, role)| token.tok == Tok::Gt && **role == Role::Type).map(|(token, _)| token.span.start).collect();
    let lines = lines_of(src);
    let rows = rows_of(src, &lines, &toks);
    let file = Tokens::new(&toks, &roles);
    let mut row_of = vec![0usize; toks.len()];
    for (at, row) in rows.iter().enumerate() {
        for token in row.toks.clone() {
            row_of[token] = at;
        }
    }
    let newline = if settings.crlf { "\r\n" } else { "\n" };

    // The code of each row, without the start of its line, and how far in it is written.
    let mut codes: Vec<String> = Vec::with_capacity(rows.len());
    let mut steps: Vec<usize> = Vec::with_capacity(rows.len());
    let mut levels: Vec<Level> = Vec::new();
    let mut continuing = false;
    let mut statement = 0usize;
    for row in &rows {
        let base = levels.last().map_or(0, |level| level.inside);
        if row.toks.is_empty() {
            steps.push(base + if continuing { settings.continuation_indent as usize } else { 0 });
            codes.push(String::new());
            continue;
        }
        let first = &toks[row.toks.start].tok;
        // `where T : IComparable` on a line of its own goes on with the head of its function.
        let asks = row.toks.len() >= 3
            && matches!(first, Tok::Ident(word) if word == "where")
            && matches!(toks[row.toks.start + 1].tok, Tok::Ident(_))
            && toks[row.toks.start + 2].tok == Tok::Colon;
        let step = if is_close(first) && !levels.is_empty() {
            levels.last().map_or(0, |level| level.close)
        } else if continuing || *first == Tok::Dot || asks {
            base + settings.continuation_indent as usize
        } else {
            statement = base;
            base
        };
        steps.push(step);
        // The code, each token as written, with the spaces between them that the settings say.
        let mut code = String::new();
        let old_start = src[lines[row.first].0..].len() - src[lines[row.first].0..].trim_start_matches([' ', '\t']).len();
        let new_start = indent_text(settings, step);
        let shift: isize = match settings.indent {
            Indent::Spaces(_) if src[lines[row.first].0..lines[row.first].0 + old_start].bytes().all(|b| b == b' ') => new_start.len() as isize - old_start as isize,
            _ => 0,
        };
        for at in row.toks.clone() {
            if at > row.toks.start {
                let author = toks[at - 1].span.end < toks[at].span.start;
                if space(settings, &file, row.toks.start, at).unwrap_or(author) {
                    code.push(' ');
                }
            }
            code.push_str(&token_text(src, &toks[at], shift));
        }
        codes.push(code);
        // The brackets it leaves open, and those of lines before that it closes.
        let mut pending: Vec<usize> = Vec::new();
        for at in row.toks.clone() {
            let tok = &toks[at].tok;
            if is_open(tok) {
                pending.push(at);
            } else if is_close(tok) && pending.pop().is_none() {
                // A bracket of a line before.
                if let Some(level) = levels.last_mut() {
                    level.open -= 1;
                    if level.open == 0 {
                        let level = levels.pop().expect("there is a level");
                        continuing = level.continuing;
                        statement = level.statement;
                    }
                }
            }
        }
        let last = &toks[row.toks.end - 1].tok;
        if !pending.is_empty() {
            // A block is in from the statement that opens it; what is inside `(` or `[` is in
            // from the line that opens it.
            let braces = pending.iter().all(|at| toks[*at].tok == Tok::LBrace);
            let close = if braces { statement } else { step };
            // What is inside `(` closed on a line that opens a block (`f(a,` / `b) {`) is one
            // step further in than the block, which it would read as part of.
            let closing = file.closer[pending[0]];
            let further = !braces
                && closing != usize::MAX
                && rows[row_of[closing]].toks.start != closing
                && toks[rows[row_of[closing]].toks.end - 1].tok == Tok::LBrace;
            let inside = close + 1 + if further { settings.continuation_indent.max(1) as usize } else { 0 };
            levels.push(Level { open: pending.len(), inside, close, braces, continuing, statement });
            continuing = false;
            statement = inside;
        } else {
            // Inside `(` and `[` a line end ends nothing, and a line goes on as the one before.
            let in_parens = levels.last().is_some_and(|level| !level.braces);
            // The `>` that ends a type (`alias B = List<A>`) is not an operator left waiting.
            let of_type = roles[row.toks.end - 1] == Role::Type;
            continuing = !in_parens && !of_type && last.continues_line() && *last != Tok::Comma && !is_open(last);
        }
    }

    // The `use` lines that go, and the runs of `use` lines that are put in order.
    let is_use = |row: &Row| {
        let mut kinds = toks[row.toks.clone()].iter().map(|token| &token.tok);
        kinds.next() == Some(&Tok::Use) && row.toks.len() >= 2 && kinds.enumerate().all(|(at, tok)| if at % 2 == 0 { matches!(tok, Tok::Ident(_)) } else { *tok == Tok::Dot }) && row.toks.len().is_multiple_of(2)
    };
    let gone: Vec<bool> = rows
        .iter()
        .map(|row| settings.remove_unused_uses && is_use(row) && unused.iter().any(|span| row.toks.clone().any(|at| toks[at].span.start == span.start)))
        .collect();

    // How many empty lines each run of empty lines, and of `use` lines that go, keeps: by the
    // row it starts at.
    let skipped = |at: usize| rows[at].is_blank() || gone[at];
    let mut kept = vec![0usize; rows.len()];
    let mut at = 0;
    let mut written_any = false;
    while at < rows.len() {
        if !skipped(at) {
            written_any = true;
            at += 1;
            continue;
        }
        let mut end = at;
        let mut blanks = 0;
        while end < rows.len() && skipped(end) {
            blanks += usize::from(rows[end].is_blank());
            end += 1;
        }
        let after_open = (0..at).rev().find(|before| !skipped(*before)).is_some_and(|before| !rows[before].toks.is_empty() && toks[rows[before].toks.end - 1].tok == Tok::LBrace);
        let before_close = end < rows.len() && !rows[end].toks.is_empty() && toks[rows[end].toks.start].tok == Tok::RBrace;
        kept[at] = match !written_any || end == rows.len() || (!settings.blank_after_open && (after_open || before_close)) {
            true => 0,
            false => blanks.min(settings.blank_lines as usize),
        };
        at = end;
    }
    // The row written next after `at`, and whether an empty line is written between them: what
    // follows each other is what is written so, not what was.
    let next_after = |at: usize| -> Option<(usize, bool)> {
        let mut next = at + 1;
        let mut gap = false;
        while next < rows.len() && skipped(next) {
            gap |= kept[next] > 0;
            next += 1;
        }
        (next < rows.len()).then_some((next, gap))
    };

    // The comments at the ends of lines: one column for the lines in a row that have one.
    let mut columns: Vec<usize> = vec![0; rows.len()];
    let has = |row: &Row| row.comment.is_some() && !row.toks.is_empty() && row.first == row.last;
    let mut at = 0;
    while at < rows.len() {
        if !has(&rows[at]) || gone[at] {
            at += 1;
            continue;
        }
        let mut run = vec![at];
        if settings.align_comments {
            while let Some((next, false)) = next_after(*run.last().expect("a row")) {
                if !has(&rows[next]) {
                    break;
                }
                run.push(next);
            }
        }
        let column = run.iter().map(|row| width(&indent_text(settings, steps[*row])) + width(&codes[*row])).max().unwrap_or(0) + settings.comment_gap as usize;
        for row in &run {
            columns[*row] = column;
        }
        at = run.last().expect("a row") + 1;
    }

    // Each row written whole.
    let written: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(at, row)| {
            if row.is_blank() {
                return String::new();
            }
            let start = indent_text(settings, steps[at]);
            let mut line = format!("{start}{}", codes[at]);
            if let Some(comment) = &row.comment {
                if row.toks.is_empty() {
                    line.push_str(comment);
                } else {
                    let gap = match row.first == row.last {
                        true => columns[at].saturating_sub(width(&line)).max(settings.comment_gap as usize),
                        false => settings.comment_gap as usize,
                    };
                    line.push_str(&" ".repeat(gap));
                    line.push_str(comment);
                }
            }
            line.replace('\n', newline)
        })
        .collect();

    // The pieces: a run of empty lines is one, a run of `use` lines is one, each other row one.
    let mut pieces: Vec<Piece> = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        if skipped(at) {
            let mut end = at;
            while end < rows.len() && skipped(end) {
                end += 1;
            }
            pieces.push(Piece { first: rows[at].first, last: rows[end - 1].last + 1, text: newline.repeat(kept[at]) });
            at = end;
            continue;
        }
        if settings.sort_uses && is_use(&rows[at]) {
            let mut run = vec![at];
            while let Some((next, false)) = next_after(*run.last().expect("a row")) {
                if !is_use(&rows[next]) {
                    break;
                }
                run.push(next);
            }
            let last = *run.last().expect("a row");
            let mut lines: Vec<&String> = run.iter().map(|row| &written[*row]).collect();
            lines.sort_by(|a, b| a.trim_start().cmp(b.trim_start()));
            let text: String = lines.iter().map(|line| format!("{line}{newline}")).collect();
            pieces.push(Piece { first: rows[at].first, last: rows[last].last + 1, text });
            at = last + 1;
            continue;
        }
        pieces.push(Piece { first: rows[at].first, last: rows[at].last + 1, text: format!("{}{newline}", written[at]) });
        at += 1;
    }
    Ok((pieces, closes))
}

/// A token as written. A text between three quotes that goes over lines has its lines moved as
/// far as the line it starts on moved, which leaves its value as it was: what is in front of the
/// closing quotes is taken off each line.
fn token_text(src: &str, token: &Token, shift: isize) -> String {
    let text = &src[token.span.start..token.span.end];
    if !text.contains('\n') {
        return text.to_string();
    }
    let text = text.replace("\r\n", "\n");
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or_default().to_string();
    let rest: Vec<&str> = lines.collect();
    let fits = shift >= 0 || rest.iter().all(|line| line.trim().is_empty() || line.bytes().take(shift.unsigned_abs()).all(|b| b == b' ') && line.len() >= shift.unsigned_abs());
    let mut out = first;
    for line in rest {
        out.push('\n');
        if line.trim().is_empty() || !fits {
            out.push_str(line);
        } else if shift >= 0 {
            out.push_str(&" ".repeat(shift as usize));
            out.push_str(line);
        } else {
            out.push_str(&line[shift.unsigned_abs()..]);
        }
    }
    out
}

/// The pieces of `src` that `format` changes, for an editor (2462): what it writes is checked
/// as `format` checks it.
pub fn changed(src: &str, settings: &Settings, unused: &[Span]) -> Result<Vec<Piece>, Diag> {
    let (pieces, closes) = laid_out(src, settings, unused)?;
    let text: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
    check_same(src, &text, unused, &closes)?;
    let starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let offset = |line: usize| starts.get(line).copied().unwrap_or(src.len()).min(src.len());
    Ok(pieces.into_iter().filter(|piece| src[offset(piece.first)..offset(piece.last)] != piece.text).collect())
}

/// The file written in the layout of `settings`, the `use` lines at `unused` gone.
pub fn format(src: &str, settings: &Settings, unused: &[Span]) -> Result<String, Diag> {
    let (pieces, closes) = laid_out(src, settings, unused)?;
    let text: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
    check_same(src, &text, unused, &closes)?;
    Ok(text)
}

/// A token as `check_same` compares it: its kind, the text of a `$"..."`, and whether a `>` touches
/// the one before (`None` for a `>` that closes a type, which is the same touching or apart).
type Compared = (Tok, String, Option<bool>);

/// The tokens with each run of `use` lines in one order, as `sortUses` puts them: the order of
/// the `use` lines is not part of what a program does.
fn uses_in_order<T: Clone>(tokens: Vec<(Compared, T)>) -> Vec<(Compared, T)> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut at = 0;
    while at < tokens.len() {
        let mut run: Vec<Vec<(Compared, T)>> = Vec::new();
        while tokens.get(at).is_some_and(|((tok, _, _), _)| *tok == Tok::Use) {
            let end = tokens[at..].iter().position(|((tok, _, _), _)| *tok == Tok::Newline).map_or(tokens.len(), |end| at + end + 1);
            run.push(tokens[at..end].to_vec());
            at = end;
        }
        if run.is_empty() {
            out.push(tokens[at].clone());
            at += 1;
            continue;
        }
        run.sort_by_key(|line| line.iter().map(|((tok, _, _), _)| format!("{tok:?}")).collect::<Vec<_>>());
        out.extend(run.into_iter().flatten());
    }
    out
}

/// What `fmt` promises (2460): the text it writes gives the same tokens, the same line ends and
/// the same comments as the text it read, but for the `use` lines that went. A difference is a
/// mistake in `fmt`, and nothing is written. `closes` are the starts in `before` of each `>` that
/// closes a type: the tokens of both texts are counted alike, so the place of one among those kept
/// of `before` is its place among those of `after`.
fn check_same(before: &str, after: &str, unused: &[Span], closes: &[usize]) -> Result<(), Diag> {
    let mistake = |what: &str, at: Span| Err(Diag::error(at, format!("sg fmt would change {what} here: this is a mistake in sg fmt, and the file is left as it was")).note("please report it, with the file"));
    let whole = Span::new(0, 0);
    let Ok(old) = lex(before, Span::new(0, before.len()), false) else { return mistake("the tokens", whole) };
    let Ok(new) = lex(after, Span::new(0, after.len()), false) else { return mistake("the tokens", whole) };
    // The tokens of the lines that went are left out of the old, with the line end after them.
    let lines = lines_of(before);
    let gone_lines: Vec<usize> = unused.iter().map(|span| line_at(&lines, span.start)).collect();
    let kept = |tokens: &[Token], src: &str, drop: bool| -> Vec<(Compared, Span)> {
        let lines = lines_of(src);
        let mut out: Vec<(Compared, Span)> = Vec::new();
        for (at, token) in tokens.iter().enumerate() {
            if drop && gone_lines.contains(&line_at(&lines, token.span.start)) {
                continue;
            }
            // Two `>` with nothing between them are a shift: that they touch is kept too.
            let touches = Some(at > 0 && token.tok == Tok::Gt && tokens[at - 1].tok == Tok::Gt && tokens[at - 1].span.end == token.span.start);
            // A `$"..."` is its texts and the code of its values: a `$"""` that goes over lines
            // has its lines moved with the line it starts on, which changes no text of it.
            let text = match &token.tok {
                Tok::Interp(parts) => parts
                    .iter()
                    .map(|part| match part {
                        crate::lexer::Part::Text(text) => format!("text {text:?}\n"),
                        crate::lexer::Part::Code(span, spec) => format!("code {:?} {:?}\n", &src[span.start..span.end], spec.as_ref().map(|spec| (spec.width, spec.letter))),
                    })
                    .collect(),
                _ => String::new(),
            };
            let tok = match &token.tok {
                Tok::Interp(_) => Tok::Interp(Vec::new()),
                other => other.clone(),
            };
            // Two line ends in a row come from a line that went; the line end at the end of the
            // file is written whether the file had one or not (choice 2683).
            if tok == Tok::Newline && (out.last().is_none_or(|((last, _, _), _)| *last == Tok::Newline) || tokens.get(at + 1).is_some_and(|next| next.tok == Tok::Eof)) {
                continue;
            }
            out.push(((tok, text, touches), token.span));
        }
        out
    };
    // The `>` that closes a type is no half of a shift: `List<List<int> >` and `List<List<int>>`
    // are one type, so whether it touches is left out on both sides.
    let mut old_kept = kept(&old, before, true);
    let mut new_kept = kept(&new, after, false);
    for (at, ((_, _, touches), span)) in old_kept.iter_mut().enumerate() {
        if closes.binary_search(&span.start).is_ok() {
            *touches = None;
            if let Some(((Tok::Gt, _, touches), _)) = new_kept.get_mut(at) {
                *touches = None;
            }
        }
    }
    let (old_kept, new_kept) = (uses_in_order(old_kept), uses_in_order(new_kept));
    if let Some(at) = (0..old_kept.len().max(new_kept.len())).find(|at| old_kept.get(*at).map(|(token, _)| token) != new_kept.get(*at).map(|(token, _)| token)) {
        let span = old_kept.get(at).or(old_kept.last()).map_or(whole, |(_, span)| *span);
        return mistake("the tokens", span);
    }
    let comments = |src: &str, tokens: &[Token], drop: bool| -> Vec<String> {
        let lines = lines_of(src);
        let tokens: Vec<Token> = tokens.iter().filter(|token| token.tok != Tok::Newline).cloned().collect();
        rows_of(src, &lines, &tokens)
            .into_iter()
            .filter(|row| !drop || !gone_lines.iter().any(|line| (row.first..=row.last).contains(line)))
            .filter_map(|row| row.comment)
            .collect()
    };
    if comments(before, &old, true) != comments(after, &new, false) {
        return mistake("a comment", whole);
    }
    Ok(())
}

/// A name the naming rule (2470) writes otherwise.
#[derive(Clone, PartialEq, Debug)]
pub struct Misnamed {
    pub span: Span,
    pub named: Named,
    pub written: String,
    /// The name as the rule writes it; empty when nothing is left (`__`).
    pub wanted: String,
}

impl Misnamed {
    pub fn message(&self) -> String {
        let (what, written) = (self.named.word(), &self.written);
        match (self.wanted.is_empty(), self.named.pascal()) {
            (true, _) => format!("the {what} `{written}`: `_` is a name only alone"),
            (false, true) => format!("the {what} `{written}` is named `{}` (PascalCase)", self.wanted),
            (false, false) => format!("the {what} `{written}` is named `{}` (camelCase)", self.wanted),
        }
    }
}

/// `name` as the naming rule writes a name in PascalCase or camelCase (2472): the words that
/// `_` parts joined, each with a capital letter, a word in capitals as a word (`MAX_SIZE` is
/// `MaxSize`), and in camelCase the capitals it starts with small (`IOError` is `ioError`).
pub fn named_as(name: &str, pascal: bool) -> String {
    let mut joined: Vec<char> = Vec::new();
    for part in name.split('_').filter(|part| !part.is_empty()) {
        let shouted = part.chars().any(char::is_alphabetic) && !part.chars().any(char::is_lowercase);
        let mut chars = part.chars();
        joined.extend(chars.next().into_iter().flat_map(char::to_uppercase));
        match shouted {
            true => joined.extend(chars.flat_map(char::to_lowercase)),
            false => joined.extend(chars),
        }
    }
    if !pascal {
        // The capitals it starts with, but the last of them when a small letter follows it: the
        // `E` of `IOError` starts a word.
        let mut at = 0;
        while at < joined.len() && joined[at].is_uppercase() && !(at > 0 && joined.get(at + 1).is_some_and(|next| next.is_lowercase())) {
            at += 1;
        }
        let small: Vec<char> = joined[..at].iter().flat_map(|c| c.to_lowercase()).collect();
        joined.splice(..at, small);
    }
    joined.into_iter().collect()
}

/// Whether `name`, of a kind named in PascalCase or not, keeps the naming rule: no `_` but alone,
/// and a capital letter at the start or not (2470). How a word in capitals is written is not
/// looked at (2474): `CULong` and `pointXYZ` keep it.
pub fn keeps_rule(name: &str, pascal: bool) -> bool {
    if name == "_" {
        return true;
    }
    let first = name.chars().next().unwrap_or('a');
    !name.contains('_') && (first.is_uppercase() == pascal || (!first.is_uppercase() && !first.is_lowercase()))
}

/// The names `src` declares against the naming rule, in the order they are written (2471): the
/// names of `extern` blocks and of exported functions are C's and are not looked at (2473). The
/// file must parse.
pub fn misnamed(src: &str) -> Result<Vec<Misnamed>, Diag> {
    let names = crate::on_large_stack(|| crate::parser::roles(src))?.names;
    let mut found: Vec<Misnamed> = names
        .into_iter()
        .filter_map(|(span, named)| {
            let written = &src[span.start..span.end];
            if keeps_rule(written, named.pascal()) {
                return None;
            }
            let wanted = named_as(written, named.pascal());
            // The name of an interface starts with `I` and a capital letter (choice 2905).
            let wanted = match named == Named::Interface && !wanted.is_empty() && !crate::diag::named_as_interface(&wanted) {
                true => format!("I{wanted}"),
                false => wanted,
            };
            // A name in letters that have no capitals (`名前`) is written as it can be.
            (wanted != written).then(|| Misnamed { span, named, written: written.to_string(), wanted })
        })
        .collect();
    found.sort_by_key(|name| name.span.start);
    found.dedup_by_key(|name| name.span.start);
    Ok(found)
}

/// Where `offset` is in `src`: its line and column, each from 1, the column in characters.
fn line_column(src: &str, offset: usize) -> (usize, usize) {
    let before = &src[..offset];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    (before.matches('\n').count() + 1, before[line_start..].chars().count() + 1)
}

/// The spans, in the text of each file, of the `use` lines that bring nothing, for the files of
/// the program at `root` (2464). Nothing when the program has an error: what a `use` brings is
/// known only of a program that checks.
fn unused_of(root: &Path, open: &std::collections::HashMap<PathBuf, String>) -> Vec<(PathBuf, Span)> {
    // Every module of a program's folder, with its tests: a `use` a test alone needs is used.
    let Ok(sources) = crate::source::load_over(root, crate::lsp::reads_every_module(root), open) else { return Vec::new() };
    let Ok(spans) = crate::unused_uses(&sources) else { return Vec::new() };
    spans
        .into_iter()
        .filter_map(|span| {
            let file = sources.file_at(span.start);
            let path = std::fs::canonicalize(&file.path).ok()?;
            Some((path, Span::new(span.start - file.start, span.end - file.start)))
        })
        .collect()
}

/// The `use` lines of the file `path`, whose text is `text`, that bring nothing.
pub fn unused_in(path: &Path, text: &str) -> Vec<Span> {
    let Ok(file) = std::fs::canonicalize(path) else { return Vec::new() };
    let root = crate::lsp::program_of(&file);
    let open = std::collections::HashMap::from([(file.clone(), text.to_string())]);
    unused_of(&root, &open).into_iter().filter(|(of, _)| *of == file).map(|(_, span)| span).collect()
}

/// The `.sg` files `path` names: itself, or those in it and in the folders inside it, but for
/// folders whose name starts with `.`, `target`, and links, which are not followed.
fn files_under(path: &Path, out: &mut Vec<PathBuf>) {
    if !path.is_dir() {
        out.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        out.push(path.to_path_buf());
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() || name.starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            if name != "target" {
                files_under(&entry.path(), out);
            }
        } else if kind.is_file() && name.ends_with(".sg") {
            out.push(entry.path());
        }
    }
}

/// `text` written over the file `path`: into a new file beside it, with its permissions, put in
/// its place, so that the file is never half written (2460).
fn write_over(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::fs::canonicalize(path)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let new = folder.join(format!(".{name}.{}-{}.fmt", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let permissions = std::fs::metadata(&path)?.permissions();
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::set_permissions(&new, permissions)
    });
    if let Err(error) = written.and_then(|()| std::fs::rename(&new, &path)) {
        let _ = std::fs::remove_file(&new);
        return Err(error);
    }
    Ok(())
}

/// The settings for the files of `folder`, told once for each `sg.format` (2452b), or those of
/// `given` when `--settings` names a file.
struct SettingsCache {
    given: Option<(Settings, PathBuf)>,
    found: std::collections::HashMap<PathBuf, Settings>,
}

impl SettingsCache {
    fn new(given: Option<&Path>) -> SettingsCache {
        let given = given.map(|path| {
            let (settings, warnings) = read_settings(path);
            tell_warnings(path, &warnings);
            (settings, path.to_path_buf())
        });
        SettingsCache { given, found: Default::default() }
    }

    fn of(&mut self, file: &Path) -> Settings {
        if let Some((settings, _)) = &self.given {
            return *settings;
        }
        let folder = std::fs::canonicalize(file).ok().and_then(|file| file.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
        let Some(path) = find_settings(&folder) else { return Settings::default() };
        if let Some(settings) = self.found.get(&path) {
            return *settings;
        }
        let (settings, warnings) = read_settings(&path);
        tell_warnings(&path, &warnings);
        self.found.insert(path, settings);
        settings
    }
}

/// A path as it is shown: from the current folder when it is inside it.
fn shown(path: &Path) -> String {
    let here = std::env::current_dir().ok().and_then(|here| std::fs::canonicalize(here).ok());
    match here.as_deref().and_then(|here| path.strip_prefix(here).ok()) {
        Some(inside) => inside.display().to_string(),
        None => path.display().to_string(),
    }
}

fn tell_warnings(path: &Path, warnings: &[Warning]) {
    let path = shown(path);
    for warning in warnings {
        match warning.line {
            0 => eprintln!("{}", plain::message(&format!("warning: {path}: {}", warning.message))),
            line => eprintln!("{}", plain::message(&format!("warning: {path}:{line}: {}", warning.message))),
        }
    }
}

/// The file in the folder of the cache whose being there says the note of `removeUnusedUses` was
/// given on this machine (2469).
const TOLD: &str = "fmt-told-unused-uses";

/// Tells once on this machine that `removeUnusedUses` checks the program of each file (2469): the
/// mark is a file in the folder of the cache; where it cannot be made, the note is given each time.
fn tell_once_of_checks() {
    let mark = crate::fetch::cache().map(|folder| folder.join(TOLD));
    if mark.as_ref().is_ok_and(|mark| mark.exists()) {
        return;
    }
    eprintln!("note: removeUnusedUses checks the program of each file it lays out, so a run over many files takes longer; this is said once on this machine");
    // The mark is a file made new in the user's own cache: a link with its name is not written
    // through, and a cache others can write gets none (choice 2648).
    if let Ok(cache) = crate::fetch::made_cache() {
        let _ = std::fs::OpenOptions::new().write(true).create_new(true).open(cache.join(TOLD));
    }
}

/// The most bytes `sg fmt -` reads.
const MAX_INPUT: u64 = 64 << 20;

/// `sg fmt` (2459): gives the exit code.
pub fn command(args: &[String]) -> u8 {
    const USAGE: &str = "usage: sg fmt [--check] [--settings sg.format] [file.sg | folder]...\n       sg fmt [--settings sg.format] [--stdin-path file.sg] -\n       sg fmt --init\n       sg fmt --settings-used file.sg";
    // A file is no reason to reach the network: packages come from the cache alone.
    crate::fetch::fetch_nothing();
    let usage = || {
        eprintln!("{USAGE}");
        2
    };
    let (mut check, mut stdin, mut init) = (false, false, false);
    let (mut stdin_path, mut given, mut used) = (None, None, None);
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--check" if !check => check = true,
            "--init" if !init => init = true,
            "-" if !stdin => stdin = true,
            "--stdin-path" if stdin_path.is_none() => match rest.next() {
                Some(path) => stdin_path = Some(PathBuf::from(path)),
                None => return usage(),
            },
            "--settings" if given.is_none() => match rest.next() {
                Some(path) => given = Some(PathBuf::from(path)),
                None => return usage(),
            },
            "--settings-used" if used.is_none() => match rest.next() {
                Some(path) => used = Some(PathBuf::from(path)),
                None => return usage(),
            },
            _ if arg.starts_with('-') && arg.len() > 1 => return usage(),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if init {
        if check || stdin || stdin_path.is_some() || given.is_some() || used.is_some() || !paths.is_empty() {
            return usage();
        }
        if Path::new(FILE).exists() {
            eprintln!("error: there is an `{FILE}` here already");
            return 1;
        }
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(FILE).and_then(|mut file| std::io::Write::write_all(&mut file, template().as_bytes()));
        return match written {
            Ok(()) => {
                println!("wrote {FILE}");
                0
            }
            Err(error) => {
                eprintln!("error: cannot write {FILE}: {error}");
                1
            }
        };
    }
    if let Some(file) = used {
        if check || stdin || stdin_path.is_some() || !paths.is_empty() {
            return usage();
        }
        return settings_used(&file, given.as_deref());
    }
    let mut cache = SettingsCache::new(given.as_deref());
    if stdin {
        if check || !paths.is_empty() {
            return usage();
        }
        return format_stdin(stdin_path.as_deref(), &mut cache);
    }
    if stdin_path.is_some() {
        return usage();
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    let mut files = Vec::new();
    for path in &paths {
        if !path.exists() {
            eprintln!("error: {} is not there", plain::line(&path.display().to_string()));
            return 1;
        }
        files_under(path, &mut files);
    }
    let mut failed = false;
    let mut changed = false;
    // A name against the naming rule fails `--check` (2471); `sg fmt` alone tells of it.
    let mut misnamed_found = false;
    // The `use` lines that bring nothing, found once for each program.
    let mut programs: std::collections::HashMap<PathBuf, Vec<(PathBuf, Span)>> = Default::default();
    for file in &files {
        // A file of the disk only: a pipe named `x.sg` does not hold `sg fmt` (choice 2606).
        let text = match crate::reading::read(file, crate::reading::SOURCE_LIMIT, None).map(String::from_utf8) {
            Ok(Ok(text)) => text,
            Ok(Err(_)) => {
                eprintln!("error: {} is not UTF-8", plain::line(&file.display().to_string()));
                failed = true;
                continue;
            }
            Err(unread) => {
                let error = unread.why();
                eprintln!("error: cannot read {}: {error}", plain::line(&file.display().to_string()));
                failed = true;
                continue;
            }
        };
        let settings = cache.of(file);
        let unused: Vec<Span> = match (settings.remove_unused_uses, std::fs::canonicalize(file)) {
            (true, Ok(canonical)) => {
                let root = crate::lsp::program_of(&canonical);
                if programs.is_empty() {
                    tell_once_of_checks();
                }
                let found = programs.entry(root.clone()).or_insert_with(|| unused_of(&root, &Default::default()));
                found.iter().filter(|(of, _)| *of == canonical).map(|(_, span)| *span).collect()
            }
            _ => Vec::new(),
        };
        // `sg fmt` alone names `main.sg`, not `./main.sg`; what of the name is not seen or drives
        // the terminal is written by its code, as a mistake's place writes it (2649).
        let shown = plain::line(&file.strip_prefix(".").unwrap_or(file).display().to_string()).into_owned();
        let new = match format(&text, &settings, &unused) {
            Ok(new) => new,
            Err(diag) => {
                eprint!("{}", diag.render(&text, &shown));
                failed = true;
                continue;
            }
        };
        // The names as the file holds them after: the text written, or the text as it is.
        let held = if check { &text } else { &new };
        if let Ok(names) = misnamed(held) {
            for name in &names {
                let (line, column) = line_column(held, name.span.start);
                eprintln!("{shown}:{line}:{column}: {}", name.message());
            }
            misnamed_found |= !names.is_empty();
        }
        if new == text {
            continue;
        }
        changed = true;
        println!("{shown}");
        if !check {
            if let Err(error) = write_over(file, &new) {
                eprintln!("error: cannot write {shown}: {}", plain::message(&error.to_string()));
                failed = true;
            }
        }
    }
    u8::from(failed || (check && (changed || misnamed_found)))
}

/// `sg fmt -`: the text of the input written to the output, laid out for the file it would be
/// at (`--stdin-path`), as an editor asks.
fn format_stdin(path: Option<&Path>, cache: &mut SettingsCache) -> u8 {
    use std::io::{Read, Write};
    let mut bytes = Vec::new();
    if let Err(error) = std::io::stdin().lock().take(MAX_INPUT + 1).read_to_end(&mut bytes) {
        eprintln!("error: cannot read the input: {error}");
        return 1;
    }
    if bytes.len() as u64 > MAX_INPUT {
        eprintln!("error: the input has more than the {} MB sg fmt reads", MAX_INPUT >> 20);
        return 1;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        eprintln!("error: the input is not UTF-8");
        return 1;
    };
    let at = path.map_or_else(|| PathBuf::from(".").join("input.sg"), Path::to_path_buf);
    let settings = cache.of(&at);
    let unused = match (settings.remove_unused_uses, path) {
        (true, Some(path)) => {
            tell_once_of_checks();
            unused_in(path, &text)
        }
        _ => Vec::new(),
    };
    let shown = path.map_or_else(|| "<input>".to_string(), |path| path.display().to_string());
    match format(&text, &settings, &unused) {
        Ok(new) => {
            let mut out = std::io::stdout().lock();
            match out.write_all(new.as_bytes()).and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        Err(diag) => {
            eprint!("{}", diag.render(&text, &shown));
            1
        }
    }
}

/// `sg fmt --settings-used file.sg`: each setting the file is laid out with, and where it comes
/// from.
fn settings_used(file: &Path, given: Option<&Path>) -> u8 {
    let folder = std::fs::canonicalize(file).ok().and_then(|file| file.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    let found = given.map(Path::to_path_buf).or_else(|| find_settings(&folder));
    // The text is read once, as `sg fmt` reads it: a file it does not take gives the defaults
    // here too, not the values written in it.
    let (text, (settings, warnings)) = match found.as_deref().map(settings_text) {
        None => (String::new(), (Settings::default(), Vec::new())),
        Some(Ok(text)) => {
            let parsed = parse_settings(&text);
            (text, parsed)
        }
        Some(Err(warning)) => (String::new(), (Settings::default(), vec![warning])),
    };
    if let Some(path) = &found {
        tell_warnings(path, &warnings);
    }
    let width = SETTINGS.iter().map(|(name, _, _)| name.len()).max().unwrap_or(0);
    for (name, _, _) in SETTINGS {
        // The line that set it, when it was taken.
        let line = text.lines().position(|line| line.split("//").next().unwrap_or("").split_whitespace().next() == Some(name)).map(|at| at + 1);
        let taken = line.filter(|line| !warnings.iter().any(|warning| warning.line == *line));
        let from = match (&found, taken) {
            (Some(path), Some(line)) => format!("{}:{line}", shown(path)),
            _ => "default".to_string(),
        };
        println!("{name:<width$}  {:<5}  {from}", value_of(&settings, name));
    }
    0
}

/// A setting's value as an `sg.format` writes it.
fn value_of(settings: &Settings, name: &str) -> String {
    let yes = |on: bool| if on { "yes" } else { "no" }.to_string();
    match name {
        "indent" => match settings.indent {
            Indent::Spaces(n) => n.to_string(),
            Indent::Tabs => "tabs".to_string(),
        },
        "continuationIndent" => settings.continuation_indent.to_string(),
        "blankLines" => settings.blank_lines.to_string(),
        "blankAfterOpen" => yes(settings.blank_after_open),
        "lineEnd" => if settings.crlf { "crlf" } else { "lf" }.to_string(),
        "spaceAroundOperators" => yes(settings.space_around_operators),
        "spaceInParens" => yes(settings.space_in_parens),
        "spaceInBrackets" => yes(settings.space_in_brackets),
        "spaceInBraces" => yes(settings.space_in_braces),
        "commentGap" => settings.comment_gap.to_string(),
        "alignComments" => yes(settings.align_comments),
        "sortUses" => yes(settings.sort_uses),
        "removeUnusedUses" => yes(settings.remove_unused_uses),
        _ => String::new(),
    }
}
