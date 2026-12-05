//! What may be written at the cursor (`textDocument/completion`, choices 2527-2535).
//!
//! The text is checked once more with a made-up name, `check::HOLE`, in place of the word the
//! cursor is in: the line being written reads as far as it can, and what the checker finds on the
//! way is what is offered. After a dot, the members of what stands in front of it, by its type
//! (2528): the fields and methods of a value, the variants and the functions of a type named there,
//! the public names of a module. Where a name stands alone, the variables seen there, the innermost
//! first, then the names of the program the file sees, then the language's own (2529). After `use`,
//! the modules (2531). In a comment, a text or a number, nothing.
//!
//! Only the name is written in (2530); what it is and what its comment says go with it (2533).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::ast::short_name;
use crate::check::{language_type, BUILTINS, HOLE};
use crate::help;
use crate::index::{Index, Symbol, SymbolKind, Target};
use crate::lexer::{self, Part, Tok};
use crate::types::Ty;
use crate::diag::Span;

/// Where the cursor is, as what may be written there.
#[derive(Debug, PartialEq)]
pub enum Context {
    /// After a dot: what stands in front of it ends here, in the file.
    Member(usize),
    /// A name standing alone.
    Name,
    /// The name of the declaration a test is the example of, after `test` at the start of a line
    /// (choice 2807): of the file, or a method of the type of the file written before a dot.
    Example(Option<String>),
    /// A module, after `use`.
    Module,
}

/// One thing offered, in the protocol's words.
#[derive(Debug)]
pub struct Item {
    pub label: String,
    /// The protocol's `CompletionItemKind`.
    pub kind: u32,
    /// What it is, in a line: as it is declared.
    pub detail: String,
    /// What its comment, or its page, tells of it, as markdown.
    pub doc: String,
    /// How it is ordered among the others.
    pub sort: String,
}

const METHOD: u32 = 2;
const FUNCTION: u32 = 3;
const FIELD: u32 = 5;
const VARIABLE: u32 = 6;
const CLASS: u32 = 7;
const MODULE: u32 = 9;
const ENUM: u32 = 13;
const KEYWORD: u32 = 14;
const VARIANT: u32 = 20;
const CONSTANT: u32 = 21;
const STRUCT: u32 = 22;
const TYPE_PARAMETER: u32 = 25;
const INTERFACE: u32 = 8;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word the cursor at `at` is in or right after: where it starts and where it ends.
pub fn word_around(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let start = text[..at].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(at, |(start, _)| start);
    let end = text[at..].char_indices().find(|(_, c)| !is_word(*c)).map_or(text.len(), |(end, _)| at + end);
    (start, end)
}

/// Whether the place is inside a comment, a text or a character, outside the code of a `{...}`
/// of an interpolated text.
fn in_words(text: &str, at: usize) -> bool {
    let (tokens, _) = lexer::lex_all(text, Span::new(0, text.len()), None);
    let next = tokens.partition_point(|token| token.span.start < at);
    if let Some(token) = next.checked_sub(1).map(|before| &tokens[before]) {
        if at < token.span.end || (at == token.span.end && matches!(token.tok, Tok::Str(_) | Tok::Char(_) | Tok::Interp(_)) && !text[..at].ends_with(['"', '\''])) {
            return match &token.tok {
                Tok::Str(_) | Tok::Char(_) => true,
                Tok::Interp(parts) => !parts.iter().any(|part| matches!(part, Part::Code(span, _) if span.start <= at && at <= span.end)),
                _ => false,
            };
        }
    }
    // Not in a token the lexer read whole: a comment, or a text or a character not closed yet,
    // as the line reads up to the place.
    let line_start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let (open, comment) = line_state(&text[line_start..at]);
    comment || matches!(open.last(), Some(Open::Text | Open::Interpolated | Open::Char | Open::Raw(_) | Open::RawInterpolated(_)))
}

/// What may be written at the word from `start` to the cursor at `at`; `None` where nothing is
/// offered.
pub fn context(text: &str, start: usize, at: usize) -> Option<Context> {
    if in_words(text, at) {
        return None;
    }
    let word = &text[start..at];
    // A number is being written.
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let line_start = text[..start].rfind('\n').map_or(0, |end| end + 1);
    let before = &text[line_start..start];
    if let Some(rest) = before.trim_start().strip_prefix("use ") {
        return rest.chars().all(|c| is_word(c) || c == '.' || c == ' ').then_some(Context::Module);
    }
    // `test half`, `test Path.join`: a test of the top of the file, not `test "name"`.
    if let Some(rest) = before.strip_prefix("test ") {
        let rest = rest.trim_start();
        if rest.is_empty() {
            return Some(Context::Example(None));
        }
        if let Some(owner) = rest.strip_suffix('.').filter(|owner| !owner.is_empty() && owner.chars().all(is_word)) {
            return Some(Context::Example(Some(owner.to_string())));
        }
    }
    let Some(front) = before.strip_suffix('.') else { return Some(Context::Name) };
    // `none?.items`: the `?` is the dot's.
    let front = front.strip_suffix('?').unwrap_or(front);
    // `0..` is a range, and `1.` a number.
    if front.ends_with('.') {
        return Some(Context::Name);
    }
    let front = front.trim_end();
    // `.next()` at the start of a line: what it is called on ends on a line above.
    if front.is_empty() {
        let above = text[..line_start].trim_end();
        return (!above.is_empty()).then_some(Context::Member(above.len()));
    }
    // After a number with nothing written yet, a fraction is being written, `1.5`; once a letter
    // is, a member: `3.equals`.
    let number = front.rsplit(|c: char| !is_word(c)).next().is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()));
    if number && word.is_empty() {
        return None;
    }
    Some(Context::Member(line_start + front.len()))
}

fn symbol_kind(kind: SymbolKind) -> u32 {
    match kind {
        SymbolKind::Function => FUNCTION,
        SymbolKind::Method => METHOD,
        SymbolKind::Struct => STRUCT,
        SymbolKind::Enum => ENUM,
        SymbolKind::Variant => VARIANT,
        SymbolKind::Field => FIELD,
        SymbolKind::Alias => CLASS,
        SymbolKind::Interface => INTERFACE,
        SymbolKind::Const => CONSTANT,
        SymbolKind::Static | SymbolKind::CVariable | SymbolKind::Parameter | SymbolKind::Local => VARIABLE,
        SymbolKind::TypeParameter => TYPE_PARAMETER,
    }
}

/// What is offered, and the names already in it.
struct Offer<'a> {
    index: &'a Index,
    /// The module of the file the cursor is in.
    module: &'a str,
    items: Vec<Item>,
    taken: HashSet<String>,
}

