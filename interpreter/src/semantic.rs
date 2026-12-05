//! The colours of the names of a file by what they mean (`textDocument/semanticTokens/full`,
//! choice 2546). Only names are coloured, and only those the index knows for certain: the words
//! of the language (`this` among them), the numbers and the texts keep the colours of the grammar
//! of the editor, and so does a name the check does not note: a type of the language (`int`,
//! `File`, `List`) and an interface a type says it is (`: IEquatable`).
//!
//! The kinds are the protocol's own, so that every theme has a colour for them: a module is a
//! `namespace`, a variant an `enumMember`, a field a `property`, a const a `variable` that is
//! `readonly`. What the language's own module declares, and what the language has with no
//! declaration (`List.add`, `print`), is `defaultLibrary`.

use std::collections::HashMap;

use crate::diag::Span;
use crate::help;
use crate::index::{Index, Origin, SymbolKind, Target};
use crate::text::{Lines, Shift};

/// The kinds of names, in the order the server tells the editor of them: a token names its kind
/// by its place here.
pub const TYPES: &[&str] = &["namespace", "type", "struct", "enum", "enumMember", "property", "function", "method", "parameter", "variable", "typeParameter", "interface"];

/// What may be said of a name besides its kind, each a bit by its place here.
pub const MODIFIERS: &[&str] = &["declaration", "readonly", "static", "defaultLibrary"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Namespace,
    Type,
    Struct,
    Enum,
    EnumMember,
    Property,
    Function,
    Method,
    Parameter,
    Variable,
    TypeParameter,
    Interface,
}

pub const DECLARATION: u32 = 1;
pub const READONLY: u32 = 2;
pub const STATIC: u32 = 4;
pub const DEFAULT_LIBRARY: u32 = 8;

/// A name coloured: where it is in the file as it was checked, its kind and what is said of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coloured {
    pub span: Span,
    pub kind: Kind,
    pub modifiers: u32,
}

/// The names of a file the index knows, coloured, in the order they are written.
pub fn names(index: &Index, file: usize) -> Vec<Coloured> {
    let Some(known) = index.files.get(file) else { return Vec::new() };
    // A member of the language is looked for in its rows once for each name it has.
    let mut of_language: HashMap<&str, Option<(Kind, u32)>> = HashMap::new();
    let mut found = Vec::with_capacity(known.refs.len());
    for named in &known.refs {
        let kind = match &named.target {
            // `this` is a word of the language, which the grammar colours.
            Target::Symbol(id) if index.symbols[*id].kind == SymbolKind::Parameter && index.symbols[*id].name == "this" => None,
            Target::Symbol(id) => {
                let symbol = &index.symbols[*id];
                let declares = named.declares || (symbol.file == file && symbol.name_span == named.span);
                let library = if symbol.origin == Origin::Std { DEFAULT_LIBRARY } else { 0 };
                let (kind, modifiers) = of_symbol(symbol.kind, symbol.is_static);
                Some((kind, modifiers | library | if declares { DECLARATION } else { 0 }))
            }
            Target::Module(module) => Some((Kind::Namespace, if module == "std" || module.starts_with("std.") { DEFAULT_LIBRARY } else { 0 })),
            Target::Language(full) => *of_language.entry(full.as_str()).or_insert_with(|| language(full)),
        };
        if let Some((kind, modifiers)) = kind {
            found.push(Coloured { span: named.span, kind, modifiers });
        }
    }
    found
}

/// The kind of what a program declares, and whether it is `readonly` or `static`.
fn of_symbol(kind: SymbolKind, is_static: bool) -> (Kind, u32) {
    match kind {
        SymbolKind::Function => (Kind::Function, 0),
        SymbolKind::Method => (Kind::Method, if is_static { STATIC } else { 0 }),
        SymbolKind::Struct => (Kind::Struct, 0),
        SymbolKind::Enum => (Kind::Enum, 0),
        SymbolKind::Variant => (Kind::EnumMember, 0),
        SymbolKind::Field => (Kind::Property, 0),
        SymbolKind::Alias => (Kind::Type, 0),
        SymbolKind::Const => (Kind::Variable, READONLY),
        SymbolKind::Static => (Kind::Variable, STATIC),
        SymbolKind::Parameter => (Kind::Parameter, 0),
        SymbolKind::Local | SymbolKind::CVariable => (Kind::Variable, 0),
        SymbolKind::TypeParameter => (Kind::TypeParameter, 0),
        SymbolKind::Interface => (Kind::Interface, 0),
    }
}

/// The kind of something of the language that no file declares, by the rows of its page of the
/// library (choice 2480): a row of no type is a function, a variant is told as one, a member
/// called on its type is `static`. Without a row: a type named in PascalCase (an `enum` when its
/// page gives it variants), or a field of a type of the language; a type written in lowercase is
/// left to the grammar.
fn language(full: &str) -> Option<(Kind, u32)> {
    let full = full.strip_prefix("std.").unwrap_or(full);
    let (owner, name) = full.rsplit_once('.').unwrap_or(("", full));
    let rows = help::member(owner, name);
    let kind = if !rows.is_empty() {
        match owner {
            "" => (Kind::Function, 0),
            _ if rows.iter().any(|row| row.is_variant) => (Kind::EnumMember, 0),
            _ if rows.iter().all(|row| row.is_static) => (Kind::Method, STATIC),
            _ => (Kind::Method, 0),
        }
    } else if owner.is_empty() {
        if name.starts_with(|c: char| c.is_ascii_uppercase()) {
            let has_variants = help::members().any(|row| row.owner == name && row.is_variant);
            (if has_variants { Kind::Enum } else { Kind::Type }, 0)
        } else {
            return None;
        }
    } else if name.starts_with(|c: char| c.is_ascii_lowercase()) {
        (Kind::Property, 0)
    } else {
        return None;
    };
    Some((kind.0, kind.1 | DEFAULT_LIBRARY))
}

/// The names as the protocol sends them: five numbers each, the line from the one before, the
/// column from the one before when on its line (in UTF-16, choice 2486), the length, the kind and
/// the bits of what is said of it. Placed in the text the editor has now (choice 2484): a name
/// that has changed since the check, or that a change touches, is left out, as is one that goes
/// over the end of a line.
pub fn encoded(names: &[Coloured], shift: &Shift, now: &str) -> Vec<u32> {
    let lines = Lines::of(now);
    let mut data = Vec::with_capacity(names.len() * 5);
    let (mut last_line, mut last_column) = (0u64, 0u64);
    for named in names {
        let Some(span) = shift.span_to_new(named.span) else { continue };
        let (line, column, end_line, end_column) = lines.range(now, span);
        if end_line != line || end_column <= column {
            continue;
        }
        let delta_column = if line == last_line { column - last_column } else { column };
        data.extend([(line - last_line) as u32, delta_column as u32, (end_column - column) as u32, named.kind as u32, named.modifiers]);
        (last_line, last_column) = (line, column);
    }
    data
}
