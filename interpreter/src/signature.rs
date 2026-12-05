//! The parameters of the call the cursor is in (`textDocument/signatureHelp`, choice 2532).
//!
//! The `(` the cursor is in is found by the tokens before it, and the commas of the call itself
//! are counted: the one after the last of them is the parameter being written. What is called is
//! found the way completion finds what is seen (choice 2527): the text is checked with
//! `check::HOLE` in place of the word at the cursor, and the name in front of the `(` is looked up
//! in the index of that check. A function, a method or a variant of the program shows the line
//! that declares it; a member of the language's own, every row its page has for it (2480).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::check::HOLE;
use crate::complete::{holed, word_around, Holed};
use crate::diag::Span;
use crate::help;
use crate::index::{SymbolKind, Target};
use crate::lexer::{self, Tok};

/// One way the call may be written.
#[derive(Debug, PartialEq)]
pub struct Signature {
    /// As SG writes it: `int add(int a, int b)`.
    pub label: String,
    /// Where each parameter is written in the label, from its first byte to past its last; a
    /// `this` is not one, the call does not write it in the parentheses.
    pub parameters: Vec<(usize, usize)>,
    /// What its comment, or its row of the library, tells of it, as markdown.
    pub doc: String,
}

/// What is shown at the cursor.
#[derive(Debug, PartialEq)]
pub struct Help {
    pub signatures: Vec<Signature>,
    /// The signature shown first: the first with a parameter at the cursor.
    pub active_signature: usize,
    /// The number of the parameter being written: the commas of the call before the cursor.
    pub active_parameter: usize,
}

