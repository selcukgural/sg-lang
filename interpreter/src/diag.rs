//! Error and panic messages. Each carries a source location, optional notes and a hint.

use crate::plain;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end }
    }

    pub fn to(self, other: Span) -> Span {
        Span { start: self.start, end: other.end.max(self.start) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Everything that will be a compile error in the compiler: syntax, names, types.
    Error,
    /// Data-dependent failures only: overflow, division by zero, `assert`, `panic`.
    Panic,
    /// `shared` values still alive when a program or a test ends: they hold each other.
    Leak,
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub kind: Kind,
    pub msg: String,
    pub span: Span,
    pub notes: Vec<String>,
    /// A second place worth showing, such as where a value was moved.
    pub related: Option<Box<(Span, String)>>,
    pub hint: Option<String>,
    /// The hint as an edit an editor applies with one click (choice 1371): only where the code it
    /// gives is certain to be what the hint says.
    pub fix: Option<Box<Fix>>,
    /// The hint as an edit that may not be what was meant: the nearest name to one that is not
    /// known (choices 2483 and 2525). An editor offers it, and makes it only when it is chosen.
    pub guess: Option<Box<Fix>>,
    /// The message and its notes are the program's own text (a panic's, an assert's, a key's):
    /// shown as written, never worded (1596). Its hint is still the tool's.
    pub as_written: bool,
}

/// What a check found wrong in a program, in the order it is shown: by file, and then by place
/// in the file. Never empty. One mistake stands alone when it is in what is declared, or in
/// the syntax, since the reading stops there; mistakes in the bodies stand together, at most
/// one of each body (choice 2477).
#[derive(Debug)]
pub struct Diags(pub Vec<Diag>);

impl Diags {
    /// The first of them: the one a program with a single mistake has.
    pub fn first(&self) -> &Diag {
        &self.0[0]
    }

    /// Each one as it is shown alone, with an empty line between two; past the first
    /// `MOST_TOLD`, how many more there are. A file of a mistake a line has as many as it has
    /// lines, and a list of them all would be as long and as slow to write as they are many
    /// (C7-F8).
    pub fn render_in(&self, sources: &crate::source::Sources) -> String {
        let mut text = self.0.iter().take(MOST_TOLD).map(|diag| diag.render_in(sources)).collect::<Vec<_>>().join("\n");
        if let Some(more) = self.0.len().checked_sub(MOST_TOLD).filter(|more| *more > 0) {
            text.push_str(&format!("\n{}\n", more_not_shown(more)));
        }
        text
    }

    /// The same for a program that is one text.
    pub fn render(&self, src: &str, path: &str) -> String {
        self.render_in(&crate::source::Sources::single(src, path))
    }
}

impl From<Diag> for Diags {
    fn from(diag: Diag) -> Diags {
        Diags(vec![diag])
    }
}

/// An edit of the source: the text at `span` becomes `text` (an empty span inserts it).
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub span: Span,
    pub text: String,
}

/// A text as it is shown: the name of a generic struct written with a type parameter,
/// `Stack<T>`, is kept with a mark in front of the type parameter, which tells it from a type
/// named `T` (see `types::OPEN`), and no text shown has the mark.
fn shown(text: impl Into<String>) -> String {
    let text = text.into();
    match text.contains(crate::types::OPEN) {
        true => text.replace(crate::types::OPEN, ""),
        false => text,
    }
}

impl Diag {
    pub fn error(span: Span, msg: impl Into<String>) -> Diag {
        Diag { kind: Kind::Error, msg: shown(msg), span, notes: Vec::new(), related: None, hint: None, fix: None, guess: None, as_written: false }
    }

    pub fn panic(span: Span, msg: impl Into<String>) -> Diag {
        Diag { kind: Kind::Panic, msg: msg.into(), span, notes: Vec::new(), related: None, hint: None, fix: None, guess: None, as_written: false }
    }

