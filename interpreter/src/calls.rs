//! Who calls a function and what a function calls (the call hierarchy of the editor, choices
//! 2558 and 2559), and the types that say an interface of the language with the methods it asks
//! for (Go to Implementation, choice 2560): plain reading of the index of a check.
//!
//! A call is a place that writes the name of a function, a method or a function of C in a body:
//! a name taken as a `Func` is called later, by whoever holds it, and counts as one. A place is
//! shown under the function, the method or the test it is in, and a place outside every body
//! (the value of a `const`) under the declaration it is in.

use crate::diag::Span;
use crate::index::{Index, Origin, SymbolKind, Target};

/// What each interface of the language asks a type that says it for: a method the language
/// calls by its name. `ICopyable` asks for none.
pub const ASKED: &[(&str, &str)] = &[("IFormattable", "format"), ("IEquatable", "equals"), ("IHashable", "hash"), ("IComparable", "compare"), ("IClonable", "clone"), ("IDisposable", "dispose"), ("IClosable", "close")];

/// The interface that asks for a method of this name, if one does.
pub fn asking(method: &str) -> Option<&'static str> {
    ASKED.iter().find(|(_, asked)| *asked == method).map(|(interface, _)| *interface)
}

/// What a call is in: a symbol (a function, a method, or for a place outside every body the
/// declaration of the top of the file it is in), or a test, by its file and its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Caller {
    Symbol(usize),
    Test(usize, usize),
}

/// The symbol a name means when it is one whose calls are shown: a function, a method or a
/// function of C.
pub fn callable(index: &Index, target: &Target) -> Option<usize> {
    let Target::Symbol(id) = target else { return None };
    matches!(index.symbols.get(*id)?.kind, SymbolKind::Function | SymbolKind::Method).then_some(*id)
}

/// The whole of what a caller is, in its file.
pub fn range_of(index: &Index, caller: Caller) -> Option<(usize, Span)> {
    match caller {
        Caller::Symbol(id) => index.symbols.get(id).map(|symbol| (symbol.file, symbol.range)),
        Caller::Test(file, number) => index.files.get(file)?.tests.get(number).map(|test| (file, test.range)),
    }
}

/// What a place of a file is in: the innermost function, method or test whose whole holds it,
/// or else the declaration of the top of the file that does.
pub fn caller_at(index: &Index, file: usize, span: Span) -> Option<Caller> {
    let holds = |range: Span| range.start <= span.start && span.end <= range.end && range != span;
    let bodies = index.symbols.iter().enumerate().filter(|(_, symbol)| symbol.file == file && matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) && holds(symbol.range)).map(|(id, symbol)| (Caller::Symbol(id), symbol.range));
    let tests = index.files.get(file)?.tests.iter().enumerate().filter(|(_, test)| holds(test.range)).map(|(number, test)| (Caller::Test(file, number), test.range));
    let innermost = bodies.chain(tests).min_by_key(|(_, range)| range.end - range.start);
    innermost.or_else(|| index.files[file].outline.iter().map(|id| (Caller::Symbol(*id), index.symbols[*id].range)).filter(|(_, range)| holds(*range)).min_by_key(|(_, range)| range.end - range.start)).map(|(caller, _)| caller)
}

/// The places that call a symbol, by what they are in: each caller once, with its file and its
/// places in the order they are written; the callers in the order of their files and of their
/// first places. The declaration is no call.
pub fn incoming(index: &Index, id: usize) -> Vec<(Caller, usize, Vec<Span>)> {
    let Some(symbol) = index.symbols.get(id) else { return Vec::new() };
    let mut calls: Vec<(Caller, usize, Vec<Span>)> = Vec::new();
    for (file, known) in index.files.iter().enumerate() {
        for each in &known.refs {
            if each.target != Target::Symbol(id) || each.declares || (symbol.file == file && symbol.name_span == each.span) {
                continue;
            }
            let Some(caller) = caller_at(index, file, each.span) else { continue };
            match calls.iter_mut().find(|(known, _, _)| *known == caller) {
                Some((_, _, places)) => places.push(each.span),
                None => calls.push((caller, file, vec![each.span])),
            }
        }
    }
    calls
}

