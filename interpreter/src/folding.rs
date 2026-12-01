//! The parts of a file the editor can fold (`textDocument/foldingRange`, choice 2549). They are
//! found by the tokens of the text the editor has now, with no check, so that a file with a
//! mistake folds too: what is between `{ }`, `( )` or `[ ]` that open and close on different
//! lines, a raw text over lines, lines of `//` one after the other, and `use` lines one after the
//! other.
//!
//! A part ends on the line before the one its closing bracket or quotes start, when nothing comes
//! before them on that line: the `}` stays in sight under a folded body, as when the editor folds
//! by indentation. A bracket that is not closed folds nothing; one that closes another kind is
//! passed over, and what it would have closed stays open.

use std::collections::BTreeSet;

use crate::diag::Span;
use crate::lexer::{self, Tok};
use crate::text::Lines;

/// What a part is, as the protocol tells the editor: an editor may fold comments and the lines
/// of `use` of a file it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Region,
    Comment,
    Imports,
}

/// A part that can be folded: its first and last lines, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folded {
    pub first: u64,
    pub last: u64,
    pub kind: Fold,
}

/// The parts of a text that can be folded, by their first line, the larger first.
pub fn ranges(text: &str) -> Vec<Folded> {
    let (tokens, _) = lexer::lex_all(text, Span::new(0, text.len()), None);
    let lines = Lines::of(text);
    let line_of = |at: usize| lines.position(text, at).0;
    let mut found = Vec::new();
    let mut push = |first: u64, last: u64, kind: Fold| {
        if last > first {
            found.push(Folded { first, last, kind });
        }
    };
    // The brackets open, innermost last: the one that closes each, and the line it opens on.
    let mut open: Vec<(Tok, u64)> = Vec::new();
    // The lines a token starts on, and those that start with `use`.
    let mut token_lines = BTreeSet::new();
    let mut use_lines = Vec::new();
    // Where the last token ended, for the comments between tokens and for what starts a line.
    let mut after = 0;
    let mut last_line = None;
    let mut comment_lines = Vec::new();
    for token in &tokens {
        comments(text, after, token.span.start, &line_of, &mut comment_lines);
        after = after.max(token.span.end);
        if matches!(token.tok, Tok::Newline | Tok::Eof | Tok::Broken(_)) {
            continue;
        }
        let line = line_of(token.span.start);
        let starts_line = last_line != Some(line);
        last_line = Some(line_of(token.span.end.saturating_sub(1).max(token.span.start)));
        token_lines.insert(line);
        let ends_before = |closing: u64| if starts_line { closing.saturating_sub(1) } else { closing };
        match token.tok {
            Tok::LParen => open.push((Tok::RParen, line)),
            Tok::LBrace => open.push((Tok::RBrace, line)),
            Tok::LBracket => open.push((Tok::RBracket, line)),
            Tok::RParen | Tok::RBrace | Tok::RBracket => {
                if let Some(at) = open.iter().rposition(|(closer, _)| *closer == token.tok) {
                    let from = open[at].1;
                    open.truncate(at);
                    push(from, ends_before(line), Fold::Region);
                }
            }
            // A text over lines ends with its closing quotes, which stand on a line of their own.
            Tok::Str(_) | Tok::Interp(_) => {
                let end = line_of(token.span.end);
                if end > line {
                    push(line, end - 1, Fold::Region);
                }
            }
            Tok::Use if starts_line => use_lines.push(line),
            _ => {}
        }
    }
    comments(text, after, text.len(), &line_of, &mut comment_lines);
    // Lines one after the other; `use` lines may have empty lines or comments between them.
    let runs = |lines: &[u64], together: &dyn Fn(u64, u64) -> bool| {
        let mut runs: Vec<(u64, u64)> = Vec::new();
        for &line in lines {
            match runs.last_mut() {
                Some((_, last)) if together(*last, line) => *last = line,
                _ => runs.push((line, line)),
            }
        }
        runs
    };
    for (first, last) in runs(&comment_lines, &|last, line| line == last + 1) {
        push(first, last, Fold::Comment);
    }
    for (first, last) in runs(&use_lines, &|last, line| token_lines.range(last + 1..line).next().is_none()) {
        push(first, last, Fold::Imports);
    }
    found.sort_by_key(|folded| (folded.first, std::cmp::Reverse(folded.last)));
    found
}

/// The lines between two tokens that are a comment from their first character: between tokens
/// there is only room, and comments to the end of their lines.
fn comments(text: &str, from: usize, to: usize, line_of: &dyn Fn(usize) -> u64, lines: &mut Vec<u64>) {
    let Some(between) = text.get(from..to) else { return };
    let mut at = 0;
    while let Some(found) = between[at..].find("//") {
        let start = from + at + found;
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        if text[line_start..start].trim().is_empty() {
            lines.push(line_of(start));
        }
        match between[at + found..].find('\n') {
            Some(end) => at += found + end + 1,
            None => break,
        }
    }
}
