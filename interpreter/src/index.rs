//! What the language server knows of a checked program: what each name written in it means,
//! where each thing is declared, and the type of each expression. It is built once after a
//! check, from what the checker noted as it went (`check::Recorder`) and from the declarations
//! of the tree, and is plain data that the server keeps and reads from any thread.
//!
//! Every place is counted from the start of its own file, so that a change of one file leaves
//! what is known of the others where it was.
//!
//! Only what is certain is kept: a name the checker noted is taken when the text at its place
//! is the name of what it was found to mean, and left out otherwise.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::ast::{short_name, Func, Program, This};
use crate::check::{Decls, Meant};
use crate::diag::Span;
use crate::source::Sources;
use crate::types::Ty;

/// The members the language makes for a struct or an enum of a program (choice 2543): a type of
/// the program named as one of the language's (`struct List`) is not one for the others.
pub const MADE: &[&str] = &["clone", "equals", "compare", "fromValue", "fromBytes", "has", "isEmpty", "none"];

/// What the language makes for a struct (`numbered` is `None`) or an enum, that it does not write
/// itself (choice 2543): `clone` of an `IClonable` one, `equals` of an `IEquatable` one, `fromBytes`
/// of a struct of numbers, and of an enum with numbers `fromValue`, and `compare` when it is
/// `IComparable`; of a `flags enum` (`flags`) `has`, `isEmpty` and `none` too.
/// A method the checker made in the program's place, the `compare` of an enum with numbers, is
/// at the name of its type (`at`), and is not one the program writes.
fn made(interfaces: &[(String, Span)], methods: &[crate::ast::Func], at: Span, of_numbers: bool, numbered: Option<bool>, flags: bool) -> Vec<&'static str> {
    let says = |word: &str| interfaces.iter().any(|(name, _)| name == word);
    let numbered = numbered.unwrap_or(false);
    let mut made = Vec::new();
    for (name, given) in [("clone", says("IClonable")), ("equals", says("IEquatable")), ("compare", numbered && says("IComparable")), ("fromValue", numbered), ("fromBytes", of_numbers), ("has", flags), ("isEmpty", flags), ("none", flags)] {
        if given && !methods.iter().any(|method| method.name == name && method.name_span != at) {
            made.push(name);
        }
    }
    made
}

/// A type parameter with what its `where` asks of it, as it is written: `T : IComparable, IHashable`.
fn asked(param: &crate::ast::TypeParam) -> String {
    format!("{} : {}", param.name, param.bounds.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", "))
}

/// What kind of thing a name declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Struct,
    Enum,
    Variant,
    Field,
    Alias,
    Const,
    Static,
    Parameter,
    Local,
    /// A variable of C, declared in an `extern` block.
    CVariable,
    /// A type parameter of a generic function: `T` in `T larger<T>(T a, T b)`.
    TypeParameter,
    /// An interface of the program's own: `interface IShape { ... }`. Its methods are `Method`s
    /// in it.
    Interface,
}

/// Whose code a file is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// The program's own.
    #[default]
    Program,
    /// A package a `local` line of `sg.project` gives a folder for.
    LocalPackage,
    /// A package of the cache, which no one edits.
    CachedPackage,
    /// The language's own module, which has no file on the disk.
    Std,
}

/// Something a program declares.
pub struct Symbol {
    pub kind: SymbolKind,
    /// As it is written where it is declared.
    pub name: String,
    /// With its module, or its type for a member: what the checker calls it.
    pub full: String,
    /// The type a field, a method or a variant belongs to.
    pub container: Option<usize>,
    /// The file it is declared in, as `Sources::files` counts them.
    pub file: usize,
    /// Where its name is written, in its file.
    pub name_span: Span,
    /// The whole of the declaration, from its first word to its last character; the name, for a
    /// parameter or a variable.
    pub range: Span,
    /// The line that tells of it, as SG writes one: `int add(int a, int b)`, `read string name`.
    pub shown: String,
    /// What it holds, or what a function gives.
    pub ty: Option<Ty>,
    /// What the `//` lines right above the declaration tell of it, with no empty line between
    /// (choice 2476), each without its `//`; empty when there are none, and for a parameter or
    /// a variable.
    pub doc: String,
    pub public: bool,
    pub origin: Origin,
    /// Its name is C's, and C calls it or is called by it: a function or a variable of an
    /// `extern` block, a type of C written there, a function written with `export`.
    pub c_name: bool,
    /// A method that takes no `this`: it is called on its type, `Point.create(1, 2)`.
    pub is_static: bool,
    /// Of a struct or an enum: the members the language makes for it (choice 2543), by what it
    /// says it is and holds, for completion to offer: `clone` of an `IClonable` one.
    pub made: Vec<&'static str>,
    /// Of a struct or an enum: the names after `:` in its head, what it says it is, each with
    /// where it is written in the file (choice 2560).
    pub interfaces: Vec<(String, Span)>,
}

/// A `test` block of a file the check read: what the editor runs one at a time (choice 2553),
/// and what a call in it is shown under (choice 2558).
pub struct Test {
    pub name: String,
    /// Where its name is written, with its quotes.
    pub name_span: Span,
    /// The whole of it, from `test` to its `}`.
    pub range: Span,
}