/// The functions and methods a caller calls, each once with its places in the caller's file,
/// in the order of their first calls. What the language makes and no file declares is left
/// out.
pub fn outgoing(index: &Index, caller: Caller) -> Vec<(usize, Vec<Span>)> {
    let Some((file, range)) = range_of(index, caller) else { return Vec::new() };
    let mut calls: Vec<(usize, Vec<Span>)> = Vec::new();
    for each in &index.files[file].refs {
        if each.declares || each.span.start < range.start || each.span.end > range.end {
            continue;
        }
        let Some(id) = callable(index, &each.target) else { continue };
        let symbol = &index.symbols[id];
        if symbol.file == file && symbol.name_span == each.span {
            continue;
        }
        match calls.iter_mut().find(|(known, _)| *known == id) {
            Some((_, places)) => places.push(each.span),
            None => calls.push((id, vec![each.span])),
        }
    }
    calls
}

/// The places Go to Implementation goes to from a byte of a file, each a file and the span of a
/// name there (choice 2560). From the name of an interface after `:` in the head of a type: the
/// structs and enums of the program and its packages that say it. From a method an interface
/// asks for, of a type that says it, or one the language makes (`equals` of an `IEquatable`
/// struct): the methods of that name of those types, or the type when the language makes the
/// method. From anything else, nothing.
pub fn implementations(index: &Index, file: usize, at: usize, target: Option<&Target>) -> Vec<(usize, Span)> {
    // An interface of the program's own, or a method it declares (choice 2907): the types that
    // have it, or their methods of that name.
    if let Some(Target::Symbol(id)) = target {
        let symbol = &index.symbols[*id];
        let of = match symbol.kind {
            SymbolKind::Interface => Some((*id, None)),
            SymbolKind::Method => symbol.container.filter(|owner| index.symbols[*owner].kind == SymbolKind::Interface).map(|owner| (owner, Some(symbol.name.as_str()))),
            _ => None,
        };
        if let Some((interface, method)) = of {
            let mut places = Vec::new();
            for (owner, has) in &index.own_interfaces {
                let ty = &index.symbols[*owner];
                if !matches!(ty.kind, SymbolKind::Struct | SymbolKind::Enum) || !has.contains(&interface) {
                    continue;
                }
                let place = match method {
                    Some(method) => index.symbols.iter().find(|member| member.kind == SymbolKind::Method && member.container == Some(*owner) && member.name == method),
                    None => Some(ty),
                };
                places.extend(place.map(|place| (place.file, place.name_span)));
            }
            places.sort_by_key(|(file, span)| (*file, span.start));
            return places;
        }
    }
    let around = |span: Span| span.start <= at && at <= span.end;
    let said = index.symbols.iter().filter(|symbol| symbol.file == file).flat_map(|symbol| &symbol.interfaces).find(|(_, span)| around(*span)).map(|(name, _)| name.as_str());
    let (interface, method) = match (said, target) {
        (Some(interface), _) => (interface, None),
        (None, Some(Target::Symbol(id))) => {
            let symbol = &index.symbols[*id];
            let Some(interface) = asking(&symbol.name) else { return Vec::new() };
            let says = symbol.container.and_then(|owner| index.symbols.get(owner)).is_some_and(|owner| owner.interfaces.iter().any(|(name, _)| name == interface));
            if symbol.kind != SymbolKind::Method || !says {
                return Vec::new();
            }
            (interface, Some(symbol.name.as_str()))
        }
        // What the language makes for a struct or an enum of the program (choice 2543).
        (None, Some(Target::Language(full))) => {
            let Some(name) = full.strip_prefix("struct.").or_else(|| full.strip_prefix("enum.")) else { return Vec::new() };
            let Some(interface) = asking(name) else { return Vec::new() };
            (interface, Some(name))
        }
        _ => return Vec::new(),
    };
    let mut places = Vec::new();
    for (id, symbol) in index.symbols.iter().enumerate() {
        if !matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Enum) || symbol.origin == Origin::Std || !symbol.interfaces.iter().any(|(name, _)| name == interface) {
            continue;
        }
        let written = method.and_then(|method| index.symbols.iter().find(|member| member.kind == SymbolKind::Method && member.container == Some(id) && member.name == method));
        let place = written.unwrap_or(symbol);
        places.push((place.file, place.name_span));
    }
    // In the order of the files and of the text.
    places.sort_by_key(|(file, span)| (*file, span.start));
    places
}