impl Offer<'_> {
    fn push(&mut self, item: Item) {
        if !item.label.starts_with("sgCompletion") && self.taken.insert(item.label.clone()) {
            self.items.push(item);
        }
    }

    fn symbol(&mut self, id: usize, sort: &str) {
        let symbol = &self.index.symbols[id];
        let item = Item { label: symbol.name.clone(), kind: symbol_kind(symbol.kind), detail: symbol.shown.clone(), doc: self.index.told(id), sort: format!("{sort}{}", symbol.name) };
        self.push(item);
    }

    fn module_of(&self, symbol: &Symbol) -> &str {
        self.index.files.get(symbol.file).map_or("", |file| file.module.as_str())
    }

    /// A member or a name of another module is seen from here when it is public, or of this
    /// module.
    fn sees(&self, symbol: &Symbol) -> bool {
        symbol.public || self.module_of(symbol) == self.module
    }

    /// The members of a type of the language's own, as its page lists them (choice 2480): of a
    /// value, or the functions of the type itself.
    fn language(&mut self, owner: &str, of_type: bool) {
        let mut names: Vec<&str> = help::members().filter(|member| member.owner == owner && member.is_static == of_type).map(|member| member.name).collect();
        names.dedup();
        for name in names {
            let Some((signatures, told)) = crate::lsp::language_member(&format!("{owner}.{name}")) else { continue };
            self.push(Item { label: name.to_string(), kind: METHOD, detail: signatures, doc: told, sort: format!("1{name}") });
        }
    }

    /// What the language makes for a struct or an enum of the program (choice 2543), as the
    /// rows of every struct and every enum write it: of a value, or the functions of the type.
    fn made(&mut self, owner: usize, of_type: bool) {
        let symbol = &self.index.symbols[owner];
        let every = if symbol.kind == SymbolKind::Enum { "enum" } else { "struct" };
        for &name in &symbol.made {
            if help::member(every, name).first().is_some_and(|row| row.is_static == of_type) {
                if let Some((signatures, told)) = crate::lsp::language_member(&format!("{every}.{name}")) {
                    self.push(Item { label: name.to_string(), kind: METHOD, detail: signatures, doc: told, sort: format!("1{name}") });
                }
            }
        }
    }

    /// What is written after a dot behind a value of this type.
    fn of_value(&mut self, ty: &Ty) {
        let whole = ty;
        let ty = peeled(ty);
        let index = self.index;
        if let Some(owner) = index.owner_symbol(ty) {
            for (id, symbol) in index.symbols.iter().enumerate().filter(|(_, symbol)| symbol.container == Some(owner)) {
                let fits = match symbol.kind {
                    SymbolKind::Field => true,
                    SymbolKind::Method => !symbol.is_static,
                    _ => false,
                };
                if fits && self.sees(symbol) {
                    self.symbol(id, "0");
                }
            }
            self.made(owner, false);
            // A box of an `ICopyable` type is cloned into a box of its own.
            let symbol = &index.symbols[owner];
            if matches!(ty, Ty::Ptr(_)) && !symbol.made.contains(&"clone") && symbol.interfaces.iter().any(|(name, _)| name == "ICopyable") {
                let every = if symbol.kind == SymbolKind::Enum { "enum" } else { "struct" };
                if let Some((signatures, told)) = crate::lsp::language_member(&format!("{every}.clone")) {
                    self.push(Item { label: "clone".to_string(), kind: METHOD, detail: signatures, doc: told, sort: "1clone".to_string() });
                }
            }
        }
        // The items of a tuple: by their names when they have them, else by their places
        // (choice 2756).
        if let Ty::Tuple(items, labels) = ty {
            for (place, item) in items.iter().enumerate() {
                let label = labels.get(place).cloned().unwrap_or_else(|| place.to_string());
                let detail = format!("{item} {label}");
                self.push(Item { label, kind: FIELD, detail, doc: String::new(), sort: format!("0{place:03}") });
            }
        }
        // A value of a type parameter has by name what its `where` asks for (choices 2820, 2842).
        if let Ty::Param(_, bounds) = ty {
            let asked = [("clone", bounds.has("IClonable") || bounds.has("ICopyable")), ("equals", bounds.has("IEquatable")), ("compare", bounds.has("IComparable"))];
            for (name, _) in asked.into_iter().filter(|(_, asked)| *asked) {
                if let Some((signatures, told)) = crate::lsp::language_member(&format!("type parameter.{name}")) {
                    self.push(Item { label: name.to_string(), kind: METHOD, detail: signatures, doc: told, sort: format!("1{name}") });
                }
            }
            // And the methods of the interfaces of the program it is asked for, with those of
            // the interfaces they are over (choice 2909).
            let mut interfaces: Vec<usize> = Vec::new();
            for asked in bounds.own().iter().filter_map(|full| index.globals.get(full)) {
                for id in std::iter::once(asked).chain(index.own_interfaces.get(asked).into_iter().flatten()) {
                    if !interfaces.contains(id) {
                        interfaces.push(*id);
                    }
                }
            }
            for (id, symbol) in index.symbols.iter().enumerate() {
                if symbol.kind == SymbolKind::Method && symbol.container.is_some_and(|owner| interfaces.contains(&owner)) {
                    self.symbol(id, "0");
                }
            }
        } else if let Some(full) = ty.interface().or(match ty {
            Ty::Interface(full) => Some(full.as_str()),
            _ => None,
        }) {
            // A value of an interface has the methods the interface declares, with those of
            // the interfaces it is over (choice 2920).
            let mut interfaces: Vec<usize> = Vec::new();
            if let Some(asked) = index.globals.get(full) {
                interfaces.push(*asked);
                interfaces.extend(index.own_interfaces.get(asked).into_iter().flatten().filter(|id| *id != asked));
            }
            for (id, symbol) in index.symbols.iter().enumerate() {
                if symbol.kind == SymbolKind::Method && symbol.container.is_some_and(|owner| interfaces.contains(&owner)) {
                    self.symbol(id, "0");
                }
            }
        } else if let Some(owner) = language_type(ty) {
            self.language(&owner, false);
        }
        // `makeUnique` of a `shared T`, beside the members of what it points to; `take` of a
        // `T?`, and `replace` of every place (choice 2537).
        if matches!(ty, Ty::Shared(..)) {
            self.language("shared", false);
        }
        if matches!(whole.strip_borrow(), Ty::Nullable(_)) {
            self.language("T?", false);
        }
        self.language("T", false);
    }

    /// What is written after a dot behind the name of a type.
    fn of_type(&mut self, id: usize) {
        let index = self.index;
        let symbol = &index.symbols[id];
        if symbol.kind == SymbolKind::Alias {
            if let Some(ty) = &symbol.ty {
                match index.owner_symbol(ty) {
                    Some(owner) if owner != id => self.of_type(owner),
                    _ => {
                        if let Some(owner) = language_type(ty) {
                            self.language(&owner, true);
                        }
                    }
                }
            }
            return;
        }
        for (member, symbol) in index.symbols.iter().enumerate().filter(|(_, member)| member.container == Some(id)) {
            let fits = match symbol.kind {
                SymbolKind::Variant => true,
                SymbolKind::Method => symbol.is_static,
                _ => false,
            };
            if fits && self.sees(symbol) {
                self.symbol(member, "0");
            }
        }
        // A type of the language's own module has its functions on its page too.
        self.language(&symbol.name, true);
        self.made(id, true);
    }

    /// What is written after the name of a module.
    fn of_module(&mut self, module: &str) {
        let mut found: Vec<usize> = self.index.globals.values().copied().filter(|id| {
            let symbol = &self.index.symbols[*id];
            symbol.container.is_none() && !symbol.full.contains('#') && self.module_of(symbol) == module && self.sees(symbol)
        }).collect();
        found.sort_unstable();
        for id in found {
            self.symbol(id, "0");
        }
        let inner = format!("{module}.");
        let mut modules: Vec<&str> = self.index.files.iter().filter_map(|file| file.module.strip_prefix(inner.as_str())).map(|rest| rest.split('.').next().unwrap_or(rest)).collect();
        modules.sort_unstable();
        modules.dedup();
        for name in modules {
            self.push(Item { label: name.to_string(), kind: MODULE, detail: format!("module {inner}{name}"), doc: String::new(), sort: format!("1{name}") });
        }
    }
}

/// The type of the language's own written at the end of `text` with what it holds, `List` of
/// `List<List<int>>`, as its page names it.
fn generic_owner(text: &str) -> Option<&str> {
    let before = &text[..types_start(text)?];
    let start = before.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(start, _)| start)?;
    let name = &before[start..];
    match name {
        "List" | "HashMap" | "HashSet" | "Channel" | "Atomic" | "Task" => Some(name),
        _ => None,
    }
}

/// Where the `<` is that opens the types `text` ends with, `Stack<List<int>>`: where the name
/// they are written after ends.
fn types_start(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, c) in text.char_indices().rev() {
        match c {
            '>' => depth += 1,
            '<' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

/// The name of the call whose arguments end where `text` ends, its `)` left out: `whenAll` of
/// `Task.whenAll(tasks`.
fn called(text: &str) -> Option<&str> {
    let mut depth = 1;
    for (at, c) in text.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let before = &text[..at];
            let name_start = before.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(at, |(start, _)| start);
            return Some(&before[name_start..]);
        }
    }
    None
}

/// The type behind `read`, `ref` and `?`: what a member is looked for in.
fn peeled(ty: &Ty) -> &Ty {
    match ty {
        Ty::Nullable(inner) | Ty::Read(inner) | Ty::Ref(inner) => peeled(inner),
        _ => ty,
    }
}