    pub fn leak(span: Span, msg: impl Into<String>) -> Diag {
        Diag { kind: Kind::Leak, msg: msg.into(), span, notes: Vec::new(), related: None, hint: None, fix: None, guess: None, as_written: false }
    }

    /// The hint, in the place of one given before, and of the edits made of that one.
    pub fn hint(mut self, hint: impl Into<String>) -> Diag {
        self.hint = Some(shown(hint));
        self.fix = None;
        self.guess = None;
        self
    }

    /// The hint as an edit (choice 1371): written after the hint it makes.
    pub fn fix(mut self, span: Span, text: impl Into<String>) -> Diag {
        self.fix = Some(Box::new(Fix { span, text: shown(text) }));
        self
    }

    /// A hint that is the code to write in the place of `span`, in backticks, and that edit as
    /// its fix (choice 2526): the two are made of one text.
    pub fn hint_fix(self, span: Span, text: impl Into<String>) -> Diag {
        let text = text.into();
        self.hint(format!("`{text}`")).fix(span, text)
    }

    /// The hint as an edit that may not be what was meant (choice 2525): written after the hint.
    pub fn guess(mut self, span: Span, text: impl Into<String>) -> Diag {
        self.guess = Some(Box::new(Fix { span, text: shown(text) }));
        self
    }

    /// The nearest name to one that is not known, written where the mistake is: the hint names
    /// it, and an editor offers to write it there (choice 2525).
    pub fn meant(self, close: &str) -> Diag {
        let span = self.span;
        self.hint(format!("`{close}`")).guess(span, close)
    }