/// The `(` of a call the cursor at `at` is in, and before it: where the name called is written,
/// and how many commas of the call itself stand between the `(` and the cursor. `None` when the
/// innermost of what is open there is not the `(` of a call: a `[`, a `{`, or a `(` with no name in
/// front of it.
pub fn open_call(text: &str, at: usize) -> Option<(Span, usize)> {
    let at = at.min(text.len());
    let (tokens, _) = lexer::lex_all(&text[..at], Span::new(0, at), None);
    // What is open, the innermost last: the number of its token, and the commas in it.
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (number, token) in tokens.iter().enumerate() {
        match token.tok {
            Tok::LParen | Tok::LBracket | Tok::LBrace => open.push((number, 0)),
            Tok::RParen | Tok::RBracket | Tok::RBrace => {
                open.pop();
            }
            Tok::Comma => {
                if let Some((_, commas)) = open.last_mut() {
                    *commas += 1;
                }
            }
            _ => {}
        }
    }
    // A text not closed before the cursor is one being written as an argument: the lexer passes
    // over the rest of its line, and what is open is what is open before it.
    let (paren, commas) = *open.last()?;
    let before = paren.checked_sub(1)?;
    // `larger<int>(`: the types of a call of a generic function stand between its name and
    // the `(`, which touch them (choice 2823).
    if tokens[before].tok == Tok::Gt && tokens[before].span.end == tokens[paren].span.start {
        let mut depth = 0usize;
        let opened = (0..=before).rev().find(|at| {
            match tokens[*at].tok {
                Tok::Gt => depth += 1,
                Tok::Lt => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        let name = tokens.get(opened.checked_sub(1)?)?;
        return match &name.tok {
            Tok::Ident(_) if tokens[paren].tok == Tok::LParen && name.span.end == tokens[opened].span.start => Some((name.span, commas)),
            _ => None,
        };
    }
    let name = tokens.get(before)?;
    match &name.tok {
        Tok::Ident(_) if tokens[paren].tok == Tok::LParen && name.span.end == tokens[paren].span.start => Some((name.span, commas)),
        _ => None,
    }
}

/// Where each parameter is written in `label`, the declaration of `name` in it: what stands
/// between the `(` after the name and its `)`, apart at the commas of the parentheses themselves,
/// with a `this` left out. `None` when the label has no `(` after the name.
fn parameters(label: &str, name: &str) -> Option<Vec<(usize, usize)>> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    // The name, then the type parameters of a generic function (`larger<T>(`), then the `(`.
    let after_types = |at: usize| match label[at..].strip_prefix('<') {
        Some(rest) => rest.find('>').filter(|end| rest[..*end].chars().all(|c| is_word(c) || c == ',' || c == ' ')).map(|end| at + end + 2),
        None => Some(at),
    };
    let open = label.match_indices(name).map(|(at, _)| at).filter(|at| !label[..*at].ends_with(is_word)).filter_map(|at| after_types(at + name.len())).find(|at| label[*at..].starts_with('('))?;
    let mut found = Vec::new();
    let mut depth = 0;
    let mut from = open + 1;
    for (at, c) in label[open..].char_indices().map(|(at, c)| (open + at, c)) {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' if depth > 1 => depth -= 1,
            ')' | ',' if depth == 1 => {
                let part = &label[from..at];
                let first = from + (part.len() - part.trim_start().len());
                let last = from + part.trim_end().len();
                let written = &label[first..last];
                if first < last && written != "this" && !written.ends_with(" this") && written != "..." {
                    found.push((first, last));
                }
                from = at + 1;
                if c == ')' {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    Some(found)
}

/// The ways a row of a page writes the member `name`: a row that lists several names, `nint?
/// indexOf(read this, read T item), bool contains(read this, read T item)`, gives the one of the
/// name, or all of them when none is written by it (`U? tryToU()` of `tryToInt`).
fn ways_of_row<'a>(signature: &'a str, name: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut from = 0;
    for (at, c) in signature.char_indices() {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(signature[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(signature[from..].trim());
    let named: Vec<&str> = parts.iter().copied().filter(|part| parameters(part, name).is_some()).collect();
    if named.is_empty() {
        parts
    } else {
        named
    }
}

/// The signatures of the member `full` of a type of the language's own, `List.add`, from the rows
/// of its page (choice 2480), each way once.
fn of_language(full: &str) -> Vec<Signature> {
    // A function of the language's own is a row of no type (choice 2544).
    let (owner, name) = full.rsplit_once('.').unwrap_or(("", full));
    let mut found: Vec<Signature> = Vec::new();
    for row in help::member(owner, name) {
        let told = crate::lsp::markdown_text(row.summary);
        let link = crate::lsp::library_link(owner, row.address);
        for way in ways_of_row(row.signature, name) {
            if found.iter().any(|each| each.label == way) {
                continue;
            }
            // A way that does not write the name (`U? tryToU()`) is read by the name it writes.
            let parameters = parameters(way, name).or_else(|| parameters(way, way.split('(').next().unwrap_or("").rsplit(' ').next().unwrap_or(""))).unwrap_or_default();
            found.push(Signature { label: way.to_string(), parameters, doc: format!("{told}\n\n{link}") });
        }
    }
    found
}

/// The first sign of code after the cursor at `at`: on its line, or, when the line ends there,
/// on the next line when it is written further in than the line of the call's name at `name`,
/// as the call goes on there, or is its `)`. `None` when nothing of the call follows.
fn after_cursor(text: &str, at: usize, name: usize) -> Option<char> {
    let line_end = text[at..].find('\n').map_or(text.len(), |found| at + found);
    if let Some(next) = text[at..line_end].trim().chars().next() {
        return Some(next);
    }
    let line_start = text[..name].rfind('\n').map_or(0, |found| found + 1);
    let line = text[line_start..].lines().next().unwrap_or("");
    let indent = |line: &str| line.len() - line.trim_start().len();
    let below = text[line_end..].lines().find(|line| !line.trim().is_empty())?;
    let first = below.trim_start().chars().next();
    (indent(below) > indent(line) || first == Some(')')).then_some(first).flatten()
}

/// What is shown for the call the cursor at `at` is in, in the file `path` of the program at
/// `root`; the arguments are those of `complete::offered`. `None` where the cursor is in no call,
/// or in one of something with no parameters to show.
pub fn at_cursor(root: &Path, every: bool, texts: HashMap<PathBuf, String>, path: &Path, read: &Path, at: usize, cache: &[PathBuf]) -> Option<Help> {
    let text = texts.get(path)?;
    let at = at.min(text.len());
    let (name, commas) = open_call(text, at)?;
    // The word the cursor is in is put away for `HOLE`, as for completion; one that starts at the
    // cursor is an argument written, and stays. Where there is no word, `HOLE` fills the empty
    // place of an argument, or is put as an argument of its own in front of the one written
    // there. The checker reads first the argument it is in (choice 2527), also of a call around
    // it that is refused, and notes what it calls.
    let (start, end) = word_around(text, at);
    let (start, end) = if start == at { (at, at) } else { (start, end) };
    let before_argument = format!("{HOLE}, ");
    let put = match (start == end, after_cursor(text, at, name.start)) {
        (false, _) | (true, None | Some(',' | ')' | '/')) => HOLE,
        (true, _) => before_argument.as_str(),
    };
    let Holed { index, file, .. } = holed(root, every, texts, path, read, (start, end, put), cache)?;
    let known = index.files.get(file)?;
    let called = known.refs.iter().find(|each| each.span == name)?;
    let signatures = match &called.target {
        Target::Symbol(id) => {
            let symbol = &index.symbols[*id];
            // The name of a function being declared is not a call.
            if symbol.file == file && symbol.name_span == name {
                return None;
            }
            if !matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method | SymbolKind::Variant) {
                return None;
            }
            let label = symbol.shown.replace("std.", "");
            let parameters = parameters(&label, &symbol.name)?;
            vec![Signature { label, parameters, doc: crate::lsp::markdown_text(&symbol.doc) }]
        }
        Target::Language(full) => of_language(full),
        Target::Module(_) => Vec::new(),
    };
    if signatures.is_empty() {
        return None;
    }
    let active_signature = signatures.iter().position(|each| each.parameters.len() > commas).unwrap_or(0);
    Some(Help { signatures, active_signature, active_parameter: commas })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call_at(text: &str) -> Option<(String, usize)> {
        let at = text.find('|').expect("a cursor");
        let text = text.replace('|', "");
        open_call(&text, at).map(|(span, commas)| (text[span.start..span.end].to_string(), commas))
    }

    #[test]
    fn finds_the_call_the_cursor_is_in() {
        assert_eq!(call_at("var a = add(|"), Some(("add".to_string(), 0)));
        assert_eq!(call_at("var a = add(1, |"), Some(("add".to_string(), 1)));
        assert_eq!(call_at("var a = add(1, |)"), Some(("add".to_string(), 1)));
        assert_eq!(call_at("var a = add(f(1, 2), |"), Some(("add".to_string(), 1)));
        assert_eq!(call_at("var a = add(f(1, |"), Some(("f".to_string(), 1)));
        assert_eq!(call_at("var a = add(\"a, b\", [1, 2], x|"), Some(("add".to_string(), 2)));
        assert_eq!(call_at("p.move(1,\n    2, |"), Some(("move".to_string(), 2)));
        assert_eq!(call_at("var a = add(1, 2)|"), None);
        assert_eq!(call_at("var a = xs[f(1)|"), None);
        assert_eq!(call_at("var a = (1 + |"), None);
        assert_eq!(call_at("if (a|"), None);
        assert_eq!(call_at("var p = make(Point { x = 1, |"), None);
        assert_eq!(call_at("print(\"a, (|"), Some(("print".to_string(), 0)));
        assert_eq!(call_at("print(\"a, (\", |"), Some(("print".to_string(), 1)));
        assert_eq!(call_at("add (1, |"), None);
        assert_eq!(call_at("add(1) // f(|"), None);
    }

    #[test]
    fn finds_the_parameters_in_a_line() {
        let shown = |label: &str, name: &str| parameters(label, name).map(|found| found.iter().map(|(start, end)| label[*start..*end].to_string()).collect::<Vec<_>>());
        assert_eq!(shown("int add(int a, int b)", "add"), Some(vec!["int a".to_string(), "int b".to_string()]));
        assert_eq!(shown("int sum(read this)", "sum"), Some(vec![]));
        assert_eq!(shown("void sortBy(ref this, Func<read T, read T, int> f)", "sortBy"), Some(vec!["Func<read T, read T, int> f".to_string()]));
        assert_eq!(shown("Shape.Circle(int radius)", "Circle"), Some(vec!["int radius".to_string()]));
        assert_eq!(shown("List<T> List<T>.repeat(T item, nint count)", "repeat"), Some(vec!["T item".to_string(), "nint count".to_string()]));
        assert_eq!(shown("void main()", "main"), Some(vec![]));
        assert_eq!(shown("int x", "x"), None);
        assert_eq!(ways_of_row("nint? indexOf(read this, read T item), bool contains(read this, read T item)", "contains"), ["bool contains(read this, read T item)"]);
        assert_eq!(ways_of_row("U? tryToU()", "tryToInt"), ["U? tryToU()"]);
    }
}