/// What is offered at the cursor at `at` in the file `path` of the program at `root` (`every`:
/// a program of a folder, read with all its modules): where the word there starts, and the
/// items. `texts`: what the editor holds, `path` among them; `read`: the name the check gives the
/// file; `cache`: the folders of the cache of packages. `None` where nothing is offered.
pub fn offered(root: &Path, every: bool, texts: HashMap<PathBuf, String>, path: &Path, read: &Path, at: usize, cache: &[PathBuf]) -> Option<(usize, Vec<Item>)> {
    let text = texts.get(path)?;
    let at = at.min(text.len());
    let (start, end) = word_around(text, at);
    let context = context(text, start, at)?;
    let Holed { index, file, text: checked, visible, mut modules, sources } = holed(root, every, texts, path, read, (start, end, HOLE), cache)?;
    if context == Context::Module {
        modules.extend(sources.files[file].map.packages.iter().map(|(written, _)| written.clone()));
        if sources.files[file].map.prefix.is_empty() {
            let folder = if root.is_dir() { root.to_path_buf() } else { root.parent().map(Path::to_path_buf).unwrap_or_default() };
            folders(&folder, "", 0, &mut modules);
        }
        modules.sort_unstable();
        modules.dedup();
    }
    Some((start, items(&index, file, &context, &visible, &modules, &checked)))
}

/// What the check of the text with `HOLE` in place of a word found.
pub(crate) struct Holed {
    pub(crate) index: Index,
    /// The file the cursor is in, as the check counts the files.
    pub(crate) file: usize,
    /// That file as it was checked.
    pub(crate) text: String,
    /// The symbols the file sees by a name alone.
    pub(crate) visible: Vec<usize>,
    /// The modules of the program.
    pub(crate) modules: Vec<String>,
    pub(crate) sources: crate::source::Sources,
}

/// Checks the program with `put` in place of the word from `start` to `end` of the file `path`,
/// `HOLE` or nothing, and what is open on its line closed (choice 2527). `None` when the program
/// cannot be read.
pub(crate) fn holed(root: &Path, every: bool, mut texts: HashMap<PathBuf, String>, path: &Path, read: &Path, (start, end, put): (usize, usize, &str), cache: &[PathBuf]) -> Option<Holed> {
    let text = texts.get(path)?.clone();
    let line_end = text[end..].find('\n').map_or(text.len(), |at| end + at);
    let closed = closers(&text, start, end, line_end);
    texts.insert(path.to_path_buf(), format!("{}{put}{}{closed}{}", &text[..start], &text[end..line_end], &text[line_end..]));
    let sources = std::panic::catch_unwind(|| match crate::source::is_std_source_folder(root) {
        true => crate::source::load_std_over(root, &texts),
        false => crate::load_over(root, every, &texts),
    })
    .ok()?
    .ok()?;
    let file = sources.files.iter().position(|each| Path::new(&each.path) == read)?;
    let hole = sources.files[file].start + start;
    let seen = |prog: &crate::ast::Program, decls: &crate::check::Decls| {
        let index = Index::build(prog, decls, &sources, cache);
        // The names the file sees alone, as the checker finds them from there.
        let mut visible: Vec<usize> = index
            .globals
            .iter()
            .filter(|(full, id)| {
                let symbol = &index.symbols[**id];
                symbol.container.is_none() && !full.contains('#') && decls.sees(&symbol.name, hole).as_deref() == Some(full.as_str())
            })
            .map(|(_, id)| *id)
            .collect();
        visible.sort_unstable();
        let mut modules: Vec<String> = decls.modules().map(str::to_string).collect();
        modules.sort_unstable();
        (index, visible, modules)
    };
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::examine_names(&sources, seen))).ok()?;
    let (index, visible, modules) = found.seen?;
    let text = sources.text[sources.files[file].start..sources.files[file].end].to_string();
    Some(Holed { index, file, text, visible, modules, sources })
}

/// The modules of the folders in `folder`, each a folder with a `.sg` file in it, by the name
/// `use` gives them, as deep as a few folders.
fn folders(folder: &Path, prefix: &str, depth: usize, found: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()).filter(|name| !name.starts_with('.') && name.chars().all(is_word)) else { continue };
        if !path.is_dir() {
            continue;
        }
        let module = format!("{prefix}{name}");
        let has_code = std::fs::read_dir(&path).is_ok_and(|inside| inside.flatten().any(|each| each.path().extension().is_some_and(|ext| ext == "sg")));
        if has_code {
            found.push(module.clone());
        }
        folders(&path, &format!("{module}."), depth + 1, found);
    }
}

/// What is open in a line of code at its end, the outer first.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Open {
    Paren,
    Bracket,
    Block,
    Text,
    Interpolated,
    /// The `{...}` of an interpolated text.
    Code,
    Char,
    /// The value after the `?` of `?:`, before its `:`.
    Cond,
    /// A raw text, `"""..."""`, and one with values, `$"""..."""`.
    /// The `<` of the types a type of the language holds, `List<`.
    Angle,
    /// With how many quotes open and close it.
    Raw(usize),
    RawInterpolated(usize),
}

/// What is open at the end of `line`, and whether a comment was reached on it, where the reading
/// stops.
fn line_state(line: &str) -> (Vec<Open>, bool) {
    line_state_in(line, Vec::new())
}

/// The same, for a line that starts inside what `open` holds: a raw text over several lines.
fn line_state_in(line: &str, mut open: Vec<Open>) -> (Vec<Open>, bool) {
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        // A run of three quotes or more opens a raw text, and the same run closes it.
        let quotes = line[at..].chars().take_while(|each| *each == '"').count();
        match (open.last().copied(), c) {
            // A raw text has no escapes; `{{` in one with values is a brace.
            (Some(Open::Raw(run) | Open::RawInterpolated(run)), '"') if quotes >= run => {
                open.pop();
                for _ in 1..quotes {
                    chars.next();
                }
            }
            (Some(Open::Raw(_) | Open::RawInterpolated(_)), '"') => {
                for _ in 1..quotes {
                    chars.next();
                }
            }
            (Some(Open::RawInterpolated(_)), '{') if next == Some('{') => {
                chars.next();
            }
            (Some(Open::RawInterpolated(_)), '{') => open.push(Open::Code),
            (Some(Open::Raw(_) | Open::RawInterpolated(_)), _) => {}
            (Some(Open::Text | Open::Interpolated | Open::Char), '\\') => {
                chars.next();
            }
            (Some(Open::Text | Open::Interpolated), '"') | (Some(Open::Char), '\'') => {
                open.pop();
            }
            (Some(Open::Interpolated), '{') if next == Some('{') => {
                chars.next();
            }
            (Some(Open::Interpolated), '{') => open.push(Open::Code),
            (Some(Open::Text | Open::Interpolated | Open::Char), _) => {}
            (_, '/') if next == Some('/') => return (open, true),
            (_, '$') if line[at + 1..].starts_with("\"\"\"") => {
                let run = line[at + 1..].chars().take_while(|each| *each == '"').count();
                for _ in 0..run {
                    chars.next();
                }
                open.push(Open::RawInterpolated(run));
            }
            (_, '"') if quotes >= 3 => {
                for _ in 1..quotes {
                    chars.next();
                }
                open.push(Open::Raw(quotes));
            }
            (_, '$') if next == Some('"') => {
                chars.next();
                open.push(Open::Interpolated);
            }
            (_, '"') => open.push(Open::Text),
            (_, '\'') => open.push(Open::Char),
            // `List<Tree>`: a `<` right after the name of a type.
            (_, '<') if line[..at].rsplit(|each: char| !is_word(each)).next().is_some_and(|word| word.starts_with(char::is_uppercase)) => open.push(Open::Angle),
            (Some(Open::Angle), '>') => {
                open.pop();
            }
            (_, '(') => open.push(Open::Paren),
            (_, '[') => open.push(Open::Bracket),
            // A `{` the line goes on after holds a value, or a block of one line; one that ends
            // the line opens a block of the lines below.
            (_, '{') if line[at + 1..].trim().is_empty() => open.push(Open::Block),
            (_, '{') => open.push(Open::Code),
            // `a ? b : c`: a `?` with a space on each side; `string?` and `?.` are not.
            (_, '?') if line[..at].ends_with(' ') && next.is_some_and(char::is_whitespace) => open.push(Open::Cond),
            (Some(Open::Cond), ':') => {
                open.pop();
            }
            (Some(Open::Cond), ')' | ']' | '}' | ',') => {
                while open.last() == Some(&Open::Cond) {
                    open.pop();
                }
                match (open.last(), c) {
                    (Some(Open::Paren), ')') | (Some(Open::Bracket), ']') | (Some(Open::Block | Open::Code), '}') => {
                        open.pop();
                    }
                    _ => {}
                }
            }
            (Some(Open::Paren), ')') | (Some(Open::Bracket), ']') | (Some(Open::Block | Open::Code), '}') => {
                open.pop();
            }
            _ => {}
        }
    }
    (open, false)
}