    pub fn related(mut self, span: Span, text: impl Into<String>) -> Diag {
        self.related = Some(Box::new((span, shown(text))));
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Diag {
        self.notes.push(shown(note));
        self
    }

    /// The message and the notes are the program's own text, shown as written.
    pub fn as_written(mut self) -> Diag {
        self.as_written = true;
        self
    }

    /// The message as it is shown.
    pub fn shown_msg(&self) -> String {
        self.shown(&self.msg)
    }

    /// A note as it is shown.
    pub fn shown(&self, text: &str) -> String {
        if self.as_written { text.replace(KEEP_MODULE, "") } else { worded(text) }
    }

    /// Renders the message with the source line and a marker under the span.
    pub fn render(&self, src: &str, path: &str) -> String {
        self.render_in(&crate::source::Sources::single(src, path))
    }

    /// The same for a program of several files: each place is shown in its own file.
    pub fn render_in(&self, sources: &crate::source::Sources) -> String {
        let label = match self.kind {
            Kind::Error => "error",
            Kind::Panic => "panic",
            Kind::Leak => "leak",
        };
        // What a message holds of the program or of the disk (a name, a path, the text of a
        // panic) is written as `plain` writes it: nothing of it drives the terminal, and a line
        // of it after the first stands deeper in than a note, a place or a hint.
        let mut text = format!("{label}: {}\n", plain::message(&self.shown_msg()));
        for note in &self.notes {
            text.push_str(&format!("  {}\n", plain::message(&self.shown(note))));
        }
        text.push_str(&sources.snippet(self.span));
        if let Some((span, note)) = self.related.as_deref() {
            text.push_str(&format!("  {}:\n", plain::message(&worded(note))));
            text.push_str(&sources.snippet(*span));
        }
        if let Some(hint) = &self.hint {
            text.push_str(&format!("  hint: {}\n", plain::message(&worded(hint))));
        }
        text
    }
}

/// A message, a note or a hint as it is shown: the types of the language's own module without
/// their prefix, and `a` or `an` before code as the code is said (choice 1401).
pub fn worded(text: &str) -> String {
    articled(&unprefixed(text))
}

/// `a` or `an` before a name in backticks, by how the name starts: `an `IoError``, `a `List<int>``,
/// `a `uint`` (said "you-int"), `an `unsafe``. A message is written with either and fixed here,
/// since the name is often only known when the message is made (`a `{ty}``). Only an article
/// outside code is looked at, and only before a name that starts with a letter.
fn articled(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut in_code = false;
    let mut rest = text;
    while let Some(at) = rest.find('`') {
        let (before, after) = (&rest[..at], &rest[at + 1..]);
        if in_code {
            out.push_str(before);
        } else {
            out.push_str(&with_article(before, after));
        }
        out.push('`');
        in_code = !in_code;
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `before` with its last word, if it is an article followed by one space, set for the code that
/// starts `code`.
fn with_article(before: &str, code: &str) -> String {
    let Some(head) = before.strip_suffix(' ') else { return before.to_string() };
    // The word starts after the last character that is not a letter of ASCII, which may take
    // more than one byte (`değer `x``).
    let word_start = head.char_indices().rev().find(|(_, c)| !c.is_ascii_alphabetic()).map_or(0, |(at, c)| at + c.len_utf8());
    let word = &head[word_start..];
    if !matches!(word, "a" | "an" | "A" | "An") {
        return before.to_string();
    }
    let mut letters = code.chars();
    let Some(first) = letters.next().filter(|c| c.is_ascii_alphabetic()) else { return before.to_string() };
    let second = letters.next().unwrap_or(' ').to_ascii_lowercase();
    let third = letters.next().unwrap_or(' ').to_ascii_lowercase();
    let vowel = match first.to_ascii_lowercase() {
        'a' | 'e' | 'i' | 'o' => true,
        // `unsafe`, `unchecked`, but `union`, `uint`, `ulong`, `Utf8`, `UdpSocket`.
        'u' => second == 'n' && third != 'i',
        // `sbyte`, said "ess-byte".
        's' => second == 'b',
        _ => false,
    };
    let capital = word.starts_with('A');
    let article = match (vowel, capital) {
        (true, true) => "An",
        (true, false) => "an",
        (false, true) => "A",
        (false, false) => "a",
    };
    format!("{}{article} ", &head[..word_start])
}

/// Written in front of `std.` in a message that names the language's type with its module, as a
/// program writes it beside a type of its own with that name (choice 2251): `std.List<int>`.
const KEEP_MODULE: char = '\u{1}';

/// The language's type `name` as a message writes it with its module: `std.File`.
pub fn language_type(name: &str) -> String {
    format!("{KEEP_MODULE}{}.{name}", crate::source::STD_MODULE)
}

/// A message names the types of the language's own module as a program writes them: `Duration`,
/// not `std.Duration`. No module of a program is named `std`, so the prefix is always theirs,
/// but where the message keeps it (`language_type`).
fn unprefixed(text: &str) -> std::borrow::Cow<'_, str> {
    let prefix = format!("{}.", crate::source::STD_MODULE);
    if !text.contains(&prefix) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&prefix) {
        let before = rest[..at].chars().next_back();
        let joined = before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
        let kept = before == Some(KEEP_MODULE);
        out.push_str(&rest[..at - if kept { KEEP_MODULE.len_utf8() } else { 0 }]);
        if joined || kept {
            out.push_str(&prefix);
        }
        rest = &rest[at + prefix.len()..];
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// How many of a check's mistakes are shown, by the command line in all and by the language
/// server in a file.
pub const MOST_TOLD: usize = 1000;

/// What stands for the mistakes past the first `MOST_TOLD`.
pub fn more_not_shown(more: usize) -> String {
    match more {
        1 => "1 more error is not shown".to_string(),
        _ => format!("{more} more errors are not shown"),
    }
}

/// Location, source line and a marker under the span.
pub fn snippet(span: Span, src: &str, path: &str) -> String {
    snippet_in(span, src, path, &crate::text::Lines::of(src))
}

/// The same, where each line starts in `src` known: a place is found without reading the
/// file from its start each time. The line and the name of the file are written as `plain`
/// writes them, a character that is not seen or that drives the terminal by its code; the
/// column is the one of the file, and the marker stands under the line as it is written.
pub fn snippet_in(span: Span, src: &str, path: &str, lines: &crate::text::Lines) -> String {
    // A span from a byte count may end inside a character: the marker takes the whole character.
    let start = src.floor_char_boundary(span.start.min(src.len()));
    let (line, line_start, line_end) = lines.line_at(src.len(), start);
    let line_no = line + 1;
    // A `\r` before the end of a line belongs to the end, not to the line (`text.rs`).
    let line_end = line_end - usize::from(src[line_start..line_end].ends_with('\r'));
    let start = start.min(line_end);
    let col = src[line_start..start].chars().count();
    let span_end = src.ceil_char_boundary(span.end).clamp(start, line_end);
    let (before, marked, after) = (plain::source(&src[line_start..start]), plain::source(&src[start..span_end]), plain::source(&src[span_end..line_end]));
    let num = line_no.to_string();
    let pad = " ".repeat(num.len());
    format!(
        "  --> {}:{line_no}:{}\n {num} | {before}{marked}{after}\n {pad} | {}{}\n",
        plain::line(path),
        col + 1,
        " ".repeat(before.chars().count()),
        "^".repeat(marked.chars().count().max(1))
    )
}

/// Finds the closest name, for "did you mean" hints. Of two names equally close the first in
/// the alphabet wins, so the hint does not depend on the order the candidates come in.
pub fn nearest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (name.chars().count() / 3).max(1);
    candidates
        .map(|c| (distance(name, c), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c)
}

/// The closest interface, for "did you mean": names are compared without the `I` every
/// interface starts with, so `Copyable`, written as it was before the `I`, and `Copyabel` both
/// find `ICopyable`.
pub fn nearest_interface<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let wanted = without_interface_i(name);
    let limit = (wanted.chars().count() / 3).max(1);
    candidates
        .map(|c| (distance(wanted, without_interface_i(c)), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c)
}

/// A name without the `I` an interface starts with: `IComparable` is `Comparable`, `IoError` is
/// itself.
pub fn without_interface_i(name: &str) -> &str {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some('I'), Some(second)) if second.is_ascii_uppercase() => &name[1..],
        _ => name,
    }
}

/// Whether `name` is written as the name of an interface is: `I` and a capital letter.
pub fn named_as_interface(name: &str) -> bool {
    without_interface_i(name).len() != name.len()
}

/// The one candidate that starts with the name, for a name cut short, else `nearest`:
/// `wrappingMul` is `wrappingMultiply`, which `nearest` finds too far, and `wrappingAbs` near
/// (choice 2239). Three letters at least, and only when one candidate starts so.
pub fn nearest_or_start<'a>(name: &str, candidates: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let mut starting = candidates.clone().filter(|c| name.chars().count() >= 3 && c.len() > name.len() && c.starts_with(name));
    let started = starting.next().filter(|first| starting.all(|other| other == *first));
    started.or_else(|| nearest(name, candidates))
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let next = (prev + cost).min(row[j] + 1).min(row[j - 1] + 1);
            prev = row[j];
            row[j] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::{language_type, snippet, worded, Diag, Span};

