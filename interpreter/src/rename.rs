//! Renaming what a program declares, everywhere the program writes its name (choice 2482): the
//! edits, the names that are not renamed, and the test that a rename left every name meaning
//! what it meant. The language server asks for it when a name is renamed in the editor, and when
//! a name against the naming rule is named as the rule writes it (choice 2485).
//!
//! What is renamed is found in the index of a check: each place the name was found to mean the
//! symbol. What the index does not know of is not renamed, so the program is checked again
//! with the edits made, and the rename is taken only when that check finds nothing wrong and
//! every name it knows of means what it meant before, in the same place of the edited texts.

use std::collections::HashMap;

use crate::diag::Span;
use crate::index::{Index, Origin, SymbolKind, Target};
use crate::lexer::Tok;
use crate::source::Sources;

/// The methods the language calls by their names: `print` a value's `format`, `==` its
/// `equals`, `sort` its `compare`, the end of a value its `dispose`, `Counter(3)` the type's
/// `create`, a `for` over a value its `readItems`, `refItems` or `takeItems` (choice 2882). A
/// type without its own
/// `equals` or `clone` has one made from its fields, so a rename would change what the program
/// does and still check; a `for` over the value holds no text of the name to rename with it.
const CALLED_BY_THE_LANGUAGE: &[&str] = &["format", "equals", "hash", "compare", "clone", "dispose", "close", "create", "readItems", "refItems", "takeItems"];

/// The edits of a rename, by file (as `Sources::files` counts them): each place and the text
/// written there, in the order of the file, no two sharing a byte.
pub type Edits = HashMap<usize, Vec<(Span, String)>>;

/// Whether `name` is a name a program may declare: one word that is not a word of the language.
pub fn is_name(name: &str) -> bool {
    let Ok(tokens) = crate::lexer::lex(name, Span::new(0, name.len()), false) else { return false };
    let mut words = tokens.iter().filter(|token| !matches!(token.tok, Tok::Newline | Tok::Eof));
    matches!((words.next(), words.next()), (Some(token), None) if matches!(&token.tok, Tok::Ident(word) if word == name) && token.span == Span::new(0, name.len()))
}

/// Why the symbol `id` is not renamed, if it is not.
pub fn refused(index: &Index, id: usize) -> Option<String> {
    let symbol = index.symbols.get(id)?;
    let name = &symbol.name;
    match () {
        _ if symbol.origin == Origin::Std => Some(format!("`{name}` is of the language's own module, which is not renamed")),
        _ if symbol.origin == Origin::CachedPackage => Some(format!("`{name}` is of a package of the cache, which no one edits")),
        _ if symbol.c_name => Some(format!("`{name}` is a name of C: C knows it by this name")),
        _ if symbol.kind == SymbolKind::Parameter && name == "this" => Some("`this` is a word of the language".to_string()),
        _ if name == "_" => Some("`_` takes a value and names nothing".to_string()),
        _ if symbol.kind == SymbolKind::Method && CALLED_BY_THE_LANGUAGE.contains(&name.as_str()) => Some(format!("the language calls `{name}` by its name")),
        _ if symbol.kind == SymbolKind::Function && symbol.full == "main" => Some("the program starts at `main`, by its name".to_string()),
        _ => None,
    }
}

/// Why `id` is not renamed `to`, if it is not: also a name the language calls a method by, and
/// for a type a name kept for interfaces (choice 2899).
pub fn refused_as(index: &Index, id: usize, to: &str) -> Option<String> {
    let symbol = index.symbols.get(id)?;
    match () {
        _ if !is_name(to) => Some(format!("`{to}` is not a name a program can declare")),
        _ if symbol.kind == SymbolKind::Method && CALLED_BY_THE_LANGUAGE.contains(&to) => Some(format!("the language calls a method named `{to}` by its name")),
        _ if matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Alias | SymbolKind::TypeParameter) && !symbol.c_name && crate::diag::named_as_interface(to) => {
            Some(format!("`{to}` is named as an interface is: only the name of an interface starts with `I` and a capital letter"))
        }
        _ if symbol.kind == SymbolKind::Interface && !crate::diag::named_as_interface(to) => Some(format!("the name of an interface starts with `I` and a capital letter, and `{to}` does not")),
        _ => refused(index, id),
    }
}

/// The methods renamed with the method `id`, itself among them: a method an interface of the
/// program declares is one method with those the types that have the interface write for it,
/// and with the same name of an interface over or under it, so they keep one name. Any other
/// symbol is renamed alone.
pub fn together(index: &Index, id: usize) -> Vec<usize> {
    let Some(symbol) = index.symbols.get(id) else { return Vec::new() };
    let owner_of = |id: usize| index.symbols[id].container.filter(|_| index.symbols[id].kind == SymbolKind::Method);
    if owner_of(id).is_none() {
        return vec![id];
    }
    let named: Vec<usize> = index.symbols.iter().enumerate().filter(|(_, other)| other.kind == SymbolKind::Method && other.name == symbol.name && other.container.is_some()).map(|(other, _)| other).collect();
    let has = |owner: usize, interface: usize| index.own_interfaces.get(&owner).is_some_and(|all| all.contains(&interface));
    let is_interface = |owner: usize| index.symbols[owner].kind == SymbolKind::Interface;
    let mut group = vec![id];
    let mut at = 0;
    while at < group.len() {
        let owner = owner_of(group[at]).expect("a method of a type or of an interface");
        for other in &named {
            let Some(of) = owner_of(*other) else { continue };
            // One of the two is an interface, and the other has it or is over it.
            let one = (is_interface(owner) && has(of, owner)) || (is_interface(of) && has(owner, of));
            if one && !group.contains(other) {
                group.push(*other);
            }
        }
        at += 1;
    }
    group
}