/// The quotes that close a raw text, as many as opened it.
const QUOTES: &str = "\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"";

/// The raw text that the lines of `above` leave open, if one does.
fn raw_above(above: &str) -> Option<Open> {
    let mut raw = None;
    for line in above.lines() {
        let (open, _) = line_state_in(line, raw.into_iter().collect());
        raw = open.last().copied().filter(|last| matches!(last, Open::Raw(_) | Open::RawInterpolated(_)));
    }
    raw
}

/// What is still open where the line of the cursor ends, the way an editor that closes what is
/// opened would have closed it: a text, a `{...}` of a text, a `(` or a `[` of the line; so that
/// a line being written reads, and what is seen at the cursor is found (choice 2527). A `{` of
/// code is a block, which goes on in the lines after. A `(` or a `[` is left open when the next
/// line is written further in: the line goes on there.
fn closers(text: &str, start: usize, end: usize, line_end: usize) -> String {
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    // A line that starts a block and has no `{` yet: the block is opened too, and closed when no
    // body follows, written further in.
    let indent = |line: &str| line.len() - line.trim_start().len();
    let next = text[line_end..].lines().skip(1).find(|line| !line.trim().is_empty());
    let body_below = next.is_some_and(|next| indent(next) > indent(&text[line_start..line_end]));
    let line = &text[line_start..line_end];
    let words = line.trim_start().trim_start_matches("} ");
    // `words: for word in list`: the label of a loop is passed over.
    let words = words.split_once(": ").filter(|(label, _)| !label.is_empty() && label.chars().all(is_word)).map_or(words, |(_, rest)| rest);
    // A `{` of a block, not one of a value (`List<int> { 1 }`) nor of a `{...}` of an
    // interpolated text; one that ends the line opens a block all the same.
    let tokens = lexer::lex_all(text, Span::new(line_start, line_end), None).0;
    let code_tokens: Vec<&lexer::Token> = tokens.iter().filter(|token| !matches!(token.tok, Tok::Newline | Tok::Eof)).collect();
    let brace = code_tokens.last().is_some_and(|token| token.tok == Tok::LBrace) || code_tokens.iter().enumerate().any(|(at, token)| token.tok == Tok::LBrace && !value_brace(&code_tokens, at));
    // An arm of a `match` or a `select` cut before its `=>`: the line it is in opens one.
    let opens = opener(text, line_start).map(str::trim).filter(|opener| opener.ends_with('{') && !tokens.iter().any(|token| token.tok == Tok::FatArrow));
    let select = opens.is_some_and(|opener| ["select {", "select (", "await select "].iter().any(|word| opener.starts_with(word)) || [" select {", " select ("].iter().any(|word| opener.contains(word)));
    let arm = opens.filter(|opener| select || opener.starts_with("match ") || opener.contains(" match ")).map(|_| {
        // An arm of a `select` is a call, `texts.receive()`: one whose name is being written
        // after a dot is called, and a name alone is what is received from.
        let rest = text[end..line_end].trim().is_empty();
        let call = match () {
            _ if select && rest && text[..start].ends_with('.') => "()",
            _ if select && rest && text[line_start..start].trim().is_empty() => ".receive()",
            _ => "",
        };
        // The body of the arm, below it when it is written further in.
        format!("{call} => {}", if body_below { "{" } else { "{}" })
    });
    // An item of a value written over several lines, `crc = this.crc,` in `return Entry {`: one
    // cut before its comma is given one, so that the item below it is the next.
    let value = opener(text, line_start).map(str::trim).and_then(|opener| opener.strip_suffix('{')).map(str::trim_end).is_some_and(|front| {
        let first = front.split_whitespace().next().unwrap_or("");
        let last = front.rsplit(|c: char| !is_word(c)).next().unwrap_or("");
        !["if", "else", "for", "while", "match", "select", "await", "lock", "struct", "union", "enum", "flags", "packed", "public", "test", "unsafe", "extern", "async", "yield", "}"].contains(&first)
            && !front.ends_with("=>")
            && (front.ends_with(['=', '>', ']']) || (front.ends_with(is_word) && last.starts_with(char::is_uppercase)))
    });
    let code = format!("{}{}", &text[line_start..start], &text[end..line_end]);
    let inner = [" match ", "(match ", " select ("].iter().filter_map(|word| code.find(word).map(|at| at + 1)).min();
    let heads = ["if ", "else if ", "} else if ", "while ", "for ", "match ", "lock ", "await lock ", "select (", "await select ("];
    // A line that ends with an operator goes on in the line below it, written further in.
    let goes_on = |code: &str| {
        let code = code.trim_end();
        ["&&", "||", "+", "-", "*", "/", "%", "^", "|", "&", "==", "!=", "<=", ">=", ",", "("].iter().any(|op| code.ends_with(op))
    };
    // The head of a block goes on below when the line below opens the block and what follows
    // it is not written further in than it (that would be a block inside the body).
    let head_line = heads.iter().any(|word| words.starts_with(word)) || head_of_function(words) || inner.is_some() || arm.is_some();
    let mut deeper = text[line_end..].lines().skip(1).filter(|below| !below.trim().is_empty());
    let (first_below, second_below) = (deeper.next(), deeper.next());
    let head_goes_on = first_below.is_some_and(|below| below.trim_end().ends_with('{')) && !second_below.zip(first_below).is_some_and(|(second, first)| indent(second) > indent(first));
    if body_below && goes_on(&code) && (!head_line || head_goes_on) {
        // What the lines below do not close is closed here, and the head of an `if` goes on
        // below after an `&&`: `if s[i + ` cut, then `s[i] == 0 {`.
        let (open, _) = line_state(&code);
        let pairs: Vec<&Open> = open.iter().filter(|each| matches!(each, Open::Paren | Open::Bracket)).collect();
        let closed = closed_below(text, line_end, indent(line));
        // Cut right after an operator, nothing after the name: the line below goes on with no
        // operator of its own.
        let cut = text[end..line_end].trim().is_empty();
        let and = if cut && ["if ", "else if ", "} else if ", "while "].iter().any(|word| words.starts_with(word)) { " &&" } else { "" };
        if open.iter().any(|each| !matches!(each, Open::Paren | Open::Bracket)) {
            return String::new();
        }
        if pairs.len() <= closed {
            return and.to_string();
        }
        let shut: String = pairs[closed..].iter().rev().map(|each| if **each == Open::Paren { ")" } else { "]" }).collect();
        return format!("{shut}{and}");
    }
    // The last line of the head of an `if` written over several: what opens the block is the
    // first line of the head, the lines above that end with an operator.
    let first = text[..line_start].lines().rev().filter(|above| !above.trim().is_empty()).take_while(|above| goes_on(above)).last();
    let continued = first.filter(|first| heads.iter().any(|word| first.trim_start().starts_with(word)) && indent(first) < indent(line));
    let body_below = match continued {
        Some(first) => next.is_some_and(|next| indent(next) > indent(first)),
        None => body_below,
    };
    let keyword = (heads.iter().any(|word| words.starts_with(word)) || inner.is_some() || continued.is_some()) && !brace;
    // `int compare(read this, read Ver`: the head of a function, its body below.
    let head = !keyword && body_below && !brace && head_of_function(words);
    let read = match () {
        // `print(match read answer {` with its arms below: the lines after close what is open
        // before the `match`.
        _ if keyword && body_below && inner.is_some() && !words.starts_with("match ") => code[inner.unwrap_or(0)..].to_string(),
        // `}, try parse(t)))`: what is open after the block the `}` closes was opened on the
        // line that opened that block, the first above written as far in.
        _ if words.len() < line.trim_start().len() || line.trim_start() == "}" || line.trim_start().starts_with("},") || line.trim_start().starts_with("})") => {
            let above = text[..line_start].lines().rev().find(|above| !above.trim().is_empty() && indent(above) <= indent(line));
            match above.filter(|above| indent(above) == indent(line)) {
                Some(above) => format!("{} {}", above.trim(), code.trim_start()),
                None => code.clone(),
            }
        }
        _ => code.clone(),
    };
    // A line inside a raw text that goes on below: what it opens is closed, the text is not.
    let raw = raw_above(&text[..line_start]);
    let (mut open, _) = line_state_in(&read, raw.into_iter().collect());
    if raw.is_some() && open.first() == raw.as_ref() {
        open.remove(0);
    }
    // A raw text this line opens and a line below closes, `print($"""` over several lines: the
    // line that closes it closes what is open around it too.
    if raw.is_none() && open.last().is_some_and(|last| matches!(last, Open::Raw(_) | Open::RawInterpolated(_))) {
        let mut carried = open.last().copied();
        for below in text[line_end..].lines().skip(1) {
            let (state, _) = line_state_in(below, carried.into_iter().collect());
            carried = state.first().copied().filter(|first| Some(first) == carried.as_ref());
            if carried.is_none() {
                return String::new();
            }
        }
    }
    // A `{` of a value that ends the line, with nothing written further in below it, is closed
    // on the line: `List<Version> { ` being written.
    let read_tokens = lexer::lex_all(&read, Span::new(0, read.len()), None).0;
    let read_tokens: Vec<&lexer::Token> = read_tokens.iter().filter(|token| !matches!(token.tok, Tok::Newline | Tok::Eof)).collect();
    let block_line = ["if ", "else", "} else", "while ", "for ", "match ", "lock ", "await lock ", "select ", "await select ", "unsafe "].iter().any(|word| words.starts_with(word));
    if open.last() == Some(&Open::Block) && !body_below && !block_line && read_tokens.last().is_some_and(|token| token.tok == Tok::LBrace) && value_brace(&read_tokens, read_tokens.len() - 1) {
        *open.last_mut().expect("just seen") = Open::Code;
    }
    // `lock a as x, b` waits for the name of the last one.
    let lock = keyword && ["lock ", "await lock "].iter().any(|word| words.starts_with(word)) && !words.rsplit(',').next().unwrap_or(words).contains(" as ");
    let after_block = open.iter().rposition(|each| *each == Open::Block).map_or(0, |at| at + 1);
    let open = &open[after_block..];
    let comma = value && !body_below && next.is_some_and(|next| indent(next) == indent(line) && !next.trim_start().starts_with('}')) && (!open.is_empty() || !code.trim_end().ends_with([',', '{']));
    let in_text = open.iter().any(|each| matches!(each, Open::Text | Open::Interpolated | Open::Char | Open::Raw(_) | Open::RawInterpolated(_)));
    // A word alone in the body of a type with a body below it: the type a method gives, its
    // name still to come.
    let in_type = opener(text, line_start).map(str::trim_start).is_some_and(|opener| {
        let opener = opener.trim_start_matches("public ").trim_start_matches("flags ").trim_start_matches("packed ");
        ["struct ", "union ", "enum "].iter().any(|word| opener.starts_with(word))
    });
    if in_type && body_below && code.trim().is_empty() {
        return " sgCompletionName_7f3a() {".to_string();
    }
    // A `(` or a `[` is left open where the lines written further in below close it: the line
    // goes on there. Those they do not close are closed here (a value that goes on after an
    // operator, `f(a) ^` and the next line).
    let mut open = open.to_vec();
    if !in_text && !keyword && !head && arm.is_none() && body_below {
        let closed = closed_below(text, line_end, indent(line));
        let pairs = open.iter().filter(|each| matches!(each, Open::Paren | Open::Bracket)).count();
        if closed >= pairs {
            return String::new();
        }
        // The outer ones, closed below, stay open.
        let mut left = closed;
        open.retain(|each| match each {
            Open::Paren | Open::Bracket if left > 0 => {
                left -= 1;
                false
            }
            _ => true,
        });
    }
    let open = &open[..];
    let block = match (keyword || head, body_below) {
        (false, _) => "",
        (true, true) => " {",
        (true, false) => " {}",
    };
    // `print(HashMap<int, ` cut: a type of the language in the arguments of a call is made there,
    // `HashMap<int, bool>()`, where a parameter or a variant gives a field its type.
    let made_in_call = !in_type && !head_of_function(words);
    open.iter()
        .enumerate()
        .rev()
        .map(|(at, each)| match each {
            Open::Angle if made_in_call && at > 0 && open[at - 1] == Open::Paren => ">()",
            Open::Paren => ")",
            Open::Bracket => "]",
            Open::Text | Open::Interpolated => "\"",
            Open::Raw(run) | Open::RawInterpolated(run) => &QUOTES[..*run.min(&QUOTES.len())],
            Open::Char => "'",
            Open::Code | Open::Block => "}",
            Open::Angle => ">",
            Open::Cond => " : sgCompletionElse_7f3a",
        })
        .chain(comma.then_some(","))
        .chain(lock.then(|| {
            // `lock (read token) queue as q when ...`: cut inside the token, the place locked is
            // still to come; one that waits has a `when`.
            let token = ["lock (", "await lock ("].iter().any(|word| words.starts_with(word));
            let place = if token && open.first() == Some(&Open::Paren) { " sgCompletionLocked_7f3a" } else { "" };
            let when = if token || words.starts_with("await lock ") { " when true" } else { "" };
            format!("{place} as sgCompletionAs_7f3a{when}")
        }).as_deref())
        .chain(arm.as_deref())
        .chain(std::iter::once(block))
        .collect()
}

