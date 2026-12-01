//! The types the editor shows in the text where none is written (`textDocument/inlayHint`,
//! choice 2547): of a variable declared with `var`, right after the word, in the order SG writes
//! a type before its name (`var ‹int› count = 3`); and of the variable of a `for` loop
//! (`for ‹string› word in words`). Nothing is shown after a name, where `:` tells what a type
//! is, and nothing at a call: SG has no named arguments (choice 2548).
//!
//! Only what the check found is shown, and only a type a program may write as it is shown: the
//! text a value of `$"..."` is, an entry of a map, what goes over a text (`text.split(',')`), a
//! reader of a connection it borrows and what has no value are not; nor is a type of the language
//! whose name a type of the program has taken (`struct Duration`). A variable that borrows is
//! shown with the word of its borrow, as the line that tells of it is (`var ‹read string› first`):
//! it is what the variable is, though `var` is what declares one.

use std::collections::HashSet;

use crate::diag::Span;
use crate::index::{Index, Origin, SymbolKind, Target};
use crate::text::Shift;
use crate::types::{Net, Ty};

/// A type shown in the text: before the name written at `name` (in its file, as it was checked).
#[derive(Clone, Debug, PartialEq)]
pub struct TypeHint {
    pub name: Span,
    pub label: String,
}

/// The name a type of the language is written by, when it is one a program may also give a type
/// of its own: `List`, `Duration`.
fn language_name(ty: &Ty) -> Option<&str> {
    Some(match ty {
        Ty::Struct(full) | Ty::Enum(full) => full.strip_prefix("std.")?,
        Ty::List(_) => "List",
        Ty::Map(..) => "HashMap",
        Ty::Set(_) => "HashSet",
        Ty::Result(..) => "Result",
        Ty::Func(..) => "Func",
        Ty::CFunc(..) => "CFunc",
        Ty::Task(_) => "Task",
        Ty::Group => "TaskGroup",
        Ty::Channel(_) => "Channel",
        Ty::Sender(_) => "Sender",
        Ty::Source => "CancellationSource",
        Ty::Token => "CancellationToken",
        Ty::Formatter => "Formatter",
        Ty::Reader(_) => "StreamReader",
        Ty::Writer => "StreamWriter",
        Ty::CString => "CString",
        Ty::Listener(Net::Tcp) => "TcpListener",
        Ty::Socket(Net::Tcp) => "TcpStream",
        Ty::Listener(Net::Unix) => "UnixListener",
        Ty::Socket(Net::Unix) => "UnixStream",
        _ => return None,
    })
}

/// Whether a type is one a program may write as it is shown, where `own` are the names of the
/// types the program and its packages declare.
fn writable(ty: &Ty, own: &HashSet<&str>) -> bool {
    if language_name(ty).is_some_and(|name| own.contains(name)) {
        return false;
    }
    let all = |inner: &Ty| writable(inner, own);
    match ty {
        Ty::Fmt | Ty::Void | Ty::Never | Ty::Null | Ty::Entry(..) | Ty::TextIter(_) | Ty::Reader(true) => false,
        Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Weak(inner, _) | Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) | Ty::Array(inner, _) | Ty::Vector(inner, _) | Ty::Slice(inner) | Ty::Locked(inner) | Ty::Atomic(inner) | Ty::Task(inner) | Ty::Channel(inner) | Ty::Sender(inner) | Ty::Raw(inner) | Ty::Read(inner) | Ty::Ref(inner) => all(inner),
        Ty::Result(ok, error) | Ty::Map(ok, error) => all(ok) && all(error),
        Ty::Func(params, ret) | Ty::CFunc(params, ret) => params.iter().all(all) && (**ret == Ty::Void || all(ret)),
        _ => true,
    }
}

/// The word right before a name, with only spaces between: `var` or `for`.
fn word_before(text: &str, at: usize) -> Option<&str> {
    let before = text.get(..at)?;
    let trimmed = before.trim_end_matches([' ', '\t']);
    if trimmed.len() == before.len() {
        return None;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = trimmed.rfind(|c: char| !word(c)).map_or(0, |end| end + 1);
    Some(&trimmed[start..])
}

/// The types to show in a file, in the order they are written: one before the name of each
/// variable that `var` or `for` declares, whose type the check found and may be written. `text`
/// is the file as it was checked.
pub fn types(index: &Index, file: usize, text: &str) -> Vec<TypeHint> {
    let Some(known) = index.files.get(file) else { return Vec::new() };
    let own: HashSet<&str> = index.symbols.iter().filter(|symbol| symbol.origin != Origin::Std && symbol.container.is_none() && matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Alias)).map(|symbol| symbol.name.as_str()).collect();
    let mut found = Vec::new();
    for named in &known.refs {
        let Target::Symbol(id) = named.target else { continue };
        let symbol = &index.symbols[id];
        if symbol.kind != SymbolKind::Local || symbol.file != file || symbol.name_span != named.span || symbol.name == "_" {
            continue;
        }
        let Some(ty) = symbol.ty.as_ref().filter(|ty| writable(ty, &own)) else { continue };
        if matches!(word_before(text, named.span.start), Some("var" | "for")) {
            found.push(TypeHint { name: named.span, label: ty.to_string() });
        }
    }
    found
}

/// The types placed in the text the editor has now (choice 2484), each at the byte its name
/// starts at there: a name that has changed since the check, or that no longer has `var` or
/// `for` right before it, has none.
pub fn placed(hints: &[TypeHint], shift: &Shift, now: &str) -> Vec<(usize, String)> {
    let mut found = Vec::with_capacity(hints.len());
    for hint in hints {
        let Some(span) = shift.span_to_new(hint.name) else { continue };
        if matches!(word_before(now, span.start), Some("var" | "for")) {
            found.push((span.start, hint.label.clone()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_before_a_name() {
        let text = "var count = 1\nfor  word in words\nint size = 2\nSome(var rest)";
        assert_eq!(word_before(text, 4), Some("var"));
        assert_eq!(word_before(text, text.find("word ").unwrap()), Some("for"));
        assert_eq!(word_before(text, text.find("size").unwrap()), Some("int"));
        assert_eq!(word_before(text, text.find("rest").unwrap()), Some("var"));
        assert_eq!(word_before(text, 0), None);
        assert_eq!(word_before("x.count", 2), None);
    }

    #[test]
    fn what_may_be_written() {
        let none = HashSet::new();
        assert!(writable(&Ty::List(Box::new(Ty::Str)), &none));
        assert!(!writable(&Ty::Fmt, &none));
        assert!(!writable(&Ty::Nullable(Box::new(Ty::Null)), &none));
        assert!(writable(&Ty::Func(vec![Ty::Bool], Box::new(Ty::Void)), &none));
        assert!(!writable(&Ty::Reader(true), &none) && writable(&Ty::Reader(false), &none));
        // A type of the language whose name the program has given a type of its own.
        let own = HashSet::from(["Duration", "List"]);
        assert!(!writable(&Ty::Struct("std.Duration".to_string()), &own) && writable(&Ty::Struct("Duration".to_string()), &own));
        assert!(!writable(&Ty::Nullable(Box::new(Ty::List(Box::new(Ty::Bool)))), &own));
    }
}