/// What a name means.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A symbol, by its number in `Index::symbols`.
    Symbol(usize),
    /// A module, by its full name.
    Module(String),
    /// Something of the language, which no file declares: a variant of `IoError`, the
    /// `compare` the language gives an enum with numbers. By the name the checker has for it.
    Language(String),
}

/// A name written in a file.
pub struct Ref {
    pub span: Span,
    pub target: Target,
    /// The name is written here to declare the symbol.
    pub declares: bool,
}

#[derive(Default)]
pub struct FileIndex {
    /// Every name of the file whose meaning is known, in the order they are written; no two
    /// share a byte.
    pub refs: Vec<Ref>,
    /// Every expression that was checked, with its type, in the order they start; of two that
    /// start together the shorter comes first.
    pub types: Vec<(Span, Ty)>,
    /// What the file declares outside every body, in the order it is written.
    pub outline: Vec<usize>,
    /// The `test` blocks of the file the check read, in the order they are written.
    pub tests: Vec<Test>,
    /// Whose code the file is.
    pub origin: Origin,
    /// The module the file is of: empty for the root.
    pub module: String,
}

#[derive(Default)]
pub struct Index {
    /// One for each file of `Sources::files`.
    pub files: Vec<FileIndex>,
    pub symbols: Vec<Symbol>,
    /// The types, functions, consts, statics and aliases, by full name.
    pub globals: HashMap<String, usize>,
    /// The variables and parameters seen where `check::HOLE` is read as a name (choice 2527),
    /// the innermost first.
    pub hole_scope: Option<Vec<(String, Ty)>>,
    /// The consts and statics of the blocks seen there, the innermost first.
    pub hole_globals: Vec<usize>,
    /// The example of a declaration (`test half { ... }`, choice 2806), by the number of its
    /// symbol: the lines of the body of the test, as written there, without the indent they
    /// share.
    pub examples: HashMap<usize, String>,
    /// The interfaces of the program's own each struct, union and enum has, by the numbers of
    /// their symbols: those it names and every interface they are over. For an interface, the
    /// interfaces it is over, near or far.
    pub own_interfaces: HashMap<usize, Vec<usize>>,
}

/// The `//` lines right above the line a declaration starts on, with no empty line between
/// (choice 2476): their text, each without `//` and the one space after it. Nothing when the
/// declaration does not start its line, as a variant written after another on one line.
fn doc_above(text: &str, start: usize) -> String {
    let line_start = text[..start].rfind('\n').map_or(0, |end| end + 1);
    if !text[line_start..start].trim().is_empty() {
        return String::new();
    }
    let mut lines: Vec<&str> = Vec::new();
    let mut end = line_start;
    while end > 0 {
        let above = text[..end - 1].rfind('\n').map_or(0, |at| at + 1);
        let Some(comment) = text[above..end - 1].trim().strip_prefix("//") else { break };
        lines.push(comment.strip_prefix(' ').unwrap_or(comment));
        end = above;
    }
    lines.reverse();
    lines.join("\n")
}

/// The lines of the body of an example, without the line of its `{` and of its `}` when nothing
/// else is on them, and without the indent the lines that are not empty share.
fn example_lines(body: &str) -> String {
    let lines: Vec<&str> = body.lines().map(str::trim_end).collect();
    let first = lines.iter().position(|line| !line.is_empty()).unwrap_or(lines.len());
    let last = lines.iter().rposition(|line| !line.is_empty()).map_or(first, |at| at + 1);
    let lines = &lines[first..last];
    let indent = lines.iter().filter(|line| !line.is_empty()).map(|line| line.len() - line.trim_start().len()).min().unwrap_or(0);
    lines.iter().map(|line| line.get(indent..).unwrap_or("")).collect::<Vec<_>>().join("\n")
}

impl Index {
    /// What tells of a symbol, as markdown: the `//` lines above it (`lsp::markdown_text`), and
    /// its example under them as code (choice 2806).
    pub fn told(&self, id: usize) -> String {
        let mut told = crate::lsp::markdown_text(&self.symbols[id].doc);
        if let Some(example) = self.examples.get(&id) {
            // A fence longer than any run of backticks in the code, which may hold one in a text.
            let mut fence = "```".to_string();
            while example.contains(fence.as_str()) {
                fence.push('`');
            }
            if !told.is_empty() {
                told.push_str("\n\n");
            }
            told.push_str(&format!("Example:\n\n{fence}sg\n{example}\n{fence}"));
        }
        told
    }
}

/// The types of the language's own module are written without it.
fn plain(text: String) -> String {
    text.replace("std.", "")
}

struct Builder<'a> {
    sources: &'a Sources,
    decls: &'a Decls,
    cache: &'a [PathBuf],
    /// Where each declaration is written, by where its name starts (`Program::extents`).
    extents: &'a HashMap<usize, Span>,
    index: Index,
    members: HashMap<(String, String), usize>,
    /// The parameters and variables, by where their names start in the whole text.
    locals: HashMap<usize, usize>,
    /// Where the names of parameters start.
    params: HashSet<usize>,
    /// Where the name of each symbol starts.
    declared: HashSet<usize>,
}

/// The name a const or a static of a block is written by: its full name ends in `#` and where
/// it is declared, so that two blocks may each have one of the name.
fn written(full: &str) -> &str {
    short_name(full.split('#').next().unwrap_or(full))
}

