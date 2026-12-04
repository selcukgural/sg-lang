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
    comment || matches!(open.last(), Some(Open::Text | Open::Interpolated | Open::Char))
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
        SymbolKind::Const => CONSTANT,
        SymbolKind::Static | SymbolKind::CVariable | SymbolKind::Parameter | SymbolKind::Local => VARIABLE,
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
        let item = Item { label: symbol.name.clone(), kind: symbol_kind(symbol.kind), detail: symbol.shown.clone(), doc: crate::lsp::markdown_text(&symbol.doc), sort: format!("{sort}{}", symbol.name) };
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
        if let Some(owner) = language_type(ty) {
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
    let mut depth = 0;
    for (at, c) in text.char_indices().rev() {
        match c {
            '>' => depth += 1,
            '<' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let before = &text[..at];
            let start = before.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(start, _)| start)?;
            let name = &before[start..];
            return match name {
                "List" | "HashMap" | "HashSet" | "Channel" | "Atomic" | "Task" => Some(name),
                _ => None,
            };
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
}

/// What is open at the end of `line`, and whether a comment was reached on it, where the reading
/// stops.
fn line_state(line: &str) -> (Vec<Open>, bool) {
    let mut open: Vec<Open> = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        match (open.last().copied(), c) {
            (Some(Open::Text | Open::Interpolated | Open::Char), '\\') => {
                chars.next();
            }
            (Some(Open::Text | Open::Interpolated), '"') | (Some(Open::Char), '\'') => {
                open.pop();
            }
            (Some(Open::Interpolated), '{') => open.push(Open::Code),
            (Some(Open::Text | Open::Interpolated | Open::Char), _) => {}
            (_, '/') if next == Some('/') => return (open, true),
            (_, '$') if next == Some('"') => {
                chars.next();
                open.push(Open::Interpolated);
            }
            (_, '"') => open.push(Open::Text),
            (_, '\'') => open.push(Open::Char),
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
    let keyword = (["if ", "else if ", "while ", "for ", "match ", "lock ", "await lock "].iter().any(|word| words.starts_with(word)) || words.contains(" match ")) && !line.contains('{');
    // `int compare(read this, read Ver`: the head of a function, its body below.
    let head = !keyword && body_below && !line.contains('{') && head_of_function(words);
    let (open, _) = line_state(&format!("{}{}", &text[line_start..start], &text[end..line_end]));
    // `lock a as x, b` waits for the name of the last one.
    let lock = keyword && ["lock ", "await lock "].iter().any(|word| words.starts_with(word)) && !words.rsplit(',').next().unwrap_or(words).contains(" as ");
    let after_block = open.iter().rposition(|each| *each == Open::Block).map_or(0, |at| at + 1);
    let open = &open[after_block..];
    let in_text = open.iter().any(|each| matches!(each, Open::Text | Open::Interpolated | Open::Char));
    if !in_text && !keyword && !head && body_below {
        return String::new();
    }
    let block = match (keyword || head, body_below) {
        (false, _) => "",
        (true, true) => " {",
        (true, false) => " {}",
    };
    open.iter()
        .rev()
        .map(|each| match each {
            Open::Paren => ")",
            Open::Bracket => "]",
            Open::Text | Open::Interpolated => "\"",
            Open::Char => "'",
            Open::Code | Open::Block => "}",
            Open::Cond => " : sgCompletionElse_7f3a",
        })
        .chain(lock.then_some(" as sgCompletionAs_7f3a"))
        .chain(std::iter::once(block))
        .collect()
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
    words.len() >= 2 && !before.contains('=') && !["return", "var", "if", "while", "for", "match", "else", "lock", "await", "try", "_"].contains(&first) && words.last().is_some_and(|name| name.chars().all(is_word))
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
        Context::Name => {
            // A name being declared is the program's to choose. A word alone on its line in a
            // union or an enum is read as a variant, but with a body written further in below
            // it is the type a method gives, its name still to come.
            if index.symbols.iter().any(|symbol| symbol.name == HOLE && !(symbol.kind == SymbolKind::Variant && symbol.file == file && body_below(text, symbol.name_span.start))) {
                return Vec::new();
            }
            for (at, (name, ty)) in index.hole_scope.iter().flatten().enumerate() {
                let shown = format!("{ty} {name}").replace("std.", "");
                offer.push(Item { label: name.clone(), kind: VARIABLE, detail: shown, doc: String::new(), sort: format!("0{at:05}") });
            }
            for (at, id) in index.hole_globals.iter().enumerate() {
                let symbol = &index.symbols[*id];
                offer.push(Item { label: symbol.name.clone(), kind: symbol_kind(symbol.kind), detail: symbol.shown.clone(), doc: crate::lsp::markdown_text(&symbol.doc), sort: format!("0{:05}", 50_000 + at) });
            }
            for id in visible {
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
        if matches!(call, "whenAll" | "whenAny") {
            return offer.of_value(&Ty::Task(Box::new(Ty::Void)));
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
        assert_eq!(closed("var p = Point {|\n"), "");
        assert_eq!(closed("return match s|\n"), " {}");
        assert_eq!(closed("call(a|\n        b)\n"), "");
        assert_eq!(closed("call(a|\nnext()\n"), ")");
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