/// How many `(` and `[` opened above the lines written further in than `indent` below the line
/// ending at `line_end` close.
fn closed_below(text: &str, line_end: usize, indent: usize) -> usize {
    let deeper = |below: &str| below.len() - below.trim_start().len() > indent;
    let below_end = text[line_end..].lines().skip(1).take_while(|below| below.trim().is_empty() || deeper(below)).map(|below| below.len() + 1).sum::<usize>();
    let below = Span::new((line_end + 1).min(text.len()), (line_end + 1 + below_end).min(text.len()));
    let (mut depth, mut closed) = (0usize, 0usize);
    for token in lexer::lex_all(text, below, None).0 {
        match token.tok {
            Tok::LParen | Tok::LBracket => depth += 1,
            Tok::RParen | Tok::RBracket if depth > 0 => depth -= 1,
            Tok::RParen | Tok::RBracket => closed += 1,
            _ => {}
        }
    }
    closed
}

/// Whether the `{` at `at` among the tokens of a line holds a value: after the name of a type,
/// `List<int> {`, `byte[1] {`, or where a value goes, `= {`, `({`, `, {`.
fn value_brace(tokens: &[&lexer::Token], at: usize) -> bool {
    match at.checked_sub(1).map(|before| &tokens[before].tok) {
        Some(Tok::Ident(name)) => name.starts_with(char::is_uppercase),
        Some(Tok::Gt | Tok::RBracket | Tok::Assign | Tok::LParen | Tok::Comma | Tok::LBrace) => true,
        _ => false,
    }
}

/// The line that opens the block the line starting at `line_start` is in: the first one above
/// it, past blank lines, written less far in.
fn opener(text: &str, line_start: usize) -> Option<&str> {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let here = indent(text[line_start..].lines().next().unwrap_or(""));
    text[..line_start].lines().rev().find(|line| !line.trim().is_empty() && indent(line) < here)
}

/// Whether the line after the one `at` is in, past blank lines, is written further in.
fn body_below(text: &str, at: usize) -> bool {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let start = text[..at.min(text.len())].rfind('\n').map_or(0, |found| found + 1);
    let mut lines = text[start..].lines();
    let Some(line) = lines.next() else { return false };
    lines.find(|next| !next.trim().is_empty()).is_some_and(|next| indent(next) > indent(line))
}

/// Whether a line starts as the head of a function does: words of a type, then a name, then
/// `(`, with no `=` before it; `public`, `async` and the like are words of it too.
fn head_of_function(line: &str) -> bool {
    let Some((before, _)) = line.split_once('(') else { return false };
    let words: Vec<&str> = before.split_whitespace().collect();
    let first = words.first().copied().unwrap_or("");
    words.len() >= 2 && !before.contains('=') && !["return", "yield", "var", "if", "while", "for", "match", "else", "lock", "await", "try", "_"].contains(&first) && words.last().is_some_and(|name| name.chars().all(is_word))
}

/// Whether what a line holds before the cursor asks for an interface next: `where T :`, with
/// the interfaces already written after it.
fn asks_an_interface(before: &str) -> bool {
    let Some(at) = before.rfind("where ") else { return false };
    if before[..at].ends_with(is_word) {
        return false;
    }
    let Some((param, asked)) = before[at + "where ".len()..].split_once(':') else { return false };
    let param = param.trim();
    !param.is_empty() && param.chars().all(is_word) && asked.chars().all(|c| is_word(c) || c == ',' || c == ' ')
}