impl<'a> Builder<'a> {
    fn file_of(&self, at: usize) -> usize {
        self.sources.files.iter().position(|file| at <= file.end).unwrap_or(self.sources.files.len().saturating_sub(1))
    }

    /// The text at a span of the whole program, when the span lies in one file.
    fn text(&self, span: Span) -> Option<&'a str> {
        let file = self.sources.files.get(self.file_of(span.start))?;
        (span.start >= file.start && span.end <= file.end && span.start <= span.end).then(|| self.sources.text.get(span.start..span.end)).flatten()
    }

    fn origin(&self, file: usize) -> Origin {
        let file = &self.sources.files[file];
        match () {
            _ if file.path.starts_with("<built-in>") => Origin::Std,
            _ if file.map.prefix.is_empty() => Origin::Program,
            _ if self.cache.iter().any(|folder| Path::new(&file.path).starts_with(folder)) => Origin::CachedPackage,
            _ => Origin::LocalPackage,
        }
    }

    /// Adds a symbol whose name is written at `name_span`, if it is: a declaration the tool
    /// made itself (the function that gives a static its value) has no name there.
    #[allow(clippy::too_many_arguments)]
    fn symbol(&mut self, kind: SymbolKind, full: &str, name: &str, name_span: Span, container: Option<usize>, shown: String, ty: Option<Ty>, public: bool) -> Option<usize> {
        if self.text(name_span) != Some(name) {
            return None;
        }
        let file = self.file_of(name_span.start);
        let start = self.sources.files[file].start;
        let span = Span::new(name_span.start - start, name_span.end - start);
        let end = self.sources.files[file].end;
        let range = match self.extents.get(&name_span.start) {
            Some(whole) if whole.start >= start && whole.start <= name_span.start && whole.end >= name_span.end && whole.end <= end => Span::new(whole.start - start, whole.end - start),
            _ => span,
        };
        let text = &self.sources.text[start..end];
        let doc = match kind {
            SymbolKind::Parameter | SymbolKind::Local | SymbolKind::TypeParameter => String::new(),
            _ => doc_above(text, range.start),
        };
        let id = self.index.symbols.len();
        self.declared.insert(name_span.start);
        self.index.symbols.push(Symbol { kind, name: name.to_string(), full: full.to_string(), container, file, name_span: span, range, shown: plain(shown), ty, doc, public, origin: self.origin(file), c_name: false, is_static: false, made: Vec::new(), interfaces: Vec::new() });
        self.index.files[file].refs.push(Ref { span, target: Target::Symbol(id), declares: true });
        Some(id)
    }

    /// How a function or a method is written at its head.
    fn head(&self, func: &Func, owner: Option<&str>, name: &str) -> (String, Option<Ty>) {
        let key = if owner.is_some() { name } else { func.name.as_str() };
        let Some(signature) = self.decls.signature(owner, key) else { return (format!("{name}(...)"), None) };
        let this = signature.this.map(|this| match this {
            This::Value => "this",
            This::Read => "read this",
            This::Ref => "ref this",
        });
        let params: Vec<String> = this.map(str::to_string).into_iter().chain(signature.params.iter().map(|(name, ty)| format!("{ty} {name}"))).collect();
        let words = format!("{}{}{}", if func.public { "public " } else { "" }, if signature.is_async { "async " } else { "" }, if func.yields { "yield " } else { "" });
        // The type parameters of a generic function, and what each is asked for.
        let types = match func.generics.is_empty() {
            true => String::new(),
            false => format!("<{}>", func.generics.iter().map(|param| param.name.as_str()).collect::<Vec<_>>().join(", ")),
        };
        let asked: String = func.generics.iter().filter(|param| !param.bounds.is_empty()).map(|param| format!(" where {}", asked(param))).collect();
        (format!("{words}{} {name}{types}({}){asked}", signature.ret, params.join(", ")), Some(signature.ret.clone()))
    }

    /// The type parameters of a function or of a struct: the checker notes each use of one by
    /// where it is declared, as it notes a variable; its `where` names it once more.
    fn type_params(&mut self, generics: &[crate::ast::TypeParam]) {
        for param in generics {
            let shown = match param.bounds.is_empty() {
                true => param.name.clone(),
                false => asked(param),
            };
            let Some(param_id) = self.symbol(SymbolKind::TypeParameter, &param.name, &param.name, param.span, None, shown, None, false) else { continue };
            self.locals.insert(param.span.start, param_id);
            if let Some(at) = param.asked.filter(|at| self.text(*at) == Some(param.name.as_str())) {
                let (file, span) = self.in_file(at);
                self.index.files[file].refs.push(Ref { span, target: Target::Symbol(param_id), declares: false });
            }
        }
    }

    fn function(&mut self, func: &Func, owner: Option<(&str, usize)>) {
        let name = short_name(&func.name);
        let (shown, ret) = self.head(func, owner.map(|(owner, _)| owner), name);
        let kind = if owner.is_some() { SymbolKind::Method } else { SymbolKind::Function };
        let full = match owner {
            Some((owner, _)) => format!("{owner}.{name}"),
            None => func.name.clone(),
        };
        let Some(id) = self.symbol(kind, &full, name, func.name_span, owner.map(|(_, id)| id), shown, ret, func.public) else { return };
        self.index.symbols[id].c_name = func.foreign.is_some() || func.export;
        self.index.symbols[id].is_static = owner.is_some() && self.decls.signature(owner.map(|(owner, _)| owner), name).is_some_and(|signature| signature.this.is_none());
        match owner {
            Some((owner, _)) => {
                self.members.insert((owner.to_string(), name.to_string()), id);
            }
            None => {
                self.index.globals.insert(func.name.clone(), id);
                let file = self.index.symbols[id].file;
                self.index.files[file].outline.push(id);
            }
        }
        self.params.extend(func.params.iter().map(|param| param.span.start));
        self.type_params(&func.generics);
        // The `where` of a method names a type parameter of its struct.
        for param in &func.owner_generics {
            let Some(param_id) = self.locals.get(&param.span.start).copied() else { continue };
            if let Some(at) = param.asked.filter(|at| self.text(*at) == Some(param.name.as_str())) {
                let (file, span) = self.in_file(at);
                self.index.files[file].refs.push(Ref { span, target: Target::Symbol(param_id), declares: false });
            }
        }
        // The parameters, also of a function that has no body to declare them in; and each
        // name after `from`, which is one of them.
        let types: HashMap<String, Ty> = self.decls.signature(owner.map(|(owner, _)| owner), if owner.is_some() { name } else { func.name.as_str() }).map(|signature| signature.params.iter().map(|(name, ty)| (name.to_string(), (*ty).clone())).collect()).unwrap_or_default();
        let mut named: HashMap<&str, usize> = HashMap::new();
        for param in &func.params {
            let shown = match types.get(&param.name) {
                Some(ty) => format!("{ty} {}", param.name),
                None => param.name.clone(),
            };
            if let Some(param_id) = self.symbol(SymbolKind::Parameter, &param.name, &param.name, param.span, None, shown, types.get(&param.name).cloned(), false) {
                self.locals.insert(param.span.start, param_id);
                named.insert(param.name.as_str(), param_id);
            }
        }
        for item in &func.from {
            let Some(target) = named.get(item.name.as_str()) else { continue };
            // The name is the last word of `from name` or `from source: name`, and the first of
            // `from name.source`.
            let Some(text) = self.text(item.span) else { continue };
            let first = (item.source.is_some() && text.strip_prefix(item.name.as_str()).is_some_and(|rest| rest.trim_start().starts_with('.'))).then_some(0);
            let Some(at) = first.or_else(|| text.rfind(item.name.as_str()).filter(|at| at + item.name.len() == text.trim_end().len())) else { continue };
            let (file, span) = self.in_file(Span::new(item.span.start + at, item.span.start + at + item.name.len()));
            self.index.files[file].refs.push(Ref { span, target: Target::Symbol(*target), declares: false });
        }
    }

    fn declarations(&mut self, prog: &Program) {
        let outlined = |builder: &mut Builder, id: usize| {
            let file = builder.index.symbols[id].file;
            builder.index.files[file].outline.push(id);
        };
        // The structs as they are written: a generic struct once, and not its copies.
        for decl in prog.structs.iter().chain(&prog.generic_structs).filter(|decl| decl.made_of.is_none()) {
            let name = short_name(&decl.name);
            let words = if decl.public { "public " } else { "" };
            let types = match decl.generics.is_empty() {
                true => String::new(),
                false => format!("<{}>", decl.generics.iter().map(|param| param.name.as_str()).collect::<Vec<_>>().join(", ")),
            };
            let Some(id) = self.symbol(SymbolKind::Struct, &decl.name, name, decl.name_span, None, format!("{words}struct {name}{types}"), Some(Ty::Struct(decl.name.clone())), decl.public) else { continue };
            self.type_params(&decl.generics);
            self.index.symbols[id].c_name = decl.opaque;
            // `fromBytes` of a struct of plain data, which every pattern of bits is a value of, as
            // the checker reads it: structs of numbers inside it too.
            let of_numbers = self.decls.reads_from_bytes(&decl.name);
            self.index.symbols[id].made = made(&decl.interfaces, &decl.methods, decl.name_span, of_numbers, None, false);
            self.index.symbols[id].interfaces = self.said(&decl.interfaces);
            self.index.globals.insert(decl.name.clone(), id);
            outlined(self, id);
            for field in &decl.fields {
                let ty = self.decls.fields(&decl.name).and_then(|fields| fields.iter().find(|(name, _)| *name == field.name)).map(|(_, ty)| ty.clone());
                let shown = match &ty {
                    Some(ty) => format!("{ty} {}", field.name),
                    None => field.name.clone(),
                };
                if let Some(member) = self.symbol(SymbolKind::Field, &format!("{}.{}", decl.name, field.name), &field.name, field.span, Some(id), shown, ty, field.public) {
                    self.members.insert((decl.name.clone(), field.name.clone()), member);
                }
            }
            // The methods as they are written: one with type parameters of its own once, and
            // not its copies.
            for method in decl.methods.iter().filter(|method| method.made_of.is_none()).chain(&decl.generic_methods) {
                self.function(method, Some((&decl.name, id)));
            }
        }
        // The enums and unions as they are written: a generic union once, and not its copies.
        for decl in prog.enums.iter().chain(&prog.generic_enums).filter(|decl| decl.made_of.is_none()) {
            let name = short_name(&decl.name);
            let words = if decl.public { "public " } else { "" };
            let flags = if decl.flags.is_some() { "flags " } else { "" };
            let types = match decl.generics.is_empty() {
                true => String::new(),
                false => format!("<{}>", decl.generics.iter().map(|param| param.name.as_str()).collect::<Vec<_>>().join(", ")),
            };
            let Some(id) = self.symbol(SymbolKind::Enum, &decl.name, name, decl.name_span, None, format!("{words}{flags}{} {name}{types}", decl.word()), Some(Ty::Enum(decl.name.clone())), decl.public) else { continue };
            self.type_params(&decl.generics);
            self.index.symbols[id].made = made(&decl.interfaces, &decl.methods, decl.name_span, false, Some(decl.numbers.is_some()), decl.flags.is_some());
            self.index.symbols[id].interfaces = self.said(&decl.interfaces);
            self.index.globals.insert(decl.name.clone(), id);
            outlined(self, id);
            for variant in &decl.variants {
                let carried = self.decls.variants(&decl.name).and_then(|variants| variants.iter().find(|(name, _)| *name == variant.name)).map(|(_, fields)| fields.as_slice()).unwrap_or_default();
                let shown = match carried.is_empty() {
                    true => format!("{name}.{}", variant.name),
                    false => format!("{name}.{}({})", variant.name, carried.iter().map(|(field, ty)| format!("{ty} {field}")).collect::<Vec<_>>().join(", ")),
                };
                let Some(member) = self.symbol(SymbolKind::Variant, &format!("{}.{}", decl.name, variant.name), &variant.name, variant.span, Some(id), shown, Some(Ty::Enum(decl.name.clone())), decl.public) else { continue };
                self.members.insert((decl.name.clone(), variant.name.clone()), member);
                // A flag is written by its name alone in the bits of a flag below it
                // (`All = Read | Write`), where it is the const of its bits.
                if let (Some(_), Some(full)) = (decl.flags, &variant.number) {
                    self.index.globals.insert(full.clone(), member);
                }
                // What the variant carries, each under its name: a pattern takes them by place.
                for (at, field) in variant.fields.iter().enumerate() {
                    let ty = carried.get(at).map(|(_, ty)| ty.clone());
                    let shown = match &ty {
                        Some(ty) => format!("{ty} {}", field.name),
                        None => field.name.clone(),
                    };
                    self.symbol(SymbolKind::Field, &format!("{}.{}.{}", decl.name, variant.name, field.name), &field.name, field.span, Some(member), shown, ty, decl.public);
                }
            }
            for method in decl.methods.iter().filter(|method| method.made_of.is_none()).chain(&decl.generic_methods) {
                self.function(method, Some((&decl.name, id)));
            }
        }
        // The functions as they are written: a generic function once, and not its copies.
        for func in prog.funcs.iter().chain(&prog.generics).filter(|func| func.made_of.is_none()) {
            self.function(func, None);
        }
        // The interfaces of the program's own, each with the signatures it declares.
        for decl in &prog.interfaces {
            let name = short_name(&decl.name);
            let words = if decl.public { "public " } else { "" };
            let over = match decl.over.is_empty() {
                true => String::new(),
                false => format!(" : {}", decl.over.iter().map(|(over, _)| short_name(over)).collect::<Vec<_>>().join(", ")),
            };
            let Some(id) = self.symbol(SymbolKind::Interface, &decl.name, name, decl.name_span, None, format!("{words}interface {name}{over}"), None, decl.public) else { continue };
            self.index.globals.insert(decl.name.clone(), id);
            outlined(self, id);
            for method in &decl.methods {
                self.function(method, Some((&decl.name, id)));
            }
        }
        // Which of them each type has, and each interface is over.
        let having: Vec<(usize, Vec<usize>)> = self
            .index
            .globals
            .iter()
            .filter(|(_, id)| matches!(self.index.symbols[**id].kind, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Interface))
            .map(|(full, id)| (*id, self.decls.own_interfaces(full).into_iter().filter_map(|interface| self.index.globals.get(interface).copied()).collect::<Vec<usize>>()))
            .filter(|(_, interfaces)| !interfaces.is_empty())
            .collect();
        self.index.own_interfaces = having.into_iter().collect();
        for decl in &prog.aliases {
            let name = short_name(&decl.name);
            let written = self.text(decl.ty.span).unwrap_or("...").to_string();
            let words = if decl.public { "public " } else { "" };
            if let Some(id) = self.symbol(SymbolKind::Alias, &decl.name, name, decl.name_span, None, format!("{words}{} {name} = {written}", if decl.distinct { "distinct" } else { "alias" }), self.decls.alias_type(&decl.name), decl.public) {
                self.index.globals.insert(decl.name.clone(), id);
                outlined(self, id);
            }
        }
        let valued = |builder: &Builder, word: &str, full: &str, name: &str| {
            let ty = builder.decls.value_type(full).cloned();
            let shown = match &ty {
                Some(ty) => format!("{word} {ty} {name}"),
                None => format!("{word} {name}"),
            };
            (shown, ty)
        };
        for decl in &prog.consts {
            // A `const assert` has no name, and the const the tool makes of the value a parameter,
            // a field or a variant is given is noted at the name of that one, whose it is.
            if decl.assert.is_some() || self.declared.contains(&decl.name_span.start) {
                continue;
            }
            let name = written(&decl.name);
            let (shown, ty) = valued(self, "const", &decl.name, name);
            if let Some(id) = self.symbol(SymbolKind::Const, &decl.name, name, decl.name_span, None, shown, ty, decl.public) {
                self.index.globals.insert(decl.name.clone(), id);
                if decl.local.is_none() {
                    outlined(self, id);
                }
            }
        }
        for decl in &prog.statics {
            let name = written(&decl.name);
            let (shown, ty) = valued(self, "static", &decl.name, name);
            if let Some(id) = self.symbol(SymbolKind::Static, &decl.name, name, decl.name_span, None, shown, ty, decl.public) {
                self.index.globals.insert(decl.name.clone(), id);
                if decl.local.is_none() {
                    outlined(self, id);
                }
            }
        }
        for decl in &prog.cvars {
            let name = short_name(&decl.name);
            let ty = prog.cvar_types.get(&decl.name).cloned();
            let shown = match &ty {
                Some(ty) => format!("{ty} {name}"),
                None => name.to_string(),
            };
            if let Some(id) = self.symbol(SymbolKind::CVariable, &decl.name, name, decl.name_span, None, shown, ty, decl.public) {
                self.index.symbols[id].c_name = true;
                self.index.globals.insert(decl.name.clone(), id);
                outlined(self, id);
            }
        }
    }

    /// The names after `:` in the head of a type, each placed in its file: those whose text is
    /// written there (`unsafe ISendable` is two words).
    fn said(&self, interfaces: &[(String, Span)]) -> Vec<(String, Span)> {
        interfaces.iter().filter(|(name, span)| self.text(*span) == Some(name.as_str())).map(|(name, span)| (name.clone(), self.in_file(*span).1)).collect()
    }

    /// A span of the whole text as a span of its file.
    fn in_file(&self, span: Span) -> (usize, Span) {
        let file = self.file_of(span.start);
        let start = self.sources.files[file].start;
        (file, Span::new(span.start - start, span.end - start))
    }

    /// The example of each declaration that has one: the test that names it, whose name the
    /// checker noted as a use of the declaration.
    fn examples(&mut self, prog: &Program) {
        for test in prog.tests.iter().filter(|test| !test.example.is_empty()) {
            let (file, last) = self.in_file(test.example[test.example.len() - 1].1);
            let Some(Target::Symbol(id)) = self.index.ref_at(file, last.start).map(|named| &named.target) else { continue };
            let id = *id;
            let Some(text) = self.text(Span::new(test.name_span.end, test.range.end)) else { continue };
            let (Some(open), Some(close)) = (text.find('{'), text.rfind('}')) else { continue };
            self.index.examples.insert(id, example_lines(&text[open + 1..close]));
        }
    }

    fn noted(&mut self, prog: &Program) {
        let recorded = self.decls.recorded();
        self.index.hole_scope = recorded.scope;
        let scope_globals = recorded.scope_globals;
        // The parameters and the variables, each once: a body read twice declares them twice.
        for (span, name, ty) in recorded.locals {
            // The variable `var (q, r) = e` takes apart is named by its parentheses: no program
            // writes it, and the names in it are the variables.
            if self.locals.contains_key(&span.start) || name.starts_with('(') {
                continue;
            }
            // `this` is declared by the head of its method, and the checker notes it at the
            // method's name: it is a parameter with no name of its own written there.
            if name == "this" {
                let (file, at) = self.in_file(span);
                let id = self.index.symbols.len();
                self.index.symbols.push(Symbol { kind: SymbolKind::Parameter, name, full: "this".to_string(), container: None, file, name_span: at, range: at, shown: plain(format!("{ty} this")), ty: Some(ty), doc: String::new(), public: false, origin: self.origin(file), c_name: false, is_static: false, made: Vec::new(), interfaces: Vec::new() });
                self.locals.insert(span.start, id);
                continue;
            }
            let kind = if self.params.contains(&span.start) { SymbolKind::Parameter } else { SymbolKind::Local };
            // `var rest` in a pattern is noted with its `var`: the name is its last word.
            let at = match self.text(span) {
                Some(text) if text != name && text.ends_with(name.as_str()) && text[..text.len() - name.len()].ends_with(char::is_whitespace) => Span::new(span.end - name.len(), span.end),
                _ => span,
            };
            if let Some(id) = self.symbol(kind, &name, &name, at, None, format!("{ty} {name}"), Some(ty), false) {
                self.locals.insert(span.start, id);
            }
        }
        let (items, refs): (Vec<_>, Vec<_>) = recorded.refs.into_iter().partition(|(_, meant)| matches!(meant, Meant::TupleItem { .. }));
        self.tuple_items(items);
        for (span, meant) in refs {
            // What was noted may be wider than the name: `(count)` in parentheses, `var rest` in
            // a pattern. The name is then the one place in it where it stands as a word.
            let name = match &meant {
                Meant::Global(full) => Some(written(full)),
                Meant::Member { name, .. } => Some(name.as_str()),
                Meant::Local(at) => self.locals.get(at).map(|id| self.index.symbols[*id].name.as_str()),
                Meant::Module(_) | Meant::TupleItem { .. } => None,
            };
            let span = match (name, self.text(span)) {
                (Some(name), Some(text)) if text != name && !name.is_empty() => {
                    let word = |c: char| c.is_alphanumeric() || c == '_';
                    let mut places = text.match_indices(name).filter(|(at, _)| !text[..*at].ends_with(word) && !text[at + name.len()..].starts_with(word));
                    match (places.next(), places.next()) {
                        (Some((at, _)), None) => Span::new(span.start + at, span.start + at + name.len()),
                        // A generic struct written with itself, `Stack<Stack<int>>`: the name is
                        // the one before the `<`, and the one inside is noted on its own.
                        (Some((at, _)), Some(_)) if text[at + name.len()..].trim_start().starts_with('<') => Span::new(span.start + at, span.start + at + name.len()),
                        _ => continue,
                    }
                }
                _ => span,
            };
            let Some(text) = self.text(span) else { continue };
            // What is found and has no declaration is the language's own, when the text is its name.
            let of_language = |full: String, name: &str| (text == name).then_some(Target::Language(full));
            let target = match &meant {
                Meant::Global(full) => self.index.globals.get(full).copied().map(Target::Symbol).or_else(|| of_language(full.clone(), written(full))),
                // What the language makes for a struct or an enum of the program (`clone`,
                // `equals`, `fromValue`) is shown with the row of every struct or every enum
                // (choice 2543).
                Meant::Member { owner, name } => self.members.get(&(crate::types::base_name(owner).to_string(), name.clone())).copied().map(Target::Symbol).or_else(|| {
                    let owner = &crate::types::base_name(owner).to_string();
                    let made = match self.index.globals.get(owner).map(|id| &self.index.symbols[*id].kind) {
                        Some(SymbolKind::Struct) if MADE.contains(&name.as_str()) => "struct",
                        Some(SymbolKind::Enum) if MADE.contains(&name.as_str()) => "enum",
                        _ => owner,
                    };
                    of_language(format!("{made}.{name}"), name)
                }),
                Meant::Local(at) => self.locals.get(at).copied().map(Target::Symbol),
                // A module is written by its last names, or by all of them.
                Meant::Module(module) => (!text.is_empty() && (module == text || module.ends_with(&format!(".{text}")) || text.ends_with(&format!(".{}", short_name(module))))).then(|| Target::Module(module.clone())),
                Meant::TupleItem { .. } => None,
            };
            let Some(target) = target else { continue };
            if let Target::Symbol(id) = &target {
                if self.index.symbols[*id].name != text {
                    continue;
                }
            }
            let (file, span) = self.in_file(span);
            self.index.files[file].refs.push(Ref { span, target, declares: false });
        }
        self.index.hole_globals = scope_globals.iter().filter_map(|full| self.index.globals.get(full).copied()).collect();
        // The modules the `use` lines name.
        for file in &prog.files {
            for (module, span) in &file.uses {
                if self.text(*span).is_some_and(|text| !text.is_empty()) {
                    let (file, span) = self.in_file(*span);
                    self.index.files[file].refs.push(Ref { span, target: Target::Module(module.clone()), declares: false });
                }
            }
        }
        for (span, ty) in recorded.types {
            if self.text(span).is_some_and(|text| !text.is_empty()) {
                let (file, span) = self.in_file(span);
                self.index.files[file].types.push((span, ty));
            }
        }
    }

    /// The names of the items of tuples (choice 2775). A tuple type is declared nowhere, and two
    /// written alike are one type: each item of a tuple type with names is a field declared
    /// where its name is first written, and every other place that writes the type, and every
    /// `.name` that reads the item, names that field. A rename then changes the type everywhere
    /// it is written, and the program stays one that checks.
    fn tuple_items(&mut self, notes: Vec<(Span, Meant)>) {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut found: Vec<(Span, String, usize, String, Ty, bool)> = Vec::new();
        for (span, meant) in notes {
            let Meant::TupleItem { tuple, place, name, item, written } = meant else { continue };
            let Some(text) = self.text(span) else { continue };
            // Where the type is written the note spans the name and what is around it.
            let mut places = text.match_indices(name.as_str()).filter(|(at, _)| !text[..*at].ends_with(word) && !text[at + name.len()..].starts_with(word));
            let span = match (places.next(), places.next()) {
                (Some((at, _)), None) => Span::new(span.start + at, span.start + at + name.len()),
                _ => continue,
            };
            found.push((span, tuple, place, name, item, written));
        }
        found.sort_by_key(|(span, ..)| (span.start, span.end));
        found.dedup_by_key(|(span, ..)| (span.start, span.end));
        let mut fields: HashMap<(String, usize), usize> = HashMap::new();
        let mut declared = HashSet::new();
        for (span, tuple, place, name, item, written) in &found {
            if *written && !fields.contains_key(&(tuple.clone(), *place)) {
                if let Some(id) = self.symbol(SymbolKind::Field, &format!("{tuple}.{name}"), name, *span, None, format!("{item} {name}"), Some(item.clone()), false) {
                    fields.insert((tuple.clone(), *place), id);
                    declared.insert(span.start);
                }
            }
        }
        for (span, tuple, place, _, _, written) in &found {
            let Some(id) = fields.get(&(tuple.clone(), *place)).filter(|_| !declared.contains(&span.start)) else { continue };
            let (file, at) = self.in_file(*span);
            self.index.files[file].refs.push(Ref { span: at, target: Target::Symbol(*id), declares: *written });
        }
    }

    /// The names in the order they are written, each place once: of two notes of one place the
    /// later stands, and a name that shares a byte with the one before it is left out.
    fn ordered(&mut self) {
        for file in &mut self.index.files {
            let mut refs: Vec<(usize, Ref)> = std::mem::take(&mut file.refs).into_iter().enumerate().collect();
            refs.sort_by_key(|(order, each)| (each.span.start, each.span.end, std::cmp::Reverse(*order)));
            for (_, each) in refs {
                match file.refs.last() {
                    Some(last) if last.span == each.span => {}
                    Some(last) if each.span.start < last.span.end => {}
                    _ => file.refs.push(each),
                }
            }
            let mut types: Vec<(usize, (Span, Ty))> = std::mem::take(&mut file.types).into_iter().enumerate().collect();
            types.sort_by_key(|(order, (span, _))| (span.start, span.end, std::cmp::Reverse(*order)));
            for (_, each) in types {
                if file.types.last().is_none_or(|last| last.0 != each.0) {
                    file.types.push(each);
                }
            }
            file.outline.sort_by_key(|id| self.index.symbols[*id].name_span.start);
        }
    }
}