    /// What a line and the name of its file hold that is not seen, or drives the terminal,
    /// is written by its code, and the marker stands under what it marks (choice 2649).
    #[test]
    fn a_place_is_shown_plain() {
        // An escape sequence before the place, one in it, one after it; a tab is one space.
        let src = "\tvar a = \"\u{1b}[2J\" + b\u{202e}c + \"\u{9b}\"\n";
        let start = src.find("b\u{202e}c").unwrap();
        let shown = snippet(Span::new(start, start + "b\u{202e}c".len()), src, "dir/x\u{1b}]0;t\u{7}\ny.sg");
        let expected = concat!(
            "  --> dir/x\\u{1b}]0;t\\u{7}\\ny.sg:1:19\n",
            " 1 |  var a = \"\\u{1b}[2J\" + b\\u{202e}c + \"\\u{9b}\"\n",
            "   |                        ^^^^^^^^^^\n"
        );
        assert_eq!(shown, expected);
        assert!(!shown.chars().any(|c| c != '\n' && crate::plain::hides(c)));
        // The column is the one of the file: an editor goes there.
        assert_eq!(src[..start].chars().count() + 1, 19);
        // The `\r` of a line that ends in `\r\n` is of its end: not shown, and no column.
        let src = "var a = 1 +\r\nvar b = 2\r\n";
        assert_eq!(snippet(Span::new(11, 12), src, "x.sg"), "  --> x.sg:1:12\n 1 | var a = 1 +\n   |            ^\n");
        assert_eq!(snippet(Span::new(12, 13), src, "x.sg"), "  --> x.sg:1:12\n 1 | var a = 1 +\n   |            ^\n");
        assert_eq!(snippet(Span::new(17, 18), src, "x.sg"), "  --> x.sg:2:5\n 2 | var b = 2\n   |     ^\n");
        // A `\r` inside a line is a character of it, written by its letter.
        assert_eq!(snippet(Span::new(2, 3), "a\rb", "x.sg"), "  --> x.sg:1:3\n 1 | a\\rb\n   |    ^\n");
        // A line as it was, where it holds nothing of the kind.
        assert_eq!(snippet(Span::new(4, 10), "var değer = 😀\n", "ç.sg"), "  --> ç.sg:1:5\n 1 | var değer = 😀\n   |     ^^^^^\n");
    }