/// Whether what a line holds before the cursor names an interface next: after the `:` in the
/// head of a struct, a union, an enum or an interface, with the names already written after it.
/// Gives the word the head starts with.
fn head_names_an_interface(before: &str) -> Option<&'static str> {
    let (head, said) = before.split_once(':')?;
    if !said.chars().all(|c| is_word(c) || c == ',' || c == ' ' || c == '.') {
        return None;
    }
    let mut words = head.split_whitespace().rev();
    // The name, with its sources and type parameters, then the word in front of it.
    let name = words.next()?;
    let name = name.split('<').next().unwrap_or(name);
    if name.is_empty() || !name.chars().all(is_word) || head.contains('(') && !head.contains("align(") && !head.contains("packed(") {
        return None;
    }
    ["struct", "union", "enum", "interface"].into_iter().find(|word| words.clone().next() == Some(*word))
}

/// The type parameters of the generic function the cursor at `at` is in, as its head writes
/// them between `<` and `>` after its name: read from the text, so that they are offered also
/// while the function does not parse yet.
fn type_params_around(text: &str, at: usize) -> Vec<&str> {
    let at = at.min(text.len());
    let mut line_start = text[..at].rfind('\n').map_or(0, |found| found + 1);
    // The head: the line of the cursor, or the last one above it that starts at the margin.
    let head = loop {
        let line = text[line_start..].lines().next().unwrap_or("");
        if line.starts_with(|c: char| !c.is_whitespace()) {
            break line;
        }
        if line_start == 0 {
            return Vec::new();
        }
        line_start = text[..line_start - 1].rfind('\n').map_or(0, |found| found + 1);
    };
    // A generic struct or union: its type parameters are seen in its fields and in its methods.
    // They come after the sources of what it borrows: `struct Items<from list, T>`.
    let of_type = ["struct ", "union "].iter().find_map(|word| head.find(word).filter(|at| head[..*at].split_whitespace().all(|word| word == "public")).map(|at| &head[at + word.len()..]));
    if let Some(after) = of_type {
        let name = after.find(|c: char| !is_word(c)).unwrap_or(after.len());
        let inside = after[name..].strip_prefix('<').and_then(|rest| rest.split('>').next()).unwrap_or("");
        let mut found: Vec<&str> = inside.split(',').map(str::trim).filter(|name| !name.is_empty() && name.chars().all(is_word) && !name.contains(HOLE)).collect();
        // And those of the method the cursor is in, `U convert<U>(...)`: its head is the last
        // line at or above the cursor that is written as far right as the first line of the
        // body of the type.
        let body = line_start + head.len();
        let indent = |line: &str| line.len() - line.trim_start().len();
        let member = text[body..].lines().skip(1).find(|line| !line.trim().is_empty()).map(indent);
        let cursor_start = text[..at].rfind('\n').map_or(0, |found| found + 1);
        let cursor_line = text[cursor_start..].lines().next().unwrap_or("");
        let mut lines = text[body..cursor_start.max(body)].lines().chain(std::iter::once(cursor_line)).rev();
        if let Some(method) = lines.find(|line| !line.trim().is_empty() && Some(indent(line)) == member) {
            found.extend(own_type_params(method));
        }
        return found;
    }
    own_type_params(head)
}

/// The type parameters a function or a method writes after its name, with the `(` right after
/// them: `T larger<T>(`.
fn own_type_params(head: &str) -> Vec<&str> {
    for (open, _) in head.match_indices('<') {
        if !head[..open].ends_with(is_word) {
            continue;
        }
        let Some(close) = head[open..].find('>').map(|close| open + close) else { continue };
        let names = &head[open + 1..close];
        if !head[close + 1..].starts_with('(') || !names.chars().all(|c| is_word(c) || c == ',' || c == ' ') {
            continue;
        }
        return names.split(',').map(str::trim).filter(|name| !name.is_empty() && !name.contains(HOLE)).collect();
    }
    Vec::new()
}