/// The edits that rename each symbol of `renames` to its new name: every place the index knows
/// it is written. A place in a file no one edits refuses the whole.
pub fn edits(index: &Index, renames: &[(usize, String)]) -> Result<Edits, String> {
    let mut new_names: HashMap<usize, &str> = renames.iter().map(|(id, to)| (*id, to.as_str())).collect();
    for (id, to) in renames {
        for with in together(index, *id) {
            new_names.entry(with).or_insert(to.as_str());
        }
    }
    let mut edits = Edits::new();
    for (file, found) in index.files.iter().enumerate() {
        for each in &found.refs {
            let Target::Symbol(id) = each.target else { continue };
            let Some(to) = new_names.get(&id) else { continue };
            edits.entry(file).or_default().push((each.span, to.to_string()));
        }
    }
    for (file, list) in &mut edits {
        if matches!(index.files[*file].origin, Origin::Std | Origin::CachedPackage) {
            return Err("a name to rename is written in a file no one edits".to_string());
        }
        list.sort_by_key(|(span, _)| span.start);
        if list.windows(2).any(|pair| pair[1].0.start < pair[0].0.end) {
            return Err("two names to rename share a place".to_string());
        }
    }
    Ok(edits)
}

/// The text with the edits made.
pub fn applied(text: &str, edits: &[(Span, String)]) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut done = 0;
    for (span, to) in edits {
        out.push_str(&text[done..span.start]);
        out.push_str(to);
        done = span.end;
    }
    out.push_str(&text[done..]);
    out
}

/// Where a place of a text is once the edits are made: an edit that ends at it or before it
/// moves it by the difference of the lengths.
fn moved(edits: Option<&Vec<(Span, String)>>, at: usize) -> usize {
    let Some(edits) = edits else { return at };
    let grown: isize = edits.iter().filter(|(span, _)| span.end <= at).map(|(span, to)| to.len() as isize - (span.end - span.start) as isize).sum();
    (at as isize + grown) as usize
}

/// What a name means, told so that it can be compared between two checks: a symbol by where
/// its name is written, a module by its name, a thing of the language by its last name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Meaning {
    Symbol(String, usize, usize),
    Module(String),
    Language(String),
}

/// Every name an index knows of in the files a rename may edit: the file, where the name is,
/// and what it means, each place where it lies once `edits` (of the texts the index was made of)
/// are made. The files of the language's own module and of the cache are left out: which of
/// them a program reads may change with the names it writes, and what they write does not.
fn meanings(index: &Index, sources: &Sources, edits: &Edits) -> Vec<(String, usize, usize, Meaning)> {
    let mut all = Vec::new();
    for (file, found) in index.files.iter().enumerate().filter(|(_, found)| matches!(found.origin, Origin::Program | Origin::LocalPackage)) {
        let path = &sources.files[file].path;
        let here = edits.get(&file);
        for each in &found.refs {
            let meaning = match &each.target {
                Target::Symbol(id) => {
                    let symbol = &index.symbols[*id];
                    let there = edits.get(&symbol.file);
                    Meaning::Symbol(sources.files[symbol.file].path.clone(), moved(there, symbol.name_span.start), moved(there, symbol.name_span.end))
                }
                Target::Module(module) => Meaning::Module(module.clone()),
                Target::Language(full) => Meaning::Language(full.rsplit('.').next().unwrap_or(full).to_string()),
            };
            all.push((path.clone(), moved(here, each.span.start), moved(here, each.span.end), meaning));
        }
    }
    all.sort();
    all
}

/// Whether the program checked again with the edits made means by each name what it meant
/// before: `Err` tells of the first place where it does not.
pub fn same_meaning(old: (&Sources, &Index), edits: &Edits, new: (&Sources, &Index)) -> Result<(), String> {
    let (before, after) = (meanings(old.1, old.0, edits), meanings(new.1, new.0, &Edits::new()));
    if before == after {
        return Ok(());
    }
    // The first place where the two differ, in the edited text.
    let first = before.iter().zip(&after).find(|(a, b)| a != b).map(|(a, b)| a.min(b)).or_else(|| before.get(after.len()).or_else(|| after.get(before.len())));
    let place = first.and_then(|(path, start, _, _)| {
        let file = new.0.files.iter().find(|file| file.path == *path)?;
        let text = &new.0.text[file.start..file.end];
        let at = (*start).min(text.len());
        let line = text[..at].matches('\n').count() + 1;
        let column = text[..at].rfind('\n').map_or(at, |end| at - end - 1) + 1;
        Some(format!(" at {path}:{line}:{column}"))
    });
    Err(format!("after the rename a name would mean something else{}", place.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_name_a_program_can_declare() {
        assert!(is_name("count"));
        assert!(is_name("readLine"));
        assert!(!is_name(""));
        assert!(!is_name("two words"));
        assert!(!is_name("a.b"));
        assert!(!is_name("1st"));
        // A name of SG is in ASCII letters.
        assert!(!is_name("çay"));
        assert!(!is_name("return"));
        assert!(!is_name("x // y"));
    }

    #[test]
    fn makes_edits_and_moves_places() {
        let edits = vec![(Span::new(4, 5), "count".to_string()), (Span::new(11, 12), "count".to_string())];
        assert_eq!(applied("int x = 1; x += 2", &edits), "int count = 1; count += 2");
        assert_eq!(moved(Some(&edits), 0), 0);
        assert_eq!(moved(Some(&edits), 4), 4);
        assert_eq!(moved(Some(&edits), 5), 9);
        assert_eq!(moved(Some(&edits), 11), 15);
        assert_eq!(moved(Some(&edits), 12), 20);
    }
}