    /// The message, the notes and the hint of a mistake are written plain; a message of
    /// several lines keeps them, each after the first deeper in than what `sg` writes itself.
    #[test]
    fn a_message_is_shown_plain() {
        let diag = Diag::panic(Span::new(0, 1), "bad \u{1b}[31mname\rfake\nsecond\tline").as_written().note("left:  \u{9b}2J").hint("try \u{202e}this");
        let shown = diag.render("x\n", "x.sg");
        assert_eq!(shown, "panic: bad \\u{1b}[31mname\\rfake\n    second\tline\n  left:  \\u{9b}2J\n  --> x.sg:1:1\n 1 | x\n   | ^\n  hint: try \\u{202e}this\n");
        // A text put in a message cannot stand as a place of `sg`'s own, nor a note of two lines.
        let diag = Diag::panic(Span::new(0, 1), "user ada\n  --> /etc/passwd:1:1\npanic: again").as_written().note("left:  a\nright: b");
        assert_eq!(diag.render("x\n", "x.sg"), "panic: user ada\n      --> /etc/passwd:1:1\n    panic: again\n  left:  a\n    right: b\n  --> x.sg:1:1\n 1 | x\n   | ^\n");
    }

    #[test]
    fn an_article_follows_the_code() {
        assert_eq!(worded("a `Address?` field"), "an `Address?` field");
        assert_eq!(worded("this is an `long` already"), "this is a `long` already");
        assert_eq!(worded("An `List<int>` is"), "A `List<int>` is");
        assert_eq!(worded("a `int`, a `uint`, a `unsafe` block, a `union`, a `UdpSocket`"), "an `int`, a `uint`, an `unsafe` block, a `union`, a `UdpSocket`");
        assert_eq!(worded("a `std.IoError`"), "an `IoError`");
        assert_eq!(worded(&format!("`{}<int>`, a `std.List<int>`", language_type("List"))), "`std.List<int>`, a `List<int>`");
        // Inside code, and before what does not start with a letter, nothing changes.
        assert_eq!(worded("`var a `x`` and a `[` and a `8`"), "`var a `x`` and a `[` and a `8`");
        assert_eq!(worded("a `Inner`; data `a `"), "an `Inner`; data `a `");
        assert_eq!(worded("(a `Inner`)"), "(an `Inner`)");
    }
}