/// What is offered at the cursor, from the index of the text checked with `HOLE` in place of the
/// word there. `file`: the file the cursor is in; `visible`: the symbols the file sees by a name
/// alone; `modules`: the modules of the program; `text`: the file as checked.
pub fn items(index: &Index, file: usize, context: &Context, visible: &[usize], modules: &[String], text: &str) -> Vec<Item> {
    let module = index.files.get(file).map_or("", |file| file.module.as_str());
    let mut offer = Offer { index, module, items: Vec::new(), taken: HashSet::new() };
    match context {
        Context::Module => {
            for name in modules.iter().filter(|name| name.as_str() != module) {
                offer.push(Item { label: name.clone(), kind: MODULE, detail: format!("module {name}"), doc: String::new(), sort: format!("0{name}") });
            }
        }
        Context::Member(end) => member(&mut offer, file, *end, text),
        Context::Example(owner) => {
            let declared = |symbol: &Symbol| symbol.file == file && symbol.origin != crate::index::Origin::Std && !symbol.full.contains('#') && symbol.name != HOLE;
            match owner {
                None => {
                    let kinds = [SymbolKind::Function, SymbolKind::Struct, SymbolKind::Enum, SymbolKind::Interface, SymbolKind::Alias, SymbolKind::Const, SymbolKind::Static];
                    for (id, symbol) in index.symbols.iter().enumerate() {
                        if declared(symbol) && symbol.container.is_none() && kinds.contains(&symbol.kind) {
                            offer.symbol(id, "1");
                        }
                    }
                }
                Some(owner) => {
                    let Some(owner) = index.symbols.iter().position(|symbol| declared(symbol) && symbol.container.is_none() && symbol.name == *owner) else { return Vec::new() };
                    for (id, symbol) in index.symbols.iter().enumerate() {
                        if symbol.container == Some(owner) && symbol.kind == SymbolKind::Method {
                            offer.symbol(id, "1");
                        }
                    }
                }
            }
        }
        Context::Name => {
            // A name being declared is the program's to choose. A word alone on its line in a
            // union or an enum is read as a variant, but with a body written further in below
            // it is the type a method gives, its name still to come.
            if index.symbols.iter().any(|symbol| symbol.name == HOLE && !(symbol.kind == SymbolKind::Variant && symbol.file == file && body_below(text, symbol.name_span.start))) {
                return Vec::new();
            }
            let hole = text.find(HOLE).unwrap_or(text.len());
            // After `where T :` an interface is written, and nothing else (choices 2816, 2834).
            if asks_an_interface(&text[text[..hole].rfind('\n').map_or(0, |at| at + 1)..hole]) {
                for (at, name) in crate::types::Bounds::NAMES.iter().enumerate() {
                    let summary = help::words().find(|(word, ..)| word == name).map_or(String::new(), |(_, _, summary, _)| summary.to_string());
                    offer.push(Item { label: name.to_string(), kind: INTERFACE, detail: format!("interface {name}"), doc: summary, sort: format!("0{at:05}") });
                }
                // And the interfaces of the program the file sees (choice 2909), its own first.
                for id in visible.iter().filter(|id| index.symbols[**id].kind == SymbolKind::Interface) {
                    let sort = if offer.module_of(&index.symbols[*id]) == module { "1" } else { "2" };
                    offer.symbol(*id, sort);
                }
                return offer.items;
            }
            // After the `:` in the head of a type or of an interface, the interfaces it names:
            // those of the language for a type, and those of the program (choices 2907, 2908).
            // An enum writes the type of its numbers there too, so it is offered the rest as well.
            let head = head_names_an_interface(&text[text[..hole].rfind('\n').map_or(0, |at| at + 1)..hole]);
            if let Some(word) = head {
                if word != "interface" {
                    for (at, name) in crate::check::INTERFACES.iter().enumerate() {
                        let summary = help::words().find(|(word, ..)| word == name).map_or(String::new(), |(_, _, summary, _)| summary.to_string());
                        offer.push(Item { label: name.to_string(), kind: INTERFACE, detail: format!("interface {name}"), doc: summary, sort: format!("0{at:05}") });
                    }
                }
                for id in visible.iter().filter(|id| index.symbols[**id].kind == SymbolKind::Interface) {
                    let sort = if offer.module_of(&index.symbols[*id]) == module { "1" } else { "2" };
                    offer.symbol(*id, sort);
                }
                if word != "enum" {
                    return offer.items;
                }
            }
            // The type parameters of the generic function the cursor is in.
            for (at, name) in type_params_around(text, hole).into_iter().enumerate() {
                offer.push(Item { label: name.to_string(), kind: TYPE_PARAMETER, detail: format!("type parameter {name}"), doc: String::new(), sort: format!("0{:05}", 40_000 + at) });
            }
            for (at, (name, ty)) in index.hole_scope.iter().flatten().enumerate() {
                let shown = format!("{ty} {name}").replace("std.", "");
                offer.push(Item { label: name.clone(), kind: VARIABLE, detail: shown, doc: String::new(), sort: format!("0{at:05}") });
            }
            for (at, id) in index.hole_globals.iter().enumerate() {
                let symbol = &index.symbols[*id];
                offer.push(Item { label: symbol.name.clone(), kind: symbol_kind(symbol.kind), detail: symbol.shown.clone(), doc: index.told(*id), sort: format!("0{:05}", 50_000 + at) });
            }
            // An interface is named after a `:` and after `where`, and where a type may start
            // (choice 2915): at the start of a line (`IShape* shape = ...`, a field), after
            // `read` and `ref`, between `<` and `>` (`List<IShape*>`), and after `(` and `,`,
            // where the parameters of a function are written; not where only a value is, after
            // `=`, `return` or an operator.
            let before = text[text[..hole].rfind('\n').map_or(0, |at| at + 1)..hole].trim_end();
            let typed = before.trim_start().is_empty() || before.ends_with(['<', '(', ',']) || ["read", "ref"].iter().any(|word| before.strip_suffix(word).is_some_and(|rest| !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_')));
            for id in visible.iter().filter(|id| typed || index.symbols[**id].kind != SymbolKind::Interface) {
                let symbol = &index.symbols[*id];
                let sort = match () {
                    _ if offer.module_of(symbol) == module => "1",
                    _ if symbol.origin == crate::index::Origin::Std => "3",
                    _ => "2",
                };
                offer.symbol(*id, sort);
            }
            // The types of the language's own module, seen from every module, also those of
            // its files the program does not read yet.
            for name in crate::source::std_types() {
                offer.push(Item { label: name.to_string(), kind: CLASS, detail: format!("type {name}"), doc: String::new(), sort: format!("3{name}") });
            }
            // A module, written in front of one of its names.
            let mut firsts: Vec<&str> = modules.iter().map(|name| name.split('.').next().unwrap_or(name)).chain([crate::source::STD_MODULE]).collect();
            firsts.sort_unstable();
            firsts.dedup();
            for name in firsts {
                offer.push(Item { label: name.to_string(), kind: MODULE, detail: format!("module {name}"), doc: String::new(), sort: format!("2{name}") });
            }
            for name in BUILTINS {
                offer.push(Item { label: name.to_string(), kind: FUNCTION, detail: format!("{name}(...)"), doc: String::new(), sort: format!("3{name}") });
            }
            for (name, kind, summary, address) in help::words() {
                if !name.chars().all(is_word) || name == "this" || (kind == "library type" && !crate::check::is_language_type(name)) {
                    continue;
                }
                let (shown_kind, sort) = match kind {
                    "keyword" => (KEYWORD, "4"),
                    "value" => (CONSTANT, "3"),
                    "library type" => (CLASS, "3"),
                    _ => (KEYWORD, "3"),
                };
                let doc = match address.is_empty() {
                    true => crate::lsp::markdown_text(summary),
                    false => format!("{}\n\n[{} in the library]({address})", crate::lsp::markdown_text(summary), crate::lsp::markdown_text(&format!("`{name}`"))),
                };
                offer.push(Item { label: name.to_string(), kind: shown_kind, detail: kind.to_string(), doc, sort: format!("{sort}{name}") });
            }
        }
    }
    offer.items
}

/// What is offered after a dot, by what stands in front of it, ending at `end`.
fn member(offer: &mut Offer, file: usize, end: usize, text: &str) {
    let index = offer.index;
    let Some(known) = index.files.get(file) else { return };
    // `List<byte>.`: a type written with what it holds, whose functions are offered.
    if text[..end].ends_with('>') {
        if let Some(owner) = generic_owner(&text[..end]) {
            return offer.language(owner, true);
        }
        // `Stack<int>.`, `Option<T>.`: a generic struct or union of the program written with
        // its types, whose functions and variants are offered, as after its name alone.
        if let Some(name_end) = types_start(&text[..end]) {
            let next = known.refs.partition_point(|each| each.span.start < name_end);
            if let Some(Target::Symbol(id)) = known.refs[..next].last().filter(|each| each.span.end == name_end).map(|each| &each.target) {
                if matches!(index.symbols[*id].kind, SymbolKind::Struct | SymbolKind::Enum) {
                    return offer.of_type(*id);
                }
            }
        }
    }
    // A name in front: a type, a module, or something with a type.
    let next = known.refs.partition_point(|each| each.span.start < end);
    let named = known.refs[..next].last().filter(|each| each.span.end == end);
    if let Some(named) = named {
        match &named.target {
            Target::Module(module) => return offer.of_module(module),
            Target::Symbol(id) => {
                let symbol = &index.symbols[*id];
                match symbol.kind {
                    SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Alias => return offer.of_type(*id),
                    SymbolKind::Function => return,
                    _ => {}
                }
            }
            Target::Language(_) => {}
        }
    }
    // The widest expression that ends there.
    let typed = known.types.iter().filter(|(span, _)| span.end == end).min_by_key(|(span, _)| span.start).map(|(_, ty)| ty.clone());
    let typed = typed.or_else(|| named.and_then(|named| index.symbol(&named.target)).and_then(|symbol| symbol.ty.clone()));
    if let Some(ty) = typed {
        return offer.of_value(&ty);
    }
    // A type of the language's own, written by its name: `File.`, `int.`; the streams of the
    // program, which are values.
    let word = &text[word_around(text, end).0..end];
    // `Task.whenAll(tasks).` and `group.whenAll().`: the task is waited for where it is
    // written, and has no type before.
    if let Some(call) = text[..end].strip_suffix(')').and_then(|inner| called(inner)) {
        if matches!(call, "whenAll" | "whenAny" | "whenRoom") {
            return offer.of_value(&Ty::Task(Box::new(Ty::Void)));
        }
    }
    // A text or a character written out, in a line the check could not read: `"a".`.
    let line_start = text[..end].rfind('\n').map_or(0, |at| at + 1);
    let (tokens, _) = lexer::lex_all(text, Span::new(line_start, end), None);
    if let Some(token) = tokens.iter().rev().find(|token| !matches!(token.tok, Tok::Newline | Tok::Eof)).filter(|token| token.span.end == end) {
        match token.tok {
            Tok::Str(_) => return offer.of_value(&Ty::Str),
            Tok::Char(_) => return offer.of_value(&Ty::Char),
            Tok::Interp(_) => return offer.of_value(&Ty::Fmt),
            _ => {}
        }
    }
    match word {
        "Stdin" => return offer.of_value(&Ty::Reader(false)),
        "Stdout" | "Stderr" => return offer.of_value(&Ty::Writer),
        _ => {}
    }
    if crate::check::is_language_type(word) {
        let owner = match Ty::from_name(word) {
            Some(ty) if ty.is_number() => "number".to_string(),
            _ => short_name(word).to_string(),
        };
        offer.language(&owner, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context_at(text: &str) -> Option<Context> {
        let at = text.find('|').expect("a cursor");
        let text = text.replace('|', "");
        let (start, _) = word_around(&text, at);
        context(&text, start, at)
    }

    fn closed(text: &str) -> String {
        let at = text.find('|').expect("a cursor");
        let text = text.replace('|', "");
        let (start, end) = word_around(&text, at);
        let line_end = text[end..].find('\n').map_or(text.len(), |found| end + found);
        closers(&text, start, end, line_end)
    }

    #[test]
    fn closes_what_the_line_left_open() {
        assert_eq!(closed("print(foo(a, b|"), "))");
        assert_eq!(closed("print(foo(a, b|)"), ")");
        assert_eq!(closed("print(a|)"), "");
        assert_eq!(closed("print($\"{p.|"), "}\")");
        assert_eq!(closed("print(\"x)\", y|"), ")");
        assert_eq!(closed("var c = 'a' + x|"), "");
        assert_eq!(closed("if ok(x|) {"), "");
        assert_eq!(closed("if ok(x| {"), "");
        assert_eq!(closed("var p = Point { x = a|"), "}");
        assert_eq!(closed("var p = Point {|\n"), "}");
        // Raw texts, on one line and over several.
        assert_eq!(closed("print($\"\"\"{a|"), "}\"\"\")");
        assert_eq!(closed("print($\"\"\"x {{y}} {a|"), "}\"\"\")");
        assert_eq!(closed("print(\"\"\"\"a \"\"\" b\"\"\"\")\nprint(x|"), ")");
        assert_eq!(closed("print($\"\"\"\n    name: {a|\n    \"\"\")\n"), "}");
        assert_eq!(closed("var p = Point {|\n    x = 1\n}\n"), "");
        assert_eq!(closed("var v = List<Version> { |\nprint(v)\n"), "}");
        assert_eq!(closed("return match s|\n"), " {}");
        assert_eq!(closed("call(a|\n        b)\n"), "");
        assert_eq!(closed("call(a|\nnext()\n"), ")");
        assert_eq!(closed("var x = f(s.w|\n        ^ g(t)\nnext()\n"), ")");
        assert_eq!(closed("var x = f(g(s.w|\n        , 2)\nnext()\n"), ")");
        assert_eq!(closed("var a = xs[i|"), "]");
        assert_eq!(closed("if a.b|\n        body()\n"), " {");
        assert_eq!(closed("if a.b|\nafter()\n"), " {}");
        assert_eq!(closed("int compare(read this, read Ver|\n    return 0\n"), ") {");
        assert_eq!(closed("var a = compare(x, y|\n    z)\n"), "");
        assert_eq!(closed("} else if ok(a|\n"), ") {}");
        assert_eq!(closed("for x in xs|"), " {}");
        assert_eq!(closed("if x| {"), "");
        assert_eq!(closed("lock x|"), " as sgCompletionAs_7f3a {}");
        assert_eq!(closed("print(a ? read b|"), " : sgCompletionElse_7f3a)");
        assert_eq!(closed("var z = p is not null ? p.a|"), " : sgCompletionElse_7f3a");
        assert_eq!(closed("var z = a ? b : c|"), "");
        assert_eq!(closed("string? s = x|"), "");
        assert_eq!(closed("lock a as b, x|"), " as sgCompletionAs_7f3a {}");
        // A `{` of an interpolated text opens no block.
        assert_eq!(closed("if p.has($\"{a}\") || p.b|\n    body()\n"), " {");
        assert_eq!(closed("match f($\"{a|\n    Ok(_) => x\n"), "}\") {");
        // An arm cut before its `=>`; one of a `select` is a call.
        assert_eq!(closed("match s {\n    Rect(w, h) when w|\n    _ => 0\n"), " => {}");
        assert_eq!(closed("select {\n    b.send(x|\n    ended => 0\n"), ") => {}");
        assert_eq!(closed("await select {\n    texts.r|\n"), "() => {}");
        assert_eq!(closed("match s {\n    One(x) => x|\n"), "");
        // A `match` inside a call, its arms below; what a `}` leaves open after its block.
        assert_eq!(closed("print(match read a|\n    _ => 0\n})\n"), " {");
        assert_eq!(closed("return f(g(1), match s {\n    _ => 0\n}, try parse(t|\n"), "))");
        assert_eq!(closed("words: for word in read l|\n    body()\n"), " {");
        assert_eq!(closed("if a &&\n    b.c|\nafter()\n"), " {}");
        assert_eq!(closed("if a &&\n        b.c|\n    body()\n"), " {");
        assert_eq!(closed("if a.b| &&\n        c {\n    body()\n"), "");
        assert_eq!(closed("if s[i + b|\n        s[i] == 0 {\n    body()\n"), "] &&");
        assert_eq!(closed("if start + s|\n    body()\n"), " {");
        assert_eq!(closed("if a == b|\n        c == d {\n    body()\n"), " &&");
        assert_eq!(closed("if a == b| &&\n        c == d {\n    body()\n"), "");
        assert_eq!(closed("var n = match int.parse(t|\n    Ok(v) => v\n}\n"), ") {");
        assert_eq!(closed("match c {\n    Made(p) or Gone(p|\n        body()\n    }\n"), ") => {");
        assert_eq!(closed("if start + s|\n    if b {\n        c()\n    }\n"), " {");
        assert_eq!(closed("union Shape {\n    Empty\n\n    Sha|\n        return 0\n    }\n"), " sgCompletionName_7f3a() {");
        assert_eq!(closed("var m = HashMap<int, string> { {t|\nnext()\n"), "}}");
        assert_eq!(closed("union Tree {\n    Node(List<Tr|\n}\n"), ">)");
        assert_eq!(closed("void walk(List<Tr|\n"), ">)");
        assert_eq!(closed("print(HashMap<int, b|"), ">())");
        assert_eq!(closed("print(a|$\"\"\"\n    x {b}\n    \"\"\")\n"), "");
        assert_eq!(closed("print(a|$\"\"\"\n    x {b}\n"), "\"\"\")");
        assert_eq!(closed("await lock j|\n    body()\n"), " as sgCompletionAs_7f3a when true {");
        assert_eq!(closed("lock (read t|\n    body()\n"), ") sgCompletionLocked_7f3a as sgCompletionAs_7f3a when true {");
        assert_eq!(closed("print($\"a {{b}} {c|"), "}\")");
        assert_eq!(closed("if await f(read List<string> { \"a\" }).g|\n    body()\n"), " {");
        // An item of a value over several lines, cut before its comma.
        assert_eq!(closed("return Entry {\n    crc = this.c|\n    flags = 0\n}\n"), ",");
        assert_eq!(closed("return Entry {\n    crc = f(a|\n    flags = 0\n}\n"), "),");
        assert_eq!(closed("const Kind[2] All = {\n    Kind.A|\n    Kind.B\n}\n"), ",");
        assert_eq!(closed("return Entry {\n    crc = this.c|\n}\n"), "");
        assert_eq!(closed("if ok {\n    a.b|\n    c()\n}\n"), "");
        assert_eq!(closed("match r {\n    Ok(n) => {\n        sum += n|\n        count += 1\n    }\n"), "");
        assert_eq!(closed("select {\n    numb|\n    ended => 0\n"), ".receive() => {}");
        assert_eq!(closed("select {\n    texts.r|\n        body()\n    }\n"), "() => {");
        assert_eq!(closed("match r {\n    Ok(got) when g|\n        body()\n    }\n"), " => {");
        assert_eq!(closed("var chosen = select (read late.t|\n    ended => 0\n"), ") {");
    }

    #[test]
    fn tells_where_the_cursor_is() {
        assert_eq!(context_at("var a = p.|"), Some(Context::Member(9)));
        assert_eq!(context_at("var a = p.na|me"), Some(Context::Member(9)));
        assert_eq!(context_at("var a = p .x|"), Some(Context::Member(9)));
        assert_eq!(context_at("var a = co|"), Some(Context::Name));
        assert_eq!(context_at("|"), Some(Context::Name));
        assert_eq!(context_at("use geo|"), Some(Context::Module));
        assert_eq!(context_at("use geo.sha|"), Some(Context::Module));
        assert_eq!(context_at("for i in 0..|"), Some(Context::Name));
        assert_eq!(context_at("var a = 1.|"), None);
        assert_eq!(context_at("var a = xs[1].|"), Some(Context::Member(13)));
        assert_eq!(context_at("var a = 1.5|"), None);
        assert_eq!(context_at("var a = 3.eq|"), Some(Context::Member(9)));
        assert_eq!(context_at("var a = xs\n    .ne|"), Some(Context::Member(10)));
        assert_eq!(context_at("var a = xs\n    .|"), Some(Context::Member(10)));
        assert_eq!(context_at("var a = 12|"), None);
        assert_eq!(context_at("var a = \"p.|\""), None);
        assert_eq!(context_at("var a = \"p.|"), None);
        assert_eq!(context_at("var a = 'x|"), None);
        assert_eq!(context_at("var a = 1 // p.|"), None);
        assert_eq!(context_at("var a = $\"{p.|}\""), Some(Context::Member(12)));
        assert_eq!(context_at("var a = $\"p.|{q}\""), None);
        assert_eq!(context_at(".|"), None);
        assert_eq!(context_at("print(none?.it|)"), Some(Context::Member(10)));
    }
}