impl Index {
    /// Builds the index of a program that was checked with its names noted. `cache`: the folders
    /// of the cache of packages, to tell whose code a file is.
    pub fn build(prog: &Program, decls: &Decls, sources: &Sources, cache: &[PathBuf]) -> Index {
        let index = Index { files: sources.files.iter().map(|_| FileIndex::default()).collect(), ..Index::default() };
        let mut builder = Builder { sources, decls, cache, extents: &prog.extents, index, members: HashMap::new(), locals: HashMap::new(), params: HashSet::new(), declared: HashSet::new() };
        for file in 0..sources.files.len() {
            builder.index.files[file].origin = builder.origin(file);
        }
        for scope in &prog.files {
            let file = builder.file_of(scope.start);
            builder.index.files[file].module = scope.module.clone();
        }
        for file in &mut builder.index.files {
            if file.origin == Origin::Std && file.module.is_empty() {
                file.module = crate::source::STD_MODULE.to_string();
            }
        }
        builder.declarations(prog);
        for test in &prog.tests {
            let (file, name_span) = builder.in_file(test.name_span);
            let (_, range) = builder.in_file(test.range);
            builder.index.files[file].tests.push(Test { name: test.name.clone(), name_span, range });
        }
        builder.noted(prog);
        builder.ordered();
        builder.examples(prog);
        builder.index
    }

    /// The name at a byte of a file: the one the byte is in, or the one that ends there.
    pub fn ref_at(&self, file: usize, at: usize) -> Option<&Ref> {
        let refs = &self.files.get(file)?.refs;
        let next = refs.partition_point(|each| each.span.start <= at);
        refs[..next].last().filter(|each| at <= each.span.end)
    }

    /// The smallest expression a byte of a file is in, with its type.
    pub fn type_at(&self, file: usize, at: usize) -> Option<&(Span, Ty)> {
        self.files.get(file)?.types.iter().filter(|(span, _)| span.start <= at && at < span.end).min_by_key(|(span, _)| span.end - span.start)
    }

    /// The symbol a target is, if it is one.
    pub fn symbol(&self, target: &Target) -> Option<&Symbol> {
        match target {
            Target::Symbol(id) => self.symbols.get(*id),
            Target::Module(_) | Target::Language(_) => None,
        }
    }

    /// The struct, enum or alias a value of this type is of, looked for behind what holds or
    /// lends it: `read List<Point>?` is of `Point`.
    pub fn type_symbol(&self, ty: &Ty) -> Option<usize> {
        match ty {
            Ty::Struct(full) | Ty::Enum(full) | Ty::Distinct(full, _) => self.globals.get(crate::types::base_name(full)).copied(),
            Ty::Ptr(inner) | Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) | Ty::Array(inner, _) | Ty::Vector(inner, _) | Ty::Slice(inner) | Ty::Shared(inner, _) | Ty::Weak(inner, _) | Ty::Locked(inner) | Ty::Task(inner) | Ty::Channel(inner) | Ty::Sender(inner) | Ty::Atomic(inner) | Ty::Raw(inner) | Ty::Read(inner) | Ty::Ref(inner) => self.type_symbol(inner),
            _ => None,
        }
    }

    /// The struct or enum a value of this type is, behind what lends or holds it and nothing
    /// more: a field or a method written after such a value is one of that type. A `List<Point>`
    /// is none: what is written after it is the list's.
    pub fn owner_symbol(&self, ty: &Ty) -> Option<usize> {
        match ty {
            Ty::Struct(full) | Ty::Enum(full) => self.globals.get(crate::types::base_name(full)).copied(),
            Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Locked(inner) | Ty::Raw(inner) | Ty::Read(inner) | Ty::Ref(inner) => self.owner_symbol(inner),
            _ => None,
        }
    }

    /// The alias a symbol's type is written as, when the name of a type stands right before
    /// its own name and is an alias: `NodeRef next`.
    pub fn written_alias(&self, symbol: &Symbol, text: &str) -> Option<usize> {
        let refs = &self.files.get(symbol.file)?.refs;
        let next = refs.partition_point(|each| each.span.start < symbol.name_span.start);
        let before = refs[..next].last()?;
        let between = text.get(before.span.end..symbol.name_span.start)?;
        match &before.target {
            Target::Symbol(id) if !before.declares && between.chars().all(char::is_whitespace) && self.symbols[*id].kind == SymbolKind::Alias => Some(*id),
            _ => None,
        }
    }
}
