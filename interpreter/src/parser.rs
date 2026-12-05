//! Hand-written recursive descent parser.

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::lexer::{lex, lex_all, Part, Tok, Token};
use crate::types::{FloatTy, IntTy, Ty};

/// Words of the language that are read where they stand, not names: `shared T`, `weak T`,
/// `shared checked T`, `shared locked T`, `share x`, `weak x`,
/// `lock x as c { }`, `async int f()`, `await t`, `raw byte p`, `unsafe { }`.
/// `using` is kept: a type alias was written with it once, and the error that meets it names `alias`.
pub(crate) const WORDS: &[&str] = &["shared", "weak", "share", "using", "checked", "locked", "lock", "async", "await", "yield", "raw", "unsafe", "extern", "export", "atomic", "const", "static"];

type Res<T> = Result<T, Diag>;

pub fn parse(src: &str) -> Res<Program> {
    parse_files(src, &[(0, src.len(), String::new(), Default::default())])
}

/// A file of a program: where it lies in the text, its module and how it writes the names of
/// modules.
pub type FileIn = (usize, usize, String, std::sync::Arc<crate::ast::ModuleMap>);

/// Parses the files of a program, each given as where it lies in `src` and the module it
/// belongs to. What a module defines gets its full name here: `Product` in the folder `stock`
/// is `stock.Product`.
pub fn parse_files(src: &str, files: &[FileIn]) -> Res<Program> {
    let (program, mut wrong) = parse_all(src, files);
    match wrong.is_empty() {
        true => Ok(program),
        false => Err(wrong.remove(0)),
    }
}

/// Parses the files of a program as `parse_files` does, and reads each file to its end
/// whatever is wrong in it (choices 2516-2520): the tree of what could be read, and the first
/// mistake of each declaration, and of each method, in the order of the places. A file with
/// no mistake is read as `parse_files` reads it; in one with a mistake, what comes before the
/// first is read the same way, and the first is the one `parse_files` finds.
pub fn parse_all(src: &str, files: &[FileIn]) -> (Program, Vec<Diag>) {
    let mut wrong = Vec::new();
    let mut program = Program::default();
    for (start, end, module, map) in files {
        let range = Span::new(*start, *end);
        let (toks, lex_wrong) = match lex(src, range, false) {
            Ok(toks) => (toks, Vec::new()),
            Err(_) => lex_all(src, range, None),
        };
        let after = lex_wrong.first().map_or(usize::MAX, |first| first.span.start);
        let lex_wrong = lex_wrong.into_iter().map(Some).collect();
        let mut parser = Parser { embed_base: program.embeds.len(), recovering: true, range, after, lex_wrong, ..Parser::new(src, map.clone(), toks) };
        let (structs, enums, funcs, aliases) = (program.structs.len(), program.enums.len(), program.funcs.len(), program.aliases.len());
        let (cvars, blocks, consts, statics) = (program.cvars.len(), program.blocks.len(), program.consts.len(), program.statics.len());
        let interfaces = program.interfaces.len();
        let uses = parser.file(&mut program).unwrap_or_else(|first| {
            parser.wrong.push(first);
            Vec::new()
        });
        wrong.append(&mut parser.wrong);
        program.embeds.append(&mut parser.embeds);
        program.blocks[blocks..].iter_mut().for_each(|(of, _)| *of = module.clone());
        if !module.is_empty() {
            let full = |name: &mut String| *name = format!("{module}.{name}");
            program.structs[structs..].iter_mut().for_each(|decl| full(&mut decl.name));
            program.enums[enums..].iter_mut().for_each(|decl| full(&mut decl.name));
            program.funcs[funcs..].iter_mut().for_each(|func| full(&mut func.name));
            program.aliases[aliases..].iter_mut().for_each(|alias| full(&mut alias.name));
            program.interfaces[interfaces..].iter_mut().for_each(|decl| full(&mut decl.name));
            program.cvars[cvars..].iter_mut().for_each(|var| full(&mut var.name));
            program.consts[consts..].iter_mut().for_each(|decl| full(&mut decl.name));
            for decl in &mut program.statics[statics..] {
                full(&mut decl.name);
                decl.init = static_init(&decl.name);
            }
        }
        program.consts.append(&mut parser.consts_found);
        program.extents.extend(parser.extents.drain(..));
        // A static of a block, and the function that gives its value.
        for (decl, init) in parser.statics_found.drain(..) {
            program.statics.push(decl);
            program.funcs.push(init);
        }
        program.files.push(FileScope { start: *start, end: *end, module: module.clone(), uses, map: map.clone() });
    }
    wrong.sort_by_key(|diag| diag.span.start);
    (program, wrong)
}

/// How deep a program may nest blocks, expressions, the operators of a chain (`a + b + c`),
/// the fields, calls and indexes read one after another, types and patterns.
pub const MAX_NESTING: usize = 1000;

/// What is written between `<` and `>` after the name of a type: the sources of what it borrows,
/// then its type parameters.
type Heads = (Vec<(String, Span)>, Vec<TypeParam>);

struct Parser<'a> {
    src: &'a str,
    /// How the file writes the names of modules: a name with a module in front is kept by the
    /// full name of the module.
    map: std::sync::Arc<crate::ast::ModuleMap>,
    toks: Vec<Token>,
    i: usize,
    /// Off while parsing a condition: there `x {` starts the block, not a struct literal.
    struct_literals: bool,
    /// On while parsing the condition of an `if` or a `while`: `(x = 3)` there is a comparison
    /// written with one `=`.
    condition: bool,
    /// The consts of the blocks being read, as written and by their full names: a block opens
    /// a list and closes it.
    visible: Vec<Vec<(String, String)>>,
    /// The files `embed` names in this file, which come after `embed_base` others.
    embeds: Vec<Embed>,
    embed_base: usize,
    /// Reading the code inside `{ }` of a `$"..."`.
    in_text: bool,
    /// The consts written in blocks, which the program keeps with the others.
    consts_found: Vec<ConstDecl>,
    /// Reading what a const is given: `embed` may be written there.
    in_const: bool,
    /// The statics of the blocks being read, as `visible` holds the consts.
    visible_statics: Vec<Vec<(String, String)>>,
    /// The statics written in blocks, with the functions that give their values.
    statics_found: Vec<(StaticDecl, Func)>,
    /// How deep the tree being read is nested: blocks, expressions, the operators of a chain,
    /// types and patterns. At most `MAX_NESTING`.
    depth: usize,
    /// Reading the signature of a method in an interface: it ends after its parameters, with no
    /// body.
    signature: bool,
    /// The variable whose value is being read (`var n = ...`), for the hints that name it.
    declaring: Option<String>,
    /// The statements a `var (q, r) = e` is read as, after the first one (see `unpack`).
    pending: Vec<Stmt>,
    /// Whether a tuple type with names of its items was read (see `Program::labeled`).
    labeled: bool,
    /// What each token is to `sg fmt`, kept only when it asks (`roles`): empty otherwise, and
    /// then nothing is written to it.
    roles: Vec<Role>,
    /// The names declared in the file and what each names, kept with `roles` for the naming rule
    /// `sg fmt` checks (2471).
    names: Vec<(Span, Named)>,
    /// Where each declaration is written, by where its name starts (`Program::extents`).
    extents: Vec<(usize, Span)>,
    /// Reading the file to its end whatever is wrong in it (`parse_all`): a line that is wrong
    /// is told and passed over (choice 2517).
    recovering: bool,
    /// How many readings are under way whose mistake is not one of the program, as it is
    /// read again another way: nothing is told or passed over inside them.
    trying: usize,
    /// The first mistake of each declaration and method read so far (choice 2519).
    wrong: Vec<Diag>,
    /// The declaration or method being read has told its mistake.
    told: bool,
    /// The token the declaration or method being read starts at.
    unit_from: usize,
    /// A method told its mistake as it gave it back to the struct or enum it is in.
    told_by_method: bool,
    /// The type parameters of the struct or union whose body is being read, with what its
    /// `where` asks.
    owner_generics: Vec<TypeParam>,
    /// The `where` being read is that of a type, after its head: the word the type is declared
    /// with, `struct` or `union`.
    where_of_type: Option<&'static str>,
    /// Where the first mistake of the file is: after it a line written further left than the
    /// lines of its list closes the list, and a line no further right than the one that
    /// opened a bracket closes the bracket (choices 2517-2518). Before it the file is read as
    /// one with no mistake.
    after: usize,
    /// The text of the file, read again when a mistake comes before `after`.
    range: Span,
    /// What the lexer could not read, by the number of each `Tok::Broken`, until it is told.
    lex_wrong: Vec<Option<Diag>>,
}

/// What reading a line sets and gives back when it ends, taken before a line that may be
/// wrong and put back after it.
struct Kept {
    depth: usize,
    visible: usize,
    visible_statics: usize,
    struct_literals: bool,
    condition: bool,
    in_text: bool,
    in_const: bool,
    declaring: Option<String>,
}

/// What a token is, beside its kind, for `sg fmt`: the signs of a type (`List<int>`, `int?`,
/// `byte*`), whose spacing is not that of an operator, and the `:` after the name of a loop.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Role {
    #[default]
    Plain,
    Type,
    Label,
    /// `from` and `where` after the parameters of a function: a word of the head, which a space
    /// stands in front of.
    Clause,
}

/// What a declared name names, for the naming rule `sg fmt` checks (2470-2471).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Named {
    Function,
    Method,
    Parameter,
    Variable,
    Field,
    Struct,
    Union,
    Enum,
    Variant,
    Alias,
    Distinct,
    Const,
    Static,
    TypeParameter,
    Interface,
}

impl Named {
    /// Whether the name starts with a capital letter (PascalCase) or not (camelCase).
    pub fn pascal(self) -> bool {
        matches!(self, Named::Struct | Named::Union | Named::Enum | Named::Variant | Named::Alias | Named::Distinct | Named::Const | Named::Static | Named::TypeParameter | Named::Interface)
    }

    pub fn word(self) -> &'static str {
        match self {
            Named::Function => "function",
            Named::Method => "method",
            Named::Parameter => "parameter",
            Named::Variable => "variable",
            Named::Field => "field",
            Named::Struct => "struct",
            Named::Union => "union",
            Named::Enum => "enum",
            Named::Variant => "variant",
            Named::Alias => "alias",
            Named::Distinct => "distinct type",
            Named::Const => "const",
            Named::Static => "static",
            Named::TypeParameter => "type parameter",
            Named::Interface => "interface",
        }
    }
}

/// The mistake a file of one text has, read as it was read before choice 2516: by the lexer
/// over the whole file first, then by the parser up to its first mistake. `parse_all` is held
/// to it (`tests/recover.rs`).
pub fn first_mistake(src: &str) -> Option<Diag> {
    let toks = match lex(src, Span::new(0, src.len()), false) {
        Ok(toks) => toks,
        Err(wrong) => return Some(wrong),
    };
    let mut program = parse_all(src, &[]).0;
    Parser::new(src, Default::default(), toks).file(&mut program).err()
}

/// What `roles` gives: the tokens, the role of each, and the names declared.
pub struct Marked {
    pub toks: Vec<Token>,
    pub roles: Vec<Role>,
    pub names: Vec<(Span, Named)>,
}

/// The tokens of one file and the role of each, for `sg fmt`, with the names the file declares
/// but for those of `extern` blocks and of exported functions, which C gives (2473): the file
/// must parse.
pub fn roles(src: &str) -> Res<Marked> {
    let toks = lex(src, Span::new(0, src.len()), false)?;
    let roles = vec![Role::Plain; toks.len()];
    let mut parser = Parser { roles, ..Parser::new(src, Default::default(), toks) };
    let mut program = Program::default();
    parser.file(&mut program)?;
    Ok(Marked { toks: parser.toks, roles: parser.roles, names: parser.names })
}

impl<'a> Parser<'a> {
    /// A parser at the first of the tokens of a file, with nothing read yet: the embeds counted
    /// from zero, outside a text, at no depth, and keeping nothing for `sg fmt`.
    fn new(src: &'a str, map: std::sync::Arc<crate::ast::ModuleMap>, toks: Vec<Token>) -> Self {
        Parser { src, map, toks, i: 0, struct_literals: true, condition: false, visible: Vec::new(), embed_base: 0, embeds: Vec::new(), in_text: false, consts_found: Vec::new(), in_const: false, visible_statics: Vec::new(), statics_found: Vec::new(), depth: 0, signature: false, declaring: None, pending: Vec::new(), labeled: false, roles: Vec::new(), names: Vec::new(), extents: Vec::new(), recovering: false, trying: 0, wrong: Vec::new(), told: false, unit_from: 0, told_by_method: false, owner_generics: Vec::new(), where_of_type: None, after: usize::MAX, range: Span::new(0, 0), lex_wrong: Vec::new() }
    }

    /// A mistake is told and passed over, not given back: the file is read for all its
    /// mistakes, and not in a reading that is tried.
    fn catching(&self) -> bool {
        self.recovering && self.trying == 0
    }

    /// Reads `read` as a try, whose mistake is not told: what comes of it decides how the text
    /// is read.
    fn trial<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        self.trying += 1;
        let found = read(self);
        self.trying -= 1;
        found
    }

    /// Tells a mistake, if it is the first of its declaration or method. A mistake before
    /// `after` is the first of the file: the tokens after it are made again by the rules of a
    /// file with a mistake. Text the lexer could not read, met on the way to the mistake, is
    /// what is told.
    fn record(&mut self, wrong: Diag) {
        let here = self.span().start;
        if here < self.after {
            self.after = here;
            let (toks, lex_wrong) = lex_all(self.src, self.range, Some(here));
            debug_assert!(toks.len() > self.i && toks[..=self.i].iter().zip(&self.toks).all(|(new, old)| new.span == old.span && new.tok == old.tok || matches!(new.tok, Tok::Broken(_))));
            self.toks = toks;
            self.lex_wrong = lex_wrong.into_iter().map(Some).collect();
        }
        if std::mem::replace(&mut self.told, true) {
            return;
        }
        let end = self.i.min(self.toks.len() - 1);
        let lexed = self.toks[self.unit_from.min(end)..=end].iter().find_map(|token| match token.tok {
            Tok::Broken(at) => Some(at),
            _ => None,
        });
        let lexed = lexed.and_then(|at| self.lex_wrong.get_mut(at)?.take());
        self.wrong.push(lexed.unwrap_or(wrong));
    }

    fn kept(&self) -> Kept {
        Kept {
            depth: self.depth,
            visible: self.visible.len(),
            visible_statics: self.visible_statics.len(),
            struct_literals: self.struct_literals,
            condition: self.condition,
            in_text: self.in_text,
            in_const: self.in_const,
            declaring: self.declaring.clone(),
        }
    }

    fn put_back(&mut self, kept: Kept) {
        self.depth = kept.depth;
        self.visible.truncate(kept.visible);
        self.visible_statics.truncate(kept.visible_statics);
        self.struct_literals = kept.struct_literals;
        self.condition = kept.condition;
        self.in_text = kept.in_text;
        self.in_const = kept.in_const;
        self.declaring = kept.declaring;
    }

    /// How far right the token at `at` stands, when it is the first of its line: the spaces
    /// and tabs before it.
    fn line_column(&self, at: usize) -> Option<usize> {
        let bytes = self.src.as_bytes();
        let mut i = at;
        while i > self.range.start && matches!(bytes[i - 1], b' ' | b'\t') {
            i -= 1;
        }
        (i == self.range.start || bytes[i - 1] == b'\n').then_some(at - i)
    }

    /// How far right the line the byte `at` is in starts.
    fn indent_at(&self, at: usize) -> usize {
        let bytes = self.src.as_bytes();
        let start = bytes[self.range.start..at].iter().rposition(|&c| c == b'\n').map_or(self.range.start, |line| self.range.start + line + 1);
        bytes[start..].iter().take_while(|&&c| c == b' ' || c == b'\t').count()
    }

    /// How far right the line that opens a list with the `{` at `at` counts as: where it starts,
    /// but for a `where` on a line of its own, written further in than the head of its function,
    /// whose body is no further left than that line and still inside (as `lexer::punct` takes it).
    fn indent_of_opener(&self, at: usize) -> usize {
        let indent = self.indent_at(at);
        let bytes = self.src.as_bytes();
        let start = bytes[self.range.start..at].iter().rposition(|&c| c == b'\n').map_or(self.range.start, |line| self.range.start + line + 1);
        match indent > 0 && bytes[start + indent..].starts_with(b"where ") {
            true => indent - 1,
            false => indent,
        }
    }

    /// Passes over the rest of a line that was wrong, which started at the token `at`, and the
    /// lines written further right than it (choice 2517): what is read next is the first line
    /// after it written no further right, but for a `{`, `}`, `)` or `]` as far right, which
    /// opens or closes what the wrong line opened, and a line that starts with `.`, which goes
    /// on with it.
    fn pass_line(&mut self, at: usize) {
        let start = self.toks[at].span.start;
        let column = self.indent_at(start);
        if self.i == at {
            self.bump();
        }
        while *self.peek() != Tok::Eof {
            let token = &self.toks[self.i];
            if token.span.start > start && !matches!(token.tok, Tok::Newline | Tok::Dot | Tok::DotDot) {
                if let Some(here) = self.line_column(token.span.start) {
                    let closes = matches!(token.tok, Tok::LBrace | Tok::RBrace | Tok::RParen | Tok::RBracket) && here == column;
                    if here <= column && !closes {
                        break;
                    }
                }
            }
            self.bump();
        }
    }

    /// Reads the lines of a list that `open` opened and `}` closes: the statements of a block,
    /// the members of a struct or of an enum, each with the end of its line. Gives whether
    /// `}` closed the list, which is then passed. In a file read for all its mistakes, a line
    /// that is wrong is told and passed over (`pass_line`), and a list that is not closed ends,
    /// after the first mistake, at the first line written further left than its own lines,
    /// and at the end of the file.
    fn lines(&mut self, open: Span, mut line: impl FnMut(&mut Self) -> Res<()>) -> Res<bool> {
        self.skip_newlines();
        let mut first: Option<usize> = None;
        loop {
            match self.peek() {
                Tok::RBrace => {
                    self.bump();
                    return Ok(true);
                }
                Tok::Eof => {
                    let wrong = self.unexpected("`}`");
                    if !self.catching() {
                        return Err(wrong);
                    }
                    self.record(wrong);
                    return Ok(false);
                }
                _ => {}
            }
            if self.catching() && self.span().start > self.after {
                if let Some(column) = self.line_column(self.span().start) {
                    let own = match first {
                        Some(first) => self.indent_at(self.toks[first].span.start),
                        None => self.indent_of_opener(open.start) + 1,
                    };
                    if column < own {
                        self.record(Diag::error(open, "this `{` is not closed").hint("close it with `}`, on a line of its own as far right as the line that opens it"));
                        return Ok(false);
                    }
                }
            }
            let at = self.i;
            first.get_or_insert(at);
            let kept = self.catching().then(|| self.kept());
            match line(self) {
                Ok(()) => {}
                Err(wrong) => {
                    let Some(kept) = kept.filter(|_| self.catching()) else { return Err(wrong) };
                    if !std::mem::take(&mut self.told_by_method) {
                        self.record(wrong);
                    }
                    self.put_back(kept);
                    // A line written further left than the first line of the list, which went
                    // wrong as a line of it: the list was not closed, and the line is read again
                    // after it, where it belongs.
                    let first = first.filter(|&first| first != at).map(|first| self.indent_at(self.toks[first].span.start));
                    if first.is_some_and(|own| self.line_column(self.toks[at].span.start).is_some_and(|column| column < own)) {
                        self.i = at;
                        return Ok(false);
                    }
                    self.pass_line(at);
                    self.skip_newlines();
                }
            }
        }
    }

    /// Reads one level deeper; the level is given back however the reading ends.
    fn nest<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let before = self.depth;
        let found = self.deeper().and_then(|()| read(self));
        self.depth = before;
        found
    }

    /// Reads what nests the tree by its own count (`deeper`), and gives the level back.
    fn keep<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let before = self.depth;
        let found = read(self);
        self.depth = before;
        found
    }

    /// One level deeper, at most `MAX_NESTING`: the checker, the interpreter and the back end
    /// walk the tree by recursion, and a tree without a bound would overflow their stack.
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        match self.depth > MAX_NESTING {
            true => Err(Diag::error(self.span(), format!("this is nested more than {MAX_NESTING} deep"))
                .hint("give a part a name of its own (`var part = ...`) or a function of its own")),
            false => Ok(()),
        }
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.i].span
    }

    fn prev_end(&self) -> usize {
        if self.i == 0 {
            0
        } else {
            self.toks[self.i - 1].span.end
        }
    }

    fn bump(&mut self) -> Token {
        let token = self.toks[self.i].clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        token
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == tok {
            self.bump();
            true
        } else {
            false
        }
    }

    /// The name at `span` is declared, as `named`: kept only for `sg fmt`.
    fn declares(&mut self, span: Span, named: Named) {
        if !self.roles.is_empty() {
            self.names.push((span, named));
        }
    }

    /// The declaration whose name starts at `name` was written from `start` to here.
    fn extent(&mut self, name: Span, start: usize) {
        self.extents.push((name.start, Span::new(start, self.prev_end())));
    }

    /// The tokens from `from` to the one before the next are `role` to `sg fmt`.
    fn mark(&mut self, from: usize, role: Role) {
        let to = self.i.min(self.roles.len());
        for at in from..to {
            self.roles[at] = role;
        }
    }

    fn skip_newlines(&mut self) {
        while *self.peek() == Tok::Newline {
            self.bump();
        }
    }

    fn unexpected(&self, wanted: &str) -> Diag {
        let diag = Diag::error(self.span(), format!("expected {wanted}, found {}", self.peek().describe()));
        let span = self.span();
        // Words of other languages between two conditions, where a value has just ended.
        let joins = self.after_value() && !wanted.contains("name");
        match self.peek() {
            Tok::Or if joins => {
                return diag
                    .note("`or` joins patterns, after `is` and in an arm of a `match`; two conditions are joined with `||`")
                    .hint(format!("`{}`", self.line_with(span.start, span.end, "||"))).fix(span, "||");
            }
            Tok::Ident(word) if joins && word == "and" => {
                return diag
                    .note("two conditions are joined with `&&`")
                    .hint(format!("`{}`", self.line_with(span.start, span.end, "&&"))).fix(span, "&&");
            }
            // `readonly int limit = 3` in a function.
            Tok::Readonly if wanted == "an expression" => {
                return diag
                    .note("`readonly` is written on a field of a struct; a value that does not change is a `const`, or a variable that is not assigned again")
                    .hint(format!("`{}`", self.line_with(span.start, span.end, "const"))).fix(span, "const");
            }
            // `if 2 in xs {`, `print(2 in xs)`: `in` belongs to the head of a `for` (#24).
            Tok::In if self.after_value() => {
                let simple = |at: usize| matches!(self.toks.get(at).map(|token| &token.tok), Some(Tok::Ident(_) | Tok::Int(_) | Tok::Str(_) | Tok::Char(_)));
                let next = self.toks.get(self.i + 2).map(|token| &token.tok);
                let diag = diag.note("`in` is written only at the head of a `for`");
                return match simple(self.i - 1) && matches!(self.toks.get(self.i + 1).map(|token| &token.tok), Some(Tok::Ident(_))) && !matches!(next, Some(Tok::Dot | Tok::LParen | Tok::LBracket)) {
                    true => {
                        let (value, list) = (self.toks[self.i - 1].span, self.toks[self.i + 1].span);
                        let written = format!("{}.contains({})", &self.src[list.start..list.end], &self.src[value.start..value.end]);
                        diag.hint(format!("whether a collection holds a value: `{written}`")).fix(value.to(list), written)
                    }
                    false => diag.hint("whether a collection holds a value: `list.contains(value)`"),
                };
            }
            Tok::Ident(word) if joins && word == "when" => {
                return diag
                    .note("`when` is the condition of an arm of a `match`; after `is`, a condition is joined with `&&`")
                    .hint(format!("`{}`", self.line_with(span.start, span.end, "&&"))).fix(span, "&&");
            }
            _ => {}
        }
        // `if not ready`: `not` is a word only after `is`, so here it was read as a name.
        if self.i >= 1 && matches!(&self.toks[self.i - 1].tok, Tok::Ident(word) if word == "not")
            && (self.i < 2 || self.toks[self.i - 2].tok != Tok::Is)
            && self.starts_value()
        {
            let not = self.toks[self.i - 1].span;
            let found = &self.src[span.start..span.end];
            if wanted == "`=>`" {
                return diag
                    .note("`not` is written only right after `is`, as in `is not null`; a pattern of a `match` has no `not`")
                    .hint(format!("an arm for `{found}` first, then one for the rest: `{found} => ...` and `_ => ...`"));
            }
            return diag
                .note("`not` is written only right after `is`, as in `is not null`; a condition is turned around with `!`")
                .hint(format!("`{}`", self.line_with(not.start, span.start, "!")))
                .fix(Span::new(not.start, span.start), "!");
        }
        match self.peek() {
            // `interface` starts an interface at the top level of a file (choice 2904).
            Tok::Ident(name) if name == "interface" => diag.note("`interface` is a word of the language, not a name: it starts an interface at the top level of a file, `interface IShape { ... }`"),
            Tok::Ident(name) if WORDS.contains(&name.as_str()) => {
                diag.note(format!("`{name}` is a word of the language, not a name"))
            }
            // `var r = 0..5`, `print(0..5)`: a range is not a value.
            Tok::DotDot => diag.note("a range is not a value: it is written at the head of a `for` (`for i in 0..5`) or between the brackets of an index (`xs[1..3]`)"),
            // `void read(...)`: a word that has a token of its own, where a name was wanted.
            word if word.is_word() && wanted.ends_with("name") => {
                diag.note(format!("{} is a word of the language, not a name", word.describe()))
            }
            _ => diag,
        }
    }

    /// No expression starts at the next token. `x++` and `++x` are written `x += 1`, and a
    /// fractional number has digits before its point: `.5` is `0.5`.
    fn no_expression(&self) -> Diag {
        let diag = self.unexpected("an expression");
        // `var word = if n > 2 { "many" } else { "few" }` (#24).
        if *self.peek() == Tok::If {
            let hint = self.if_as_value().unwrap_or_else(|| "`condition ? a : b`".to_string());
            return diag.note("`if` is a statement, not a value").hint(format!("a value picked by a condition is written with `?:`: {hint}"));
        }
        let span = self.span();
        let bytes = self.src.as_bytes();
        let name_at = |range: std::ops::Range<usize>| {
            let text = &self.src[range];
            Some(text).filter(|text| !text.is_empty() && text.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.'))
        };
        // `x++` stops at its second `+`, `x--` at what follows it (the second `-` is a sign).
        let before = match self.peek() {
            Tok::Plus if self.src[..span.start].ends_with('+') => &self.src[..span.start + 1],
            _ => self.src[..span.start].trim_end(),
        };
        if let Some(sign) = ["++", "--"].into_iter().find(|sign| before.ends_with(sign)) {
            let end = before.len() - 2;
            let start = self.src[..end].rfind(['\n', ' ', '\t', '(', '{', ';']).map_or(0, |at| at + 1);
            if let Some(name) = name_at(start..end) {
                let written = format!("{name} {}= 1", &sign[..1]);
                return diag.hint(format!("there is no `{sign}`: `{written}`")).fix(Span::new(start, before.len()), written);
            }
        }
        match self.peek() {
            Tok::Plus | Tok::Minus => {
                let sign = bytes[span.start];
                // `++x`
                if bytes.get(span.end) == Some(&sign) {
                    let end = self.src[span.end + 1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).map_or(self.src.len(), |at| span.end + 1 + at);
                    if let Some(name) = name_at(span.end + 1..end) {
                        let written = format!("{name} {}= 1", sign as char);
                        return diag.hint(format!("there is no `{0}{0}`: `{written}`", sign as char)).fix(Span::new(span.start, end), written);
                    }
                }
                diag
            }
            Tok::Dot if bytes.get(span.end).is_some_and(u8::is_ascii_digit) => {
                let end = self.src[span.end..].find(|c: char| !(c.is_ascii_digit() || c == '_')).map_or(self.src.len(), |at| span.end + at);
                diag.hint(format!("a fractional number has a digit before its point: `0.{}`", &self.src[span.end..end])).fix(Span::new(span.start, span.start), "0")
            }
            _ => diag,
        }
    }

    /// Whether the token before the next one ends a value: a name, a literal, `)` or `]`.
    fn after_value(&self) -> bool {
        self.i >= 1
            && match &self.toks[self.i - 1].tok {
                Tok::Ident(name) => !WORDS.contains(&name.as_str()),
                Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Interp(_) | Tok::Char(_) => true,
                Tok::True | Tok::False | Tok::Null | Tok::RParen | Tok::RBracket => true,
                _ => false,
            }
    }

    /// Whether the next token can start a value.
    fn starts_value(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Interp(_) | Tok::Char(_) | Tok::True | Tok::False | Tok::LParen | Tok::Bang
        )
    }

    /// The line the next token is on, without its indent and a `{` at its end, with the text
    /// from `from` to `to` written `with` instead: what a hint shows of the user's own line.
    fn line_with(&self, from: usize, to: usize, with: &str) -> String {
        let start = self.src[..from].rfind('\n').map_or(0, |at| at + 1);
        let end = self.src[to..].find('\n').map_or(self.src.len(), |at| to + at);
        let before = self.src[start..from].trim_start();
        let after = self.src[to..end].trim_end();
        let after = after.strip_suffix('{').unwrap_or(after).trim_end();
        let (before, after) = match with {
            "!" => (before.to_string(), after.trim_start().to_string()),
            _ => {
                let (before, after) = (before.trim_end(), after.trim_start());
                let before = if before.is_empty() { String::new() } else { format!("{before} ") };
                let after = if after.is_empty() { String::new() } else { format!(" {after}") };
                (before, after)
            }
        };
        format!("{before}{with}{after}")
    }

    /// Whether the next token is the word `word` (one of `WORDS`).
    fn at_word(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Ident(name) if name == word)
    }

    /// Whether a type alias starts here: `alias Name = T`. `alias` is a word only at the top of
    /// a file, in front of a name that no `(` follows; elsewhere it is a name like any other, and
    /// `alias f() { }` is a function that gives an `alias`.
    fn at_alias(&self) -> bool {
        self.at_word("alias") && matches!(self.peek_at(1), Tok::Ident(_)) && *self.peek_at(2) != Tok::LParen
    }

    /// Whether a distinct type starts here: `distinct UserId = long` (choice 2705). `distinct` is
    /// a word where `alias` is one, and a name everywhere else.
    fn at_distinct(&self) -> bool {
        self.at_word("distinct") && matches!(self.peek_at(1), Tok::Ident(_)) && *self.peek_at(2) != Tok::LParen
    }

    /// Whether a `flags enum` starts here (choice 2715). `flags` is a word only in front of
    /// `enum`, as `packed` is one in front of `struct`, and a name everywhere else.
    fn at_flags(&self) -> bool {
        self.at_word("flags") && *self.peek_at(1) == Tok::Enum
    }

    /// `test` is a word only in front of the name of a test, `test "name"`, or of the
    /// declaration a test is the example of, `test half {` or `test Path.join {` (choice 2802).
    fn at_test(&self) -> bool {
        if !self.at_word("test") {
            return false;
        }
        match self.peek_at(1) {
            Tok::Str(_) => true,
            Tok::Ident(_) => {
                let mut ahead = 2;
                while *self.peek_at(ahead) == Tok::Dot && matches!(self.peek_at(ahead + 1), Tok::Ident(_)) {
                    ahead += 2;
                }
                *self.peek_at(ahead) == Tok::LBrace
            }
            _ => false,
        }
    }

    /// Whether the body of the type whose first word is `at` tokens ahead holds variants: a
    /// line that is a name alone or a name and `(` (choice 2735). A union of variants knows which
    /// one it holds, and a union of fields (`uint value`) is laid out as C lays it out.
    fn variant_body(&self, at: usize) -> bool {
        let mut n = at;
        loop {
            match self.peek_at(n) {
                Tok::LBrace => break,
                Tok::Eof | Tok::RBrace => return false,
                _ => n += 1,
            }
        }
        let mut depth = 0usize;
        let mut line_start = true;
        loop {
            n += 1;
            match self.peek_at(n) {
                Tok::Eof => return false,
                Tok::LBrace => depth += 1,
                Tok::RBrace if depth == 0 => return false,
                Tok::RBrace => depth -= 1,
                Tok::Newline => {
                    line_start = true;
                    continue;
                }
                Tok::Ident(_) if line_start && depth == 0 => {
                    if matches!(self.peek_at(n + 1), Tok::Assign | Tok::Newline | Tok::RBrace | Tok::Comma | Tok::Eof) {
                        return true;
                    }
                    // `Circle(int radius)` ends its line; `align(32) byte tag` is a field.
                    if *self.peek_at(n + 1) == Tok::LParen {
                        let mut inner = 0usize;
                        let mut k = n + 1;
                        loop {
                            match self.peek_at(k) {
                                Tok::LParen => inner += 1,
                                Tok::RParen if inner == 1 => break,
                                Tok::RParen => inner -= 1,
                                Tok::Eof => return false,
                                _ => {}
                            }
                            k += 1;
                        }
                        if matches!(self.peek_at(k + 1), Tok::Newline | Tok::RBrace | Tok::Comma | Tok::Eof) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
            line_start = false;
        }
    }

    /// Whether a union of variants starts here: `union Shape { Circle(int radius)` / `Empty }`
    /// (choice 2732). It is read as an enum is.
    fn at_tagged_union(&self) -> bool {
        self.at_word("union") && matches!(self.peek_at(1), Tok::Ident(_)) && self.variant_body(0)
    }

    fn expect(&mut self, tok: Tok, wanted: &str) -> Res<Span> {
        if *self.peek() == tok {
            Ok(self.bump().span)
        } else {
            Err(self.unexpected(wanted))
        }
    }

    fn ident(&mut self, wanted: &str) -> Res<(String, Span)> {
        match self.peek() {
            Tok::Ident(name) if name != "interface" && !WORDS.contains(&name.as_str()) => {
                let name = name.clone();
                Ok((name, self.bump().span))
            }
            _ => Err(self.unexpected(wanted)),
        }
    }

    /// `[read | ref] [shared | weak [checked | locked]] Name [<Type, ...>] { * | ? }`
    fn type_expr(&mut self) -> Res<TypeExpr> {
        self.nest(|parser| parser.type_expr_in())
    }

    fn type_expr_in(&mut self) -> Res<TypeExpr> {
        let first = self.i;
        let start = self.span();
        let mode = match self.peek() {
            Tok::Read => Some(Mode::Read),
            Tok::Ref => Some(Mode::Ref),
            _ => None,
        };
        if mode.is_some() {
            self.bump();
        }
        let holder = if self.at_word("shared") {
            Some(Holder::Shared)
        } else if self.at_word("weak") {
            Some(Holder::Weak)
        } else {
            None
        };
        let mut checked = false;
        let mut locked = false;
        if holder.is_some() {
            self.bump();
            checked = self.at_word("checked");
            locked = self.at_word("locked");
            if checked || locked {
                self.bump();
            }
            if self.at_word("checked") || self.at_word("locked") {
                return Err(Diag::error(self.span(), "a value with several owners is `checked` or `locked`, not both")
                    .note("`checked` lets one task change it, each access checked; `locked` lets several tasks change it, inside a `lock` block"));
            }
            if self.at_word("shared") || self.at_word("weak") {
                return Err(Diag::error(self.span(), "`shared` and `weak` are written once, in front of the type they hold"));
            }
        } else if self.at_word("checked") {
            return Err(Diag::error(self.span(), "`checked` is written after `shared` or `weak`: it is what makes a value with several owners changeable")
                .hint("`shared checked T` for an owner, `weak checked T` for a look at one"));
        } else if self.at_word("locked") {
            return Err(Diag::error(self.span(), "`locked` is written after `shared` or `weak`: several tasks own the value it holds")
                .hint("`shared locked T` for an owner, `weak locked T` for a look at one"));
        }
        // `raw byte`, `raw raw byte`: an address of what follows. `atomic` may come before the
        // `raw`s (`atomic raw Node`, an atomic pointer) or after them (`raw atomic int`).
        let mut raw = 0u8;
        let mut atomic = None;
        loop {
            if self.at_word("atomic") {
                if atomic.is_some() {
                    return Err(Diag::error(self.span(), "`atomic` is written once"));
                }
                atomic = Some(raw);
                self.bump();
                continue;
            }
            if !self.at_word("raw") {
                break;
            }
            self.bump();
            raw = raw.saturating_add(1);
            if self.at_word("shared") || self.at_word("weak") || self.at_word("checked") || self.at_word("locked") {
                return Err(Diag::error(self.span(), "a raw pointer points at plain data, which has one owner and no count")
                    .note("`raw` is written right before the type it points at: `raw byte`, `shared raw byte`"));
            }
        }
        // `vector byte[16]`: a word only here, right before the name of a type (2413).
        let vector = self.at_word("vector") && matches!(self.peek_at(1), Tok::Ident(_));
        if vector {
            self.bump();
        }
        let mut args = Vec::new();
        let name = if *self.peek() == Tok::LParen {
            let labels = self.tuple_type(&mut args)?;
            format!("({})", labels.join(", "))
        } else {
            let (mut name, _) = self.ident("a type name")?;
            // `billing.Line`: the module is written in front.
            while *self.peek() == Tok::Dot && matches!(self.peek_at(1), Tok::Ident(_)) {
                self.bump();
                name = format!("{name}.{}", self.ident("a type name")?.0);
            }
            self.map.full_name(&name)
        };
        if !is_tuple(&name) && self.eat(&Tok::Lt) {
            loop {
                args.push(self.type_expr()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::Gt, "`>`")?;
        }
        let mut suffixes = Vec::new();
        loop {
            match self.peek() {
                Tok::Star => suffixes.push(Suffix::Pointer),
                Tok::Question => suffixes.push(Suffix::Nullable),
                // `int?? count`: the lexer reads `??` as one sign.
                Tok::QuestionQuestion => {
                    let written = format!("{}?", &self.src[start.start..self.prev_end()]);
                    return Err(Diag::error(self.span(), "`??` is not a type: a value is either there or `null`")
                        .hint(format!("one `?`: `{written}`"))
                        .fix(self.span(), "?"));
                }
                // `int[8]` is an array, `byte[]` a slice.
                Tok::LBracket => {
                    self.bump();
                    let start_of_count = self.i;
                    match *self.peek() {
                        Tok::RBracket => suffixes.push(Suffix::Slice),
                        Tok::Int(length) => {
                            let Ok(length) = usize::try_from(length) else {
                                return Err(Diag::error(self.span(), "an array cannot have that many items"));
                            };
                            suffixes.push(Suffix::Array(length));
                            self.bump();
                            if *self.peek() != Tok::RBracket {
                                return Err(self.count_not_written(start_of_count));
                            }
                        }
                        // `byte[BlockSize]`: the count an integer const holds. A const of a block
                        // is named by its full name, which only the parser knows.
                        Tok::Ident(ref written) if !WORDS.contains(&written.as_str()) => {
                            let mut name = written.clone();
                            let at = self.bump().span;
                            while *self.peek() == Tok::Dot && matches!(self.peek_at(1), Tok::Ident(_)) {
                                self.bump();
                                name = format!("{name}.{}", self.ident("the name of a const")?.0);
                            }
                            let full = self.local_const(&name).unwrap_or_else(|| self.map.full_name(&name));
                            suffixes.push(Suffix::Named(full, Span::new(at.start, self.prev_end())));
                            if *self.peek() != Tok::RBracket {
                                return Err(self.count_not_written(start_of_count));
                            }
                        }
                        _ => {
                            return Err(self
                                .unexpected("the number of items or `]`")
                                .note("the length of an array is a number or an integer `const` written in its type: `int[8]`, `byte[BlockSize]`; a slice is written `read int[]`"))
                        }
                    }
                }
                _ => break,
            }
            self.bump();
        }
        // `int[3][4]` is three items, each an `int[4]`, as in C (2391): the counts are written
        // outermost first, and the suffixes are kept innermost first, the order a type is built.
        let mut at = 0;
        while at < suffixes.len() {
            let run = suffixes[at..].iter().take_while(|suffix| matches!(suffix, Suffix::Array(_) | Suffix::Named(..) | Suffix::Slice)).count();
            suffixes[at..at + run].reverse();
            at += run.max(1);
        }
        self.mark(first, Role::Type);
        Ok(TypeExpr { mode, holder, checked, locked, atomic, raw, vector, name, args, suffixes, span: Span::new(start.start, self.prev_end()) })
    }

    /// `(int, string)`, `(int quotient, int remainder)`: the types of the items of a tuple, two
    /// or more, each with a name or none with one (choices 2742, 2755).
    /// `(int, string)`, `(int quotient, int remainder)`: the items go into `args`, and the names
    /// of the items, if they have them, are given back.
    fn tuple_type(&mut self, args: &mut Vec<TypeExpr>) -> Res<Vec<String>> {
        let mut labels: Vec<(String, Span)> = Vec::new();
        let open = self.bump().span;
        if *self.peek() == Tok::RParen {
            return Err(Diag::error(Span::new(open.start, self.span().end), "`()` is not a type: a tuple has two items or more")
                .hint("a function that gives nothing returns `void`"));
        }
        let mut unnamed = None;
        loop {
            self.skip_newlines();
            let item = self.type_expr()?;
            if let Tok::Ident(_) = self.peek() {
                let (label, at) = self.ident("the name of an item")?;
                if let Some((_, first)) = labels.iter().find(|(other, _)| *other == label) {
                    return Err(Diag::error(at, format!("two items of the tuple are named `{label}`")).related(*first, "the first"));
                }
                // An item's name is written as a field's is (choice 2755).
                self.declares(at, Named::Field);
                labels.push((label, at));
                self.labeled = true;
            } else {
                unnamed.get_or_insert(item.span);
            }
            args.push(item);
            self.skip_newlines();
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.skip_newlines();
        self.expect(Tok::RParen, "`,` or `)`")?;
        if args.len() == 1 {
            let written = &self.src[args[0].span.start..args[0].span.end];
            return Err(Diag::error(Span::new(open.start, self.prev_end()), "a tuple has two items or more")
                .hint(format!("one value is written without parentheses: `{written}`"))
                .fix(Span::new(open.start, self.prev_end()), written.to_string()));
        }
        if let (Some(at), false) = (unnamed, labels.is_empty()) {
            return Err(Diag::error(at, "this item has no name, and others of the tuple have one")
                .note("either every item of a tuple has a name, or none has: `(int quotient, int remainder)`, `(int, int)`"));
        }
        Ok(labels.into_iter().map(|(label, _)| label).collect())
    }

    /// The full name of a const of a block around here, written `name`.
    fn local_const(&self, name: &str) -> Option<String> {
        self.visible.iter().rev().flat_map(|scope| scope.iter().rev()).find(|(written, _)| written == name).map(|(_, full)| full.clone())
    }

    /// `const int BlockSize = 4096`, `const int[] Primes = { 2, 3, 5, 7 }`: the word `const` is
    /// next. `{ ... }` gives the items of an array, and a type written `T[]` takes their count.
    fn const_decl(&mut self) -> Res<ConstDecl> {
        let start = self.span();
        self.bump();
        if matches!(self.peek(), Tok::Ident(word) if word == "assert") && *self.peek_at(1) == Tok::LParen {
            return self.const_assert(start);
        }
        if *self.peek() == Tok::Var {
            return Err(Diag::error(self.span(), "a const has its type written: what it holds is part of what it says")
                .hint("`const int Size = 64`"));
        }
        let mut ty = self.type_expr()?;
        let (name, name_span) = match self.peek() {
            Tok::Assign => {
                return Err(Diag::error(self.span(), "a const has a type and a name: `const int Size = 64`"));
            }
            _ => self.ident("the name of the const")?,
        };
        self.declares(name_span, Named::Const);
        self.expect(Tok::Assign, "`=`").map_err(|d| d.hint(format!("a const is given its value where it is declared: `const {} {name} = ...`", &self.src[ty.span.start..ty.span.end])))?;
        let visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
        self.in_const = true;
        let init = self.const_value(&mut ty, &name);
        self.in_const = false;
        let init = init?;
        Ok(ConstDecl { public: false, name, name_span, ty, init, local: None, visible, assert: None })
    }

    /// `const assert(cond)` or `const assert(cond, "message")`, after `const`: a `bool` const
    /// named `assert#` and where it is written, which no other name has.
    fn const_assert(&mut self, start: Span) -> Res<ConstDecl> {
        let (_, name_span) = self.ident("`assert`")?;
        self.bump();
        let visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
        self.in_const = true;
        let cond = self.expr();
        self.in_const = false;
        let init = cond?;
        let message = match self.eat(&Tok::Comma) {
            false => None,
            true => match self.peek().clone() {
                Tok::Str(text) => {
                    self.bump();
                    Some(text)
                }
                Tok::Interp(_) => {
                    return Err(Diag::error(self.span(), "the message of a `const assert` is a text written out, with nothing put into it")
                        .note("it is said when the program is compiled; the values of a comparison are shown beside it"))
                }
                _ => return Err(self.unexpected("the message, written out as a text")),
            },
        };
        self.expect(Tok::RParen, "`)`")?;
        let span = Span::new(start.start, self.prev_end());
        let ty = TypeExpr { mode: None, holder: None, checked: false, locked: false, atomic: None, raw: 0, vector: false, name: "bool".into(), args: Vec::new(), suffixes: Vec::new(), span: name_span };
        let name = format!("assert#{}", start.start);
        Ok(ConstDecl { public: false, name, name_span, ty, init, local: None, visible, assert: Some(ConstAssert { message, span }) })
    }

    /// `static Table Crc = makeCrcTable()`, `static atomic long Hits = atomic 0`, `static locked
    /// Config Settings = Config.defaults()`: the word `static` is next. Gives the static and the
    /// function that gives its value, named after it (`static_init`), whose body returns what
    /// is written after `=`.
    fn static_decl(&mut self) -> Res<(StaticDecl, Func)> {
        self.bump();
        if *self.peek() == Tok::Var {
            return Err(Diag::error(self.span(), "a static has its type written").hint("`static int Seed = seed()`"));
        }
        let locked = self.at_word("locked");
        if locked {
            self.bump();
        }
        let ty = self.type_expr()?;
        if let Some(mode) = ty.mode {
            let word = if mode == Mode::Read { "read" } else { "ref" };
            return Err(Diag::error(ty.span, format!("a static owns its value, and `{word}` makes it a borrow"))
                .note("a static lives until the program ends, longer than anything it could borrow from"));
        }
        if locked && (ty.holder.is_some() || ty.atomic.is_some()) {
            return Err(Diag::error(ty.span, "`static locked` holds the value itself, which is reached inside a `lock` block")
                .hint("`static locked Config Settings = Config.defaults()`"));
        }
        let (name, name_span) = match self.peek() {
            Tok::Assign => return Err(Diag::error(self.span(), "a static has a type and a name: `static int Seed = seed()`")),
            _ => self.ident("the name of the static")?,
        };
        self.declares(name_span, Named::Static);
        let written = &self.src[ty.span.start..ty.span.end];
        let shown = if locked { format!("locked {written}") } else { written.to_string() };
        self.expect(Tok::Assign, "`=`").map_err(|d| d.hint(format!("a static is given its value where it is declared: `static {shown} {name} = ...`")))?;
        let init = self.expr()?;
        let consts: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
        let statics: Vec<(String, String)> = self.visible_statics.iter().flatten().cloned().collect();
        let span = init.span;
        let body = vec![Stmt { kind: StmtKind::Return(Some(init)), span }];
        let func = Func { public: false, is_async: false, yields: false, export: false, ret: ty.clone(), name: static_init(&name), name_span, this: None, this_ty: None, params: Vec::new(), from: Vec::new(), body, foreign: None, variadic: false, generics: Vec::new(), owner_generics: Vec::new(), made_of: None };
        let decl = StaticDecl { public: false, init: func.name.clone(), name, name_span, locked, ty, local: None, consts, statics, value: None };
        Ok((decl, func))
    }

    /// What a const is given: an expression, or `{ ... }` for the items of an array.
    fn const_value(&mut self, ty: &mut TypeExpr, name: &str) -> Res<Expr> {
        Ok(match *self.peek() == Tok::LBrace {
            false => self.expr()?,
            true => {
                let start = self.span();
                let values = self.array_items(ty)?;
                let span = Span::new(start.start, self.prev_end());
                match ty.suffixes.last() {
                    Some(Suffix::Slice) if values.is_empty() => {
                        return Err(Diag::error(span, "an array has at least one item"));
                    }
                    Some(Suffix::Slice) => {
                        *ty.suffixes.last_mut().expect("just matched") = Suffix::Array(values.len());
                    }
                    Some(Suffix::Array(_) | Suffix::Named(..)) => {}
                    _ => {
                        return Err(Diag::error(span, "`{ ... }` gives the items of an array, and this const is not one")
                            .hint(format!("`const {}[] {name} = {{ ... }}`", &self.src[ty.span.start..ty.span.end])));
                    }
                }
                Expr { kind: ExprKind::Array { ty: ty.clone(), args: Vec::new(), items: Some(values) }, span, ty: Ty::Void, moved: false }
            }
        })
    }

    /// `alias NodeRef = shared Node`, or `distinct UserId = long`
    fn alias_decl(&mut self, public: bool) -> Res<AliasDecl> {
        let distinct = self.at_word("distinct");
        self.bump();
        let (name, name_span) = self.ident(if distinct { "the name of the new type" } else { "the new name of the type" })?;
        self.declares(name_span, if distinct { Named::Distinct } else { Named::Alias });
        if *self.peek() == Tok::Lt {
            return Err(match distinct {
                true => Diag::error(self.span(), "a distinct type takes no type parameters").note("it is a number type under a name of its own: `distinct UserId = long`"),
                false => Diag::error(self.span(), "an alias with type parameters is not in the language yet")
                    .note("a function has type parameters, `T larger<T>(T a, T b)`; an alias names one type, written out: `alias Names = List<string>`"),
            });
        }
        self.expect(Tok::Assign, "`=`").map_err(|d| match distinct {
            true => d.note("a distinct type is written `distinct UserId = long`"),
            false => d.note("an alias is written `alias NodeRef = shared Node`"),
        })?;
        let ty = self.type_expr()?;
        Ok(AliasDecl { public, distinct, name, name_span, ty })
    }

    /// What a line `import name` or `import "name"` is told: a module is named with `use`, and
    /// the language's own with nothing, so `import std.time` is told as `use std` is.
    fn import_line(&mut self) -> Diag {
        let word = self.bump().span;
        if let Tok::Str(text) = self.peek().clone() {
            let at = self.bump().span;
            // `"net/http"`, as Go writes a path: the names of a module, when each part is one.
            let named = !text.is_empty() && text.split('/').all(|part| part.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
            return self.not_use(word, "import", named.then(|| text.replace('/', ".")), at, false);
        }
        let (module, at) = self.module_written();
        self.not_use(word, "import", Some(module), at, true)
    }

    /// Whether `from name import` starts here, the line of Python.
    fn at_from_import(&self) -> bool {
        if !self.at_word("from") || !matches!(self.peek_at(1), Tok::Ident(_)) {
            return false;
        }
        let mut n = 2;
        while *self.peek_at(n) == Tok::Dot && matches!(self.peek_at(n + 1), Tok::Ident(_)) {
            n += 2;
        }
        matches!(self.peek_at(n), Tok::Ident(word) if word == "import")
    }

    /// What a line `from name import ...` is told, at its `import`.
    fn python_line(&mut self) -> Diag {
        self.bump();
        let (module, at) = self.module_written();
        let word = self.span();
        self.not_use(word, "import", Some(module), at, false)
    }

    /// Whether `using Name`, `using Name.Name` or `using static Name` stands here with nothing
    /// after it on its line but what the lexer could not read (a `;`).
    fn at_using_module(&self) -> bool {
        if !self.at_word("using") {
            return false;
        }
        let mut n = 1;
        if matches!(self.peek_at(n), Tok::Ident(word) if word == "static") && matches!(self.peek_at(n + 1), Tok::Ident(_)) {
            n += 1;
        }
        if !matches!(self.peek_at(n), Tok::Ident(_)) {
            return false;
        }
        n += 1;
        while *self.peek_at(n) == Tok::Dot && matches!(self.peek_at(n + 1), Tok::Ident(_)) {
            n += 2;
        }
        matches!(self.peek_at(n), Tok::Newline | Tok::Eof | Tok::Broken(_))
    }

    /// What a line `using Name` is told, at its `using`.
    fn using_line(&mut self) -> Diag {
        let word = self.bump().span;
        let plain = !self.at_word("static") || !matches!(self.peek_at(1), Tok::Ident(_));
        if !plain {
            self.bump();
        }
        let (module, at) = self.module_written();
        self.not_use(word, "using", Some(module), at, plain)
    }

    /// The names of a module with dots between them, as they stand on this line, and where.
    fn module_written(&mut self) -> (String, Span) {
        let start = self.span().start;
        let mut module = String::new();
        while let Tok::Ident(name) = self.peek() {
            module.push_str(name);
            self.bump();
            // A dot at the end of the line joins the next line to it, which is not of the name.
            let next = &self.toks[(self.i + 1).min(self.toks.len() - 1)];
            if *self.peek() != Tok::Dot || !matches!(next.tok, Tok::Ident(_)) || self.src[self.prev_end()..next.span.start].contains('\n') {
                break;
            }
            module.push('.');
            self.bump();
        }
        (module, Span::new(start, self.prev_end()))
    }

    /// The mistake of a line that names a module as another language does: `word` is its
    /// `import` or `using`, `module` what it names when that can be written after `use`, `at`
    /// where that stands. The hint is offered as an edit where writing `use` over the word makes
    /// the line.
    fn not_use(&self, word: Span, written: &str, module: Option<String>, at: Span, edit: bool) -> Diag {
        let diag = Diag::error(word, format!("a module is named with `use`, not `{written}`")).note(crate::source::STD_NEEDS_NO_LINE);
        let Some(module) = module else {
            return diag.hint("`use stock` names the folder `stock/` beside the program, or a package of `sg.project`");
        };
        if crate::source::names_std(&module) {
            return crate::source::use_of_std(at);
        }
        let diag = diag.hint(format!("`use {module}`"));
        match edit {
            true => diag.guess(word, "use"),
            false => diag,
        }
    }

    /// `use stock` / `use shop.stock`, one on a line.
    fn use_line(&mut self) -> Res<(String, Span)> {
        self.bump();
        let (mut module, start) = self.ident("the name of a module")?;
        while self.eat(&Tok::Dot) {
            module = format!("{module}.{}", self.ident("the name of a module")?.0);
        }
        Ok((module, Span::new(start.start, self.prev_end())))
    }

    /// One file: its `use` lines, then structs, enums, functions and tests. Gives the modules
    /// the file names with `use`.
    fn file(&mut self, program: &mut Program) -> Res<Vec<(String, Span)>> {
        let mut uses: Vec<(String, Span)> = Vec::new();
        let mut first = true;
        self.skip_newlines();
        while *self.peek() != Tok::Eof {
            // Each declaration tells its first mistake (choice 2519).
            let at = self.i;
            self.told = false;
            self.unit_from = at;
            let kept = self.catching().then(|| self.kept());
            if let Err(wrong) = self.declaration(program, &mut uses, &mut first) {
                let Some(kept) = kept else { return Err(wrong) };
                if !std::mem::take(&mut self.told_by_method) {
                    self.record(wrong);
                }
                self.put_back(kept);
                self.pass_line(at);
                self.skip_newlines();
            }
        }
        program.labeled |= self.labeled;
        Ok(uses)
    }

    /// What is written at the top level of a file: a `use` line or a declaration, with the end
    /// of its line.
    fn declaration(&mut self, program: &mut Program, uses: &mut Vec<(String, Span)>, first: &mut bool) -> Res<()> {
        if *self.peek() == Tok::Use {
            let line = self.span();
            if !*first {
                return Err(Diag::error(line, "`use` is written at the top of the file, before everything else"));
            }
            let (module, span) = self.use_line()?;
            let module = self.map.full(&module);
            if uses.iter().any(|(other, _)| *other == module) {
                return Err(Diag::error(span, format!("`use {}` is written twice", self.map.written(&module))));
            }
            uses.push((module, span));
            if *self.peek() != Tok::Eof {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
            return Ok(());
        }
        // `import time`, the line of another language (choice 2697), and with it `import "fmt"`
        // and `from os import path` (choice 2698). `import` and `from` are names like any other,
        // and `import f() { }` is a function that gives an `import`; a name after `import` that no
        // `(` follows, a text after it, or `from name import` declares nothing.
        // Each is told where it starts: what the lexer could not read further on the line (the
        // `;` of `import java.util.List;`) is not what is wrong with it.
        let at = self.i;
        let other = if self.at_word("import") && (matches!(self.peek_at(1), Tok::Str(_)) || (matches!(self.peek_at(1), Tok::Ident(_)) && *self.peek_at(2) != Tok::LParen)) {
            Some(self.import_line())
        } else if self.at_from_import() {
            Some(self.python_line())
        } else if self.at_using_module() {
            // `using System.IO`, the line of C# (choice 2702): a name with no `=` after it, where
            // `using Name = Type` is the alias of before choice 1920.
            Some(self.using_line())
        } else {
            None
        };
        if let Some(diag) = other {
            self.i = at;
            return Err(diag);
        }
        *first = false;
        self.no_private(matches!(self.peek_at(1), Tok::Struct | Tok::Enum) || matches!(self.peek_at(1), Tok::Ident(word) if word == "union" || word == "alias" || word == "distinct" || word == "flags" || word == "interface"))?;
        let public_span = self.span();
        let public = self.eat(&Tok::Public);
        let export_span = self.span();
        let export = self.at_word("export");
        if export {
            self.bump();
            // `export public int f()`: the words come in the other order (#45).
            if *self.peek() == Tok::Public {
                return Err(Diag::error(self.span(), "`public` is written before `export`").hint("`public export int name(...) { ... }`"));
            }
            if matches!(self.peek(), Tok::Struct | Tok::Enum) || self.at_alias() || self.at_distinct() || self.at_flags() || self.at_word("interface") || self.at_word("extern") || self.at_test() {
                return Err(Diag::error(export_span, "`export` is written in front of a function that C calls").hint("`export int compare(raw void a, raw void b) { ... }`"));
            }
            if self.at_word("async") {
                return Err(Diag::error(export_span, "a function that C calls is not async: C cannot wait for a task").hint("start the work with `Task.run` inside it, or call it from SG"));
            }
        }
        let async_span = self.span();
        let is_async = self.at_word("async");
        if is_async {
            self.bump();
            if matches!(self.peek(), Tok::Struct | Tok::Enum) || self.at_alias() || self.at_distinct() || self.at_flags() || self.at_word("interface") || self.at_test() {
                return Err(Diag::error(async_span, "`async` is written in front of a function").hint("`async int count(string path) { ... }`"));
            }
        }
        // `yield long multiples(...)`: an iterator function (choice 2865).
        let yield_span = self.span();
        let yields = self.eat_yield()?;
        if yields {
            if matches!(self.peek(), Tok::Struct | Tok::Enum) || self.at_alias() || self.at_distinct() || self.at_flags() || self.at_word("interface") || self.at_test() || self.at_word("extern") || self.at_word("const") || self.at_word("static") {
                return Err(Diag::error(yield_span, "`yield` is written in front of a function, before the type of what it gives").hint("`yield long multiples(read List<long> xs) { ... }`"));
            }
            if export {
                return Err(Diag::error(export_span, "a function that C calls is not an iterator function: C has no `for` that goes over it").hint("export a function that fills what C gives it"));
            }
            if is_async {
                return Err(Diag::error(async_span, "an iterator function is not async").note("`yield` in an async function is not in the language yet").hint("give the items a channel: `async void produce(Channel<long> out)`"));
            }
        }
        if self.at_word("extern") {
            if public {
                return Err(Diag::error(public_span, "`public` is written on each function of an `extern` block, not on the block")
                    .hint("`extern \"z\" { public int compress(...) }`"));
            }
            if is_async {
                return Err(Diag::error(async_span, "a C function is not async").hint("a long call is awaited as a task of its own: `await Task.run(work, x)`"));
            }
            self.extern_block(program)?;
            if *self.peek() != Tok::Eof {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
            return Ok(());
        }
        if self.at_test() {
            if public {
                return Err(Diag::error(public_span, "a test is not `public`: only the test command runs it"));
            }
            let start = self.bump().span.start;
            let mut example = Vec::new();
            let (name, name_span) = match self.peek().clone() {
                Tok::Str(name) => (name, self.bump().span),
                // The example of a declaration (choice 2802): its name is the name of the test.
                _ => {
                    loop {
                        let Tok::Ident(part) = self.peek().clone() else { unreachable!("checked by at_test") };
                        example.push((part, self.bump().span));
                        if *self.peek() != Tok::Dot {
                            break;
                        }
                        self.bump();
                    }
                    // `Point . sum` is named `Point.sum`, as `sg fmt` writes it.
                    let name = example.iter().map(|(part, _)| part.as_str()).collect::<Vec<_>>().join(".");
                    (name, example[0].1.to(example[example.len() - 1].1))
                }
            };
            let body = self.block()?;
            let range = Span::new(start, self.prev_end());
            program.tests.push(TestDecl { name, name_span, example, body, range });
        } else if self.at_word("using") {
            // The word an alias was written with before choice 1920.
            let start = self.span().start;
            let end = self.src[start..].find('\n').map_or(self.src.len(), |at| start + at);
            let line = self.src[start..end].split("//").next().unwrap_or("").trim_end();
            return Err(Diag::error(self.span(), "a type alias is written with `alias`")
                .hint(format!("`{}alias{}`", if public { "public " } else { "" }, &line["using".len()..]))
                .fix(self.span(), "alias"));
        } else if self.at_alias() || self.at_distinct() {
            let decl = self.alias_decl(public)?;
            self.extent(decl.name_span, public_span.start);
            program.aliases.push(decl);
            // A type can end in `>` or `*`, which at the end of a line would join it to
            // the next one: the line ends where the text says it does.
            if self.src[self.prev_end()..self.span().start].contains('\n') {
                self.skip_newlines();
                return Ok(());
            }
        } else if self.at_word("interface") {
            let mut decl = self.interface_decl()?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.interfaces.push(decl);
        } else if self.at_word("align") && *self.peek_at(1) == Tok::LParen && !self.at_layout() {
            return Err(self.misplaced_align());
        } else if self.at_tagged_union() {
            let mut decl = self.enum_decl(None)?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.enums.push(decl);
        } else if *self.peek() == Tok::Struct || self.at_layout() {
            let mut decl = self.struct_decl()?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.structs.push(decl);
        } else if self.at_word("flags") && *self.peek_at(1) == Tok::Struct {
            return Err(Diag::error(self.span(), "`flags` is written in front of an enum, whose variants are the flags").hint("`flags enum Access : uint { Read` / `Write }`"));
        } else if *self.peek() == Tok::Enum || self.at_flags() {
            let flags = self.at_flags().then(|| self.bump().span);
            let mut decl = self.enum_decl(flags)?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.enums.push(decl);
        } else if self.at_word("const") {
            if export || is_async {
                let word = if export { export_span } else { async_span };
                return Err(Diag::error(word, format!("`{}` is written in front of a function", self.src[word.start..word.end].trim())));
            }
            let mut decl = self.const_decl()?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.consts.push(decl);
        } else if self.at_word("static") {
            if export || is_async {
                let word = if export { export_span } else { async_span };
                return Err(Diag::error(word, format!("`{}` is written in front of a function", self.src[word.start..word.end].trim())));
            }
            let (mut decl, init) = self.static_decl()?;
            decl.public = public;
            self.extent(decl.name_span, public_span.start);
            program.statics.push(decl);
            program.funcs.push(init);
        } else {
            // A type that was read and refused (`int?? find()`) keeps its own hint.
            let started = (matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::QuestionQuestion)) || *self.peek() == Tok::LParen;
            let ret = self.type_expr().map_err(|d| match started {
                true => d,
                false => d.hint("only `use` lines, structs, unions, enums, interfaces, aliases, distinct types, consts, statics, functions, `extern` blocks and tests are written at the top level: `void main() { ... }`"),
            })?;
            let (name, name_span) = self.ident("a function name")?;
            // C calls an exported function by this name (2473).
            if !export {
                self.declares(name_span, Named::Function);
            }
            let mut func = self.func(ret, name, name_span, false)?;
            if let (true, Some(param)) = (export, func.generics.first()) {
                return Err(Diag::error(param.span, format!("an `export` function has no type parameters: C calls `{}` by its one name", func.name))
                    .note("a function with type parameters is compiled once for each list of types it is called with")
                    .hint(format!("export a function for each type C needs, which calls this one: `export int {}Int(...)`", func.name)));
            }
            func.public = public;
            func.is_async = is_async;
            func.yields = yields;
            func.export = export;
            self.extent(name_span, public_span.start);
            program.funcs.push(func);
        }
        if *self.peek() != Tok::Eof {
            self.expect(Tok::Newline, "end of line")?;
        }
        self.skip_newlines();
        Ok(())
    }

    /// `extern "z" { int compress(raw byte dest, ref nuint destLength, ...) }`: functions of C,
    /// each declared on a line of its own, with no body. `extern { }` is the C library itself.
    fn extern_block(&mut self, program: &mut Program) -> Res<()> {
        let start = self.bump().span;
        // `extern "z", "zlib"`: the names a library has on the systems, the first found linked.
        let mut names = Vec::new();
        if let Tok::Str(name) = self.peek().clone() {
            self.bump();
            names.push(name);
            while self.eat(&Tok::Comma) {
                match self.peek().clone() {
                    Tok::Str(name) => {
                        self.bump();
                        names.push(name);
                    }
                    _ => return Err(self.unexpected("the name of a library")),
                }
            }
        }
        let span = Span::new(start.start, self.prev_end());
        // `./native.c`: a C file of the module's folder, in place of a library.
        if let Some(written) = names.iter().find(|written| written.starts_with("./") || written.ends_with(".c")) {
            if names.len() > 1 {
                return Err(Diag::error(span, format!("`{written}` is a C file, and an `extern` block takes one C file or the names of one library"))
                    .hint("a C file and a library are two `extern` blocks"));
            }
        }
        let (libs, file) = match names.pop() {
            Some(written) if names.is_empty() && written.starts_with("./") => (Vec::new(), Some(c_file_path(&written, span)?)),
            // A file above the module's folder is not one of its C files (#45).
            Some(written) if names.is_empty() && written.ends_with(".c") && written.split('/').any(|part| part == "..") => {
                return Err(Diag::error(span, format!("`{written}` is not the name of a library, nor a C file of this module"))
                    .note("a C file beside the program lies in the module's folder or below it, without `..`")
                    .hint("move the file into the folder and write it from there: `extern \"./native.c\" { ... }`"))
            }
            Some(written) if names.is_empty() && written.ends_with(".c") => {
                return Err(Diag::error(span, format!("`{written}` is not the name of a library, nor a C file of this module"))
                    .hint(format!("a C file beside the program is written from the module's folder: `extern \"./{}\"`", written.trim_start_matches('/'))))
            }
            Some(last) => {
                names.push(last);
                (names, None)
            }
            None => (Vec::new(), None),
        };
        let foreign = Foreign { libs, file, path: None, span };
        program.blocks.push((String::new(), foreign.clone()));
        self.open_brace()?;
        self.skip_newlines();
        while *self.peek() != Tok::RBrace {
            if *self.peek() == Tok::Eof {
                return Err(self.unexpected("`}`"));
            }
            let member_start = self.span().start;
            let public = self.eat(&Tok::Public);
            // `struct sqlite3`: a type of C seen only behind a raw pointer.
            if *self.peek() == Tok::Struct {
                self.bump();
                let (name, name_span) = self.ident("the name of a type of C")?;
                if matches!(self.peek(), Tok::Colon | Tok::Lt) {
                    return Err(Diag::error(self.span(), "a type of C declared in an `extern` block is only a name: SG does not see what it holds")
                        .note("a struct that SG lays out as C does is written outside the `extern` block"));
                }
                if *self.peek() == Tok::LBrace {
                    return Err(Diag::error(self.span(), "a type of C declared in an `extern` block has no body: SG does not see what it holds")
                        .hint(format!("a struct whose fields SG reads is written outside the `extern` block: `struct {name} {{ ... }}`")));
                }
                let decl = StructDecl { public, name, name_span, sources: Vec::new(), generics: Vec::new(), made_of: None, interfaces: Vec::new(), fields: Vec::new(), methods: Vec::new(), generic_methods: Vec::new(), opaque: true, layout: LayoutDecl::default() };
                self.extent(name_span, member_start);
                program.structs.push(decl);
                if *self.peek() != Tok::RBrace {
                    self.expect(Tok::Newline, "end of line")?;
                }
                self.skip_newlines();
                continue;
            }
            if self.at_word("async") {
                return Err(Diag::error(self.span(), "a C function is not async").hint("a long call is awaited as a task of its own: `await Task.run(work, x)`"));
            }
            let ret = self.type_expr()?;
            let (name, name_span) = self.ident("the name of a C function")?;
            // `int opterr`: a variable of C.
            if matches!(self.peek(), Tok::Newline | Tok::RBrace) {
                self.extent(name_span, member_start);
                program.cvars.push(CVarDecl { public, name, name_span, ty: ret, foreign: foreign.clone() });
                if *self.peek() != Tok::RBrace {
                    self.expect(Tok::Newline, "end of line")?;
                }
                self.skip_newlines();
                continue;
            }
            if *self.peek() == Tok::Assign {
                return Err(Diag::error(self.span(), "a variable of C has no value here: C gives it one")
                    .hint(format!("`{name}` is given a value inside `unsafe`: `unsafe {{ {name} = ... }}`")));
            }
            if *self.peek() == Tok::Lt {
                return Err(Diag::error(self.span(), "a function of C has no type parameters: C has one function of this name")
                    .hint("a function of your own that calls it can have them"));
            }
            self.expect(Tok::LParen, "`(`")?;
            let mut params: Vec<Param> = Vec::new();
            // `...` after the parameters: each call gives more arguments, of their own types.
            let mut variadic = false;
            while *self.peek() != Tok::RParen {
                if let Some(span) = self.ellipsis() {
                    if params.is_empty() {
                        return Err(Diag::error(span, "a C function takes at least one parameter before `...`, as C asks")
                            .note("C reads what follows from where the last named parameter ends"));
                    }
                    if *self.peek() != Tok::RParen {
                        return Err(Diag::error(span, "`...` is written last: what C takes after it has no names"));
                    }
                    variadic = true;
                    break;
                }
                let ty = self.type_expr()?;
                if matches!(self.peek(), Tok::Comma | Tok::RParen) {
                    return Err(Diag::error(ty.span, "a parameter of a C function has a name too, as in any function")
                        .hint(format!("`{} name`", &self.src[ty.span.start..ty.span.end])));
                }
                let (name, span) = self.ident("a parameter name")?;
                if *self.peek() == Tok::Assign {
                    return Err(Diag::error(self.span(), "a parameter of a C function has no default value: C is given every argument")
                        .hint("a function of your own that calls it can have one"));
                }
                params.push(Param { ty, name, span, default: None });
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::RParen, "`)`")?;
            if *self.peek() == Tok::LBrace {
                return Err(Diag::error(self.span(), "a C function has no body: it is declared here, and C has it")
                    .hint("a function of your own is written outside the `extern` block"));
            }
            let func = Func { public, is_async: false, yields: false, export: false, ret, name, name_span, this: None, this_ty: None, params, from: Vec::new(), body: Vec::new(), foreign: Some(foreign.clone()), variadic, generics: Vec::new(), owner_generics: Vec::new(), made_of: None };
            self.extent(name_span, member_start);
            program.funcs.push(func);
            if *self.peek() != Tok::RBrace {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
        }
        self.bump();
        Ok(())
    }

    /// Whether a struct or a union laid out as C lays it out begins here: `union Bits {`,
    /// `packed struct Header {`, `align(64) struct Slot {`. The words are names elsewhere.
    fn at_layout(&self) -> bool {
        let union_at = |n: usize| matches!(self.peek_at(n), Tok::Ident(word) if word == "union") && matches!(self.peek_at(n + 1), Tok::Ident(_));
        let mut at = 0;
        let mut marked = false;
        loop {
            match self.peek_at(at) {
                Tok::Ident(word) if word == "packed" && *self.peek_at(at + 1) == Tok::LParen && matches!(self.peek_at(at + 2), Tok::Int(_)) && *self.peek_at(at + 3) == Tok::RParen => at += 4,
                Tok::Ident(word) if word == "packed" => at += 1,
                Tok::Ident(word) if word == "align" && *self.peek_at(at + 1) == Tok::LParen && matches!(self.peek_at(at + 2), Tok::Int(_)) && *self.peek_at(at + 3) == Tok::RParen => at += 4,
                _ => break,
            }
            marked = true;
        }
        union_at(at) || (marked && *self.peek_at(at) == Tok::Struct)
    }

    /// `align(` at the top level where no struct or union laid out by it follows (#45): the
    /// error says what goes where.
    fn misplaced_align(&self) -> Diag {
        let start = self.span();
        let Tok::Int(value) = *self.peek_at(2) else {
            return Diag::error(start, "`align` takes a number of bytes, written as it is").hint("`align(64) struct Slot { ... }`");
        };
        if *self.peek_at(3) != Tok::RParen {
            return Diag::error(start, "`align` takes a number of bytes, written as it is").hint("`align(64) struct Slot { ... }`");
        }
        let after = self.peek_at(4);
        let span = self.toks.get(self.i + 4).map_or(start, |token| token.span);
        match after {
            Tok::Public => Diag::error(span, "`public` is written before `align`").hint(format!("`public align({value}) struct ...`")),
            Tok::Enum => Diag::error(span, "`align` is written in front of a struct or a union, and an enum is laid out by the compiler")
                .hint(format!("an enum aligned for C is held by a struct: `align({value}) struct ... {{ ... }}`")),
            _ => Diag::error(start, "`align` is written in front of a struct or a union").hint(format!("`align({value}) struct Slot {{ ... }}`")),
        }
    }

    /// `struct Name { ... }`, `union Name { ... }`, with `packed` or `align(N)` in front.
    fn struct_decl(&mut self) -> Res<StructDecl> {
        let mut layout = LayoutDecl::default();
        loop {
            if self.at_word("packed") {
                let mut span = self.bump().span;
                // `packed(2)`: each field aligned to at most that many bytes (choice 2371).
                let mut pack = 1;
                if *self.peek() == Tok::LParen {
                    self.bump();
                    let Tok::Int(value) = *self.peek() else { return Err(self.unexpected("a number of bytes")) };
                    self.bump();
                    self.expect(Tok::RParen, "`)`")?;
                    span = Span::new(span.start, self.prev_end());
                    if value == 1 {
                        return Err(Diag::error(span, "`packed(1)` is written `packed`"));
                    }
                    if ![2, 4, 8, 16].contains(&value) {
                        return Err(Diag::error(span, format!("`packed(N)` packs to 2, 4, 8 or 16 bytes, and this is {value}"))
                            .note("`packed` alone takes all the padding out; these are the packings every compiler of C takes"));
                    }
                    pack = value;
                }
                if layout.packed.is_some() {
                    return Err(Diag::error(span, "`packed` is written once"));
                }
                layout.packed = Some((pack, span));
            } else if self.at_word("align") && *self.peek_at(1) == Tok::LParen {
                let start = self.bump().span.start;
                self.bump();
                let Tok::Int(value) = *self.peek() else { return Err(self.unexpected("a number of bytes")) };
                self.bump();
                self.expect(Tok::RParen, "`)`")?;
                let span = Span::new(start, self.prev_end());
                if layout.align.is_some() {
                    return Err(Diag::error(span, "`align` is written once"));
                }
                layout.align = Some((value, span));
            } else {
                break;
            }
        }
        if let (Some((pack, packed)), Some((_, align))) = (layout.packed, layout.align) {
            let written = if pack == 1 { "`packed`".to_string() } else { format!("`packed({pack})`") };
            return Err(Diag::error(Span::new(packed.start.min(align.start), packed.end.max(align.end)), format!("a type is {written} or `align(N)`, not both"))
                .note(match pack {
                    1 => "`packed` takes the padding out and makes the alignment 1; `align` makes it larger".to_string(),
                    pack => format!("`packed({pack})` makes the alignment at most {pack}; `align` makes it larger"),
                }));
        }
        if self.at_word("union") {
            // `packed union Shape { Circle(int radius) }`: a union of variants has a tag the
            // compiler lays out, as an enum has.
            if self.variant_body(0) {
                let what = if layout.packed.is_some() { "`packed`" } else { "`align`" };
                return Err(Diag::error(self.span(), format!("{what} is written in front of a union of fields, and a union of variants is laid out by the compiler"))
                    .hint("a union of variants aligned for C is held by a struct: `align(N) struct ... { ... }`"));
            }
            layout.union = true;
            self.bump();
        } else if *self.peek() == Tok::Struct {
            self.bump();
        } else {
            return Err(self.unexpected("`struct` or `union`"));
        }
        let what = if layout.union { "a union name" } else { "a struct name" };
        let (name, name_span) = self.ident(what)?;
        self.declares(name_span, if layout.union { Named::Union } else { Named::Struct });
        let (sources, mut generics) = self.sources(&name)?;
        // A type C lays out is one type: `packed`, `align` and a union of fields take no type
        // parameters (choice 2813).
        if let Some(param) = generics.first() {
            let word = match (&layout.packed, &layout.align, layout.union) {
                (Some((_, span)), ..) => Some(("`packed`", *span)),
                (_, Some((_, span)), _) => Some(("`align`", *span)),
                (.., true) => Some(("a union of fields", name_span)),
                _ => None,
            };
            if let Some((word, at)) = word {
                return Err(Diag::error(param.span, format!("a type laid out as C lays it out has no type parameters, and `{name}` is written with {word}"))
                    .related(at, "written here")
                    .note("its size and the places of its fields are those of one type, which C sees"));
            }
        }
        let interfaces = self.interfaces()?;
        self.where_of_type = Some("struct");
        let conditions = self.conditions(&name, &mut generics, false);
        self.where_of_type = None;
        conditions?;
        let open = self.open_brace()?;
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        let outer = std::mem::replace(&mut self.owner_generics, generics.clone());
        let read = self.lines(open, |parser| parser.struct_member(&name, &mut layout, &mut fields, &mut methods));
        self.owner_generics = outer;
        read?;
        Ok(StructDecl { public: false, name, name_span, sources, generics, made_of: None, interfaces, fields, methods, generic_methods: Vec::new(), opaque: false, layout })
    }

    /// A line of a struct: a field or a method, with the end of its line.
    fn struct_member(&mut self, name: &str, layout: &mut LayoutDecl, fields: &mut Vec<FieldDecl>, methods: &mut Vec<Func>) -> Res<()> {
        self.no_private(true)?;
        let member_start = self.span().start;
        let public = self.eat(&Tok::Public);
        let async_span = self.span();
        let is_async = self.eat_async()?;
        let yield_span = self.span();
        let yields = self.eat_yield()?;
        if yields && is_async {
            return Err(Diag::error(async_span, "an iterator function is not async").note("`yield` in an async function is not in the language yet"));
        }
        let readonly_span = self.span();
        let readonly = self.eat(&Tok::Readonly);
        // `align(16) float[4] lanes`: where the field starts (choice 2374).
        let align = if self.at_word("align") && *self.peek_at(1) == Tok::LParen {
            let start = self.bump().span.start;
            self.bump();
            let Tok::Int(value) = *self.peek() else { return Err(self.unexpected("a number of bytes").hint("`align(16) float[4] lanes`")) };
            self.bump();
            self.expect(Tok::RParen, "`)`")?;
            Some((value, Span::new(start, self.prev_end())))
        } else {
            None
        };
        let ty = self.type_expr()?;
        let (member, span) = self.ident("a field or method name")?;
        // `U convert<U>(...)`: a method with type parameters of its own (choice 2813).
        if matches!(self.peek(), Tok::LParen | Tok::Lt) {
            if readonly {
                return Err(Diag::error(readonly_span, "`readonly` is written on a field, not on a function"));
            }
            if let Some((_, span)) = align {
                return Err(Diag::error(span, "`align` is written on a field, not on a function"));
            }
            self.declares(span, Named::Method);
            let mut method = self.func(ty, member, span, true)?;
            method.public = public;
            method.is_async = is_async;
            method.yields = yields;
            self.extent(span, member_start);
            methods.push(method);
        } else {
            if member != "_" {
                self.declares(span, Named::Field);
            }
            if is_async {
                return Err(Diag::error(async_span, "`async` is written in front of a function, not of a field"));
            }
            if yields {
                return Err(Diag::error(yield_span, "`yield` is written in front of a function, not of a field"));
            }
            // `uint version : 4`: a field of that many bits.
            let bits = if *self.peek() == Tok::Colon {
                let start = self.bump().span.start;
                let Tok::Int(width) = *self.peek() else {
                    return Err(self.unexpected("a number of bits").hint(format!("`{} {member} : 4`", &self.src[ty.span.start..ty.span.end])));
                };
                self.bump();
                Some((width, Span::new(start, self.prev_end())))
            } else {
                None
            };
            if member == "_" {
                // `uint _ : 4`: bits left empty, which have no name to reach them by.
                let Some((width, _)) = bits else {
                    return Err(Diag::error(span, "a field without a name is a number of bits left empty").hint(format!("`{} _ : 4`", &self.src[ty.span.start..ty.span.end])));
                };
                if public || readonly {
                    return Err(Diag::error(span, "bits left empty have no name, so they are neither `public` nor `readonly`"));
                }
                if let Some((_, span)) = align {
                    return Err(Diag::error(span, "bits left empty have no address, so they are not `align(N)`"));
                }
                layout.gaps.push(Gap { before: fields.len(), ty, bits: width, span: Span::new(span.start, self.prev_end()) });
            } else {
                let default = if *self.peek() == Tok::Assign { Some(self.field_default(name, &member, span, &ty, layout.union)?) } else { None };
                self.extent(span, member_start);
                fields.push(FieldDecl { public, readonly, ty, name: member, span, bits, align, default });
            }
        }
        if *self.peek() != Tok::RBrace {
            self.expect(Tok::Newline, "end of line")?;
        }
        self.skip_newlines();
        Ok(())
    }

    /// `int port = 80` in a struct: the default value of the field. `null` and an empty
    /// collection are put into a literal as written; anything else is a value known when the
    /// program is compiled, held by a const of its own, of the type the field has without its
    /// `?`.
    fn field_default(&mut self, owner: &str, field: &str, span: Span, ty: &TypeExpr, union: bool) -> Res<FieldDefault> {
        let assign = self.bump().span;
        if union {
            return Err(Diag::error(assign, "a field of a union has no default value")
                .note("a union is built with the one field it holds"));
        }
        if ty.mode.is_some() {
            return Err(Diag::error(assign, "a field that borrows has no default value")
                .note("what it borrows is given when the value is built"));
        }
        let visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
        self.in_const = true;
        let init = self.expr();
        self.in_const = false;
        let init = init?;
        match &init.kind {
            ExprKind::Null => return Ok(FieldDefault::Expr(init)),
            ExprKind::Collection { args, items: None, .. } if args.is_empty() => return Ok(FieldDefault::Expr(init)),
            // `Options {}`: made of the default values of its fields, each found already.
            ExprKind::StructLit { fields, .. } if fields.is_empty() => return Ok(FieldDefault::Expr(init)),
            _ => {}
        }
        let mut ty = ty.clone();
        if ty.suffixes.last() == Some(&Suffix::Nullable) {
            ty.suffixes.pop();
        }
        let full = format!("{field}#{}", span.start);
        self.consts_found.push(ConstDecl { public: false, name: full.clone(), name_span: span, ty, init, local: Some(format!("{owner}.{field}")), visible, assert: None });
        Ok(FieldDefault::Const(full))
    }

    /// `int port = 80` in the parameters of a function: what a call that leaves the argument
    /// out gives (choices 1620-1622). The rule of the default value of a field: `null` and an
    /// empty collection are put into the call as written; anything else is a value known when
    /// the program is compiled, held by a const of its own, of the type the parameter has
    /// without `read` and its `?`.
    fn param_default(&mut self, func: &str, param: &str, span: Span, ty: &TypeExpr) -> Res<FieldDefault> {
        let assign = self.bump().span;
        if ty.mode == Some(Mode::Ref) {
            return Err(Diag::error(assign, "a `ref` parameter has no default value: there would be nothing for the function to change")
                .note("a call that leaves an argument out is given a value, and a `ref` parameter is given a place"));
        }
        let visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
        self.in_const = true;
        let init = self.expr();
        self.in_const = false;
        let init = init?;
        match &init.kind {
            ExprKind::Null => return Ok(FieldDefault::Expr(init)),
            ExprKind::Collection { args, items: None, .. } if args.is_empty() => return Ok(FieldDefault::Expr(init)),
            // `Options {}`: made of the default values of its fields, each found already.
            ExprKind::StructLit { fields, .. } if fields.is_empty() => return Ok(FieldDefault::Expr(init)),
            // The token that is never cancelled, which a const cannot hold.
            ExprKind::Field { recv, name, .. } if name == "None" && matches!(&recv.kind, ExprKind::Var(owner) if owner == "CancellationToken") => return Ok(FieldDefault::Expr(init)),
            _ => {}
        }
        let mut ty = ty.clone();
        ty.mode = None;
        if ty.suffixes.last() == Some(&Suffix::Nullable) {
            ty.suffixes.pop();
        }
        let full = format!("{param}#{}", span.start);
        self.consts_found.push(ConstDecl { public: false, name: full.clone(), name_span: span, ty, init, local: Some(format!("{func}({param})")), visible, assert: None });
        Ok(FieldDefault::Const(full))
    }

    /// `<from source>` after the name of a struct or an enum that carries a borrow, `<T>` after
    /// the name of one written for any type, or both, the sources first: `<from list, T>`
    /// (choice 2814).
    fn sources(&mut self, of: &str) -> Res<Heads> {
        let mut list = Vec::new();
        let mut generics: Vec<TypeParam> = Vec::new();
        let first = self.i;
        if self.eat(&Tok::Lt) {
            loop {
                if self.at_word("from") && matches!(self.peek_at(1), Tok::Ident(_)) {
                    let word = self.bump().span;
                    let source = self.ident("a name for the source")?;
                    if let Some(param) = generics.first() {
                        return Err(Diag::error(word.to(source.1), "the source of what a type borrows is written before its type parameters")
                            .related(param.span, "a type parameter")
                            .hint(format!("`{of}<from {}, {}>`", source.0, generics.iter().map(|param| param.name.as_str()).collect::<Vec<_>>().join(", "))));
                    }
                    list.push(source);
                } else {
                    let (name, span) = self.ident("the name of a type parameter, or `from` and the name of a source")?;
                    if let Some(other) = generics.iter().find(|param| param.name == name) {
                        return Err(Diag::error(span, format!("`{name}` is written twice among the type parameters of `{of}`")).related(other.span, "the other one"));
                    }
                    self.declares(span, Named::TypeParameter);
                    generics.push(TypeParam { name, span, bounds: Vec::new(), clause: None, asked: None });
                }
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::Gt, "`>`")?;
            self.mark(first, Role::Type);
        }
        Ok((list, generics))
    }

    /// `interface IShape : INamed { double area(read this) }` (choices 2904-2913): the name, the
    /// interfaces it is over, and the signature of a method on each line.
    fn interface_decl(&mut self) -> Res<InterfaceDecl> {
        self.bump();
        let (name, name_span) = self.ident("an interface name")?;
        self.declares(name_span, Named::Interface);
        if *self.peek() == Tok::Lt {
            return Err(Diag::error(self.span(), "an interface with type parameters is not in the language yet")
                .note("what is written once for any type is a function, or a struct, that asks for the interface: `where T : IName`"));
        }
        let over = self.interfaces()?;
        let open = self.open_brace()?;
        let mut methods = Vec::new();
        self.lines(open, |parser| parser.interface_member(&name, &mut methods))?;
        Ok(InterfaceDecl { public: false, name, name_span, over, methods, under: Vec::new(), table: Vec::new() })
    }

    /// A line of an interface: the signature of a method, which is a method without its body.
    /// What an interface does not hold is told here, each by its own message (choice 2906).
    fn interface_member(&mut self, interface: &str, methods: &mut Vec<Func>) -> Res<()> {
        self.no_private(true)?;
        let member_start = self.span().start;
        if *self.peek() == Tok::Public {
            return Err(Diag::error(self.span(), "a method of an interface is seen wherever the interface is, so `public` is not written on it")
                .hint(format!("`public interface {interface}` lets other modules see the interface, with every method"))
                .fix(Span::new(self.span().start, self.toks[self.i + 1].span.start), ""));
        }
        if self.at_word("async") {
            return Err(Diag::error(self.span(), "an async method of an interface is not in the language yet").note("for now an interface holds the signatures of methods that are not async"));
        }
        if self.at_word("yield") {
            return Err(Diag::error(self.span(), "an iterator function of an interface is not in the language yet").note("for now an interface holds the signatures of methods that return"));
        }
        if matches!(self.peek(), Tok::Struct | Tok::Enum) || self.at_word("union") || self.at_word("interface") || self.at_word("const") || self.at_word("static") {
            return Err(Diag::error(self.span(), "an interface holds the signatures of methods and nothing else").note("a type, a const or a static is written at the top level of the file"));
        }
        let holds = "an interface says what a type does, not what it holds: the signatures of its methods";
        if *self.peek() == Tok::Readonly {
            return Err(Diag::error(self.span(), "an interface has no fields").note(holds));
        }
        let ty = self.type_expr()?;
        let (member, span) = self.ident("a method name")?;
        if *self.peek() == Tok::Lt {
            return Err(Diag::error(self.span(), "a method of an interface has no type parameters of its own").note("a call through an interface goes to one method, and a method with type parameters is one for each list of types"));
        }
        if *self.peek() != Tok::LParen {
            let written = &self.src[ty.span.start..ty.span.end];
            return Err(Diag::error(span, format!("an interface has no fields, and `{member}` is written as one")).note(holds).hint(format!("a method that gives the value: `{written} {member}(read this)`")));
        }
        self.declares(span, Named::Method);
        let outer = std::mem::replace(&mut self.signature, true);
        let method = self.func(ty, member, span, true);
        self.signature = outer;
        let method = method?;
        if method.this.is_none() {
            let written = &self.src[method.ret.span.start..self.prev_end()];
            let with_this = match method.params.is_empty() {
                true => written.replacen('(', "(read this", 1),
                false => written.replacen('(', "(read this, ", 1),
            };
            return Err(Diag::error(span, format!("`{}` takes no `this`, and an interface holds only methods", method.name))
                .note("a function of a type, as `create`, is called on a type that is known, so it is not asked for through an interface")
                .hint(format!("`{with_this}`, or `ref this`, or `this`")));
        }
        if let Some(written) = &method.this_ty {
            return Err(Diag::error(written.span, "`this` of a method of an interface is written without a type").note("the type is the one that names the interface").hint("`read this`, `ref this` or `this`"));
        }
        self.extent(span, member_start);
        methods.push(method);
        if *self.peek() != Tok::RBrace {
            self.expect(Tok::Newline, "end of line")?;
        }
        self.skip_newlines();
        Ok(())
    }

    /// `: ICopyable, IFormattable` after the name of a struct or an enum.
    fn interfaces(&mut self) -> Res<Vec<(String, Span)>> {
        match self.eat(&Tok::Colon) {
            true => self.interface_list(),
            false => Ok(Vec::new()),
        }
    }

    /// The name of an interface where one is named: `IShape`, or with its module in front,
    /// `shapes.IShape`, as a type is written.
    fn interface_name(&mut self, wanted: &str) -> Res<(String, Span)> {
        let (mut name, mut span) = self.ident(wanted)?;
        while *self.peek() == Tok::Dot && matches!(self.peek_at(1), Tok::Ident(_)) {
            self.bump();
            let (part, at) = self.ident(wanted)?;
            name = format!("{name}.{part}");
            span = span.to(at);
        }
        Ok((self.map.full_name(&name), span))
    }

    /// The names after `:`, separated by commas.
    fn interface_list(&mut self) -> Res<Vec<(String, Span)>> {
        let mut list = Vec::new();
        loop {
            // `: unsafe ISendable`: a promise of the writer, kept with the name.
            if self.at_word("unsafe") {
                let start = self.bump().span;
                let (name, span) = self.ident("an interface name")?;
                list.push((format!("unsafe {name}"), start.to(span)));
            } else {
                list.push(self.interface_name("an interface name")?);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        Ok(list)
    }

    /// `union Shape { Circle(int radius)` / `Empty }`: one variant per line.
    /// `flags enum Access : uint { Read` / `Write }`: `flags` is where the word is written.
    fn enum_decl(&mut self, flags: Option<Span>) -> Res<EnumDecl> {
        let union = self.at_word("union");
        let keyword = self.bump().span;
        let (name, name_span) = self.ident(if union { "a union name" } else { "an enum name" })?;
        self.declares(name_span, if union { Named::Union } else { Named::Enum });
        let (sources, mut generics) = self.sources(&name)?;
        // A union of variants has type parameters as a struct has (choice 2813); an enum holds
        // no value of a type.
        if let (Some(param), false) = (generics.first(), union) {
            return Err(Diag::error(param.span, format!("an enum has no type parameters: `{name}` is a list of names, which hold no value of a type")));
        }
        // `enum Block : byte, ICopyable`: the integer type of its numbers comes first.
        let mut numbers = None;
        if *self.peek() == Tok::Colon {
            if let Tok::Ident(word) = self.peek_at(1).clone() {
                if let Some(ty) = IntTy::from_name(&word) {
                    self.bump();
                    let span = self.bump().span;
                    if union {
                        return Err(Diag::error(span, "a union has no numbers: its variants carry data, and an enum's variants stand for numbers")
                            .hint(format!("`enum {name} : {word}`, whose variants carry nothing")));
                    }
                    if ty.is_c() {
                        return Err(Diag::error(span, format!("the numbers of an enum are of a type with one size on every system, and C's `{word}` has a size of its own on each"))
                            .hint(if flags.is_some() { "`uint` or `ulong`" } else { "`int` or `long`" }));
                    }
                    numbers = Some((ty, span));
                }
            }
        }
        // The flags are the bits of an unsigned integer, which the enum names (choice 2716).
        match (flags, numbers) {
            (Some(_), None) => {
                let diag = Diag::error(name_span, "a `flags enum` names the unsigned integer type that holds its flags").hint(format!("`flags enum {name} : uint`"));
                return Err(match sources.is_empty() && *self.peek() != Tok::Colon {
                    true => diag.fix(Span::new(name_span.end, name_span.end), " : uint"),
                    false => diag,
                });
            }
            (Some(_), Some((ty, span))) if ty.signed() => {
                return Err(Diag::error(span, format!("the flags of an enum are the bits of an unsigned integer, and `{}` has a sign", ty.name())).hint_fix(span, ty.unsigned().name()));
            }
            _ => {}
        }
        let mut interfaces = match numbers {
            Some(_) if self.eat(&Tok::Comma) => self.interface_list()?,
            Some(_) => Vec::new(),
            None => self.interfaces()?,
        };
        // A set of flags is copied, compared, hashed and written as the language gives it
        // (choice 2723), and has no order.
        if flags.is_some() {
            if let Some((interface, span)) = interfaces.first() {
                return Err(Diag::error(*span, format!("a `flags enum` takes no interface, and `{interface}` is written"))
                    .note("it is `ICopyable`, `IEquatable`, `IHashable` and `IFormattable` as the language gives it, and a set has no order"));
            }
            interfaces = ["ICopyable", "IEquatable", "IHashable", "IFormattable"].iter().map(|interface| (interface.to_string(), name_span)).collect();
        }
        if union {
            self.where_of_type = Some("union");
            let conditions = self.conditions(&name, &mut generics, false);
            self.where_of_type = None;
            conditions?;
        }
        let open = self.open_brace()?;
        let mut variants = Vec::new();
        let mut methods = Vec::new();
        // Where `: int` goes when a variant has a number and the enum names no type of them: right
        // after a name with nothing written after it (choice 2526).
        let int_at = (sources.is_empty() && interfaces.is_empty()).then(|| Span::new(name_span.end, name_span.end));
        let outer = std::mem::replace(&mut self.owner_generics, generics.clone());
        let read = self.lines(open, |parser| parser.enum_member(&name, numbers, flags.is_some(), union, int_at, &mut variants, &mut methods));
        self.owner_generics = outer;
        read?;
        // An enum is a list of names, and a union of variants carries data (choice 2736): each
        // is written one way.
        if union && variants.iter().all(|variant| variant.fields.is_empty()) {
            return Err(Diag::error(name_span, format!("a union holds variants that carry data, and no variant of `{name}` carries any"))
                .hint("a list of names is an enum")
                .fix(keyword, "enum"));
        }
        if !union && flags.is_none() && numbers.is_none() {
            if let Some(variant) = variants.iter().find(|variant| !variant.fields.is_empty()) {
                return Err(Diag::error(variant.span, format!("an enum is a list of names, and `{}` carries data", variant.name))
                    .note("a type whose variants carry data is a union")
                    .hint(format!("`union {name} {{`"))
                    .fix(keyword, "union"));
            }
        }
        Ok(EnumDecl { public: false, name, name_span, sources, generics, made_of: None, interfaces, numbers, flags, variants, methods, generic_methods: Vec::new() })
    }

    /// A line of an enum or a union of variants: a variant or a method, with the end of its line.
    #[allow(clippy::too_many_arguments)]
    fn enum_member(&mut self, name: &str, numbers: Option<(IntTy, Span)>, flags: bool, union: bool, int_at: Option<Span>, variants: &mut Vec<VariantDecl>, methods: &mut Vec<Func>) -> Res<()> {
        // A variant is a name alone on its line or followed by `(`; anything else is a
        // function: a type, then its name.
        let variant_line = matches!(self.peek(), Tok::Ident(_))
            && matches!(self.peek_at(1), Tok::LParen | Tok::Assign | Tok::Newline | Tok::RBrace | Tok::Comma | Tok::Eof);
        let member_start = self.span().start;
        if !variant_line {
            self.no_private(true)?;
            let public = self.eat(&Tok::Public);
            let async_span = self.span();
            let is_async = self.eat_async()?;
            let yields = self.eat_yield()?;
            if yields && is_async {
                return Err(Diag::error(async_span, "an iterator function is not async").note("`yield` in an async function is not in the language yet"));
            }
            let ty = self.type_expr()?;
            let (member, span) = self.ident("a method name")?;
            self.declares(span, Named::Method);
            let at_method = matches!(self.peek(), Tok::LParen | Tok::Lt);
            if !at_method && union {
                return Err(Diag::error(span, "a union holds variants or fields, not both")
                    .note("a union of variants knows which one it holds; a union of fields is laid out as C lays it out, and each line of it is a field")
                    .hint(format!("a value every variant carries is written in each variant: `Name({} {member})`", &self.src[ty.span.start..ty.span.end])));
            }
            if !at_method {
                return Err(Diag::error(span, "an enum holds variants and functions, not fields")
                    .hint(format!("a value every variant carries is written in each variant: `Name({} {member})`", &self.src[ty.span.start..ty.span.end])));
            }
            let mut method = self.func(ty, member, span, true)?;
            method.public = public;
            method.is_async = is_async;
            method.yields = yields;
            self.extent(span, member_start);
            methods.push(method);
            if *self.peek() != Tok::RBrace {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
            return Ok(());
        }
        let (variant, span) = self.ident("a variant name")?;
        self.declares(span, Named::Variant);
        let mut fields = Vec::new();
        if *self.peek() == Tok::LParen {
            let open = self.bump().span;
            while *self.peek() != Tok::RParen {
                let ty = self.type_expr()?;
                // The language server asks what type may be written at `HOLE` (choice 2527), and
                // the name is not written yet.
                let (field, span) = match self.src[ty.span.start..ty.span.end].contains(crate::check::HOLE) && matches!(self.peek(), Tok::Comma | Tok::RParen) {
                    true => (format!("{}Name", crate::check::HOLE), Span::new(ty.span.end, ty.span.end)),
                    false => self.ident("a field name")?,
                };
                self.declares(span, Named::Field);
                fields.push(FieldDecl { public: true, readonly: false, ty, name: field, span, bits: None, align: None, default: None });
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            let close = self.expect(Tok::RParen, "`)`")?;
            if fields.is_empty() {
                return Err(Diag::error(open.to(close), "a variant that carries nothing is written without parentheses")
                    .hint(format!("`{variant}`"))
                    .fix(open.to(close), ""));
            }
        }
        // `Image = 0x2C`: a number, held by a const of the enum's integer type.
        let mut number = None;
        if flags {
            // A flag has a const whether its bits are written or not, and the const sees the
            // flags above it by their names: `All = Read | Write` (choice 2717).
            if !fields.is_empty() {
                return Err(Diag::error(span, "the variants of a `flags enum` carry nothing").note("a flag is one bit of the set: it is there or it is not"));
            }
            let (ty, ty_span) = numbers.expect("a `flags enum` names its integer type");
            let full = format!("{variant}#{}", span.start);
            let ty = TypeExpr { mode: None, holder: None, checked: false, locked: false, atomic: None, raw: 0, vector: false, name: ty.name().to_string(), args: Vec::new(), suffixes: Vec::new(), span: ty_span };
            let mut visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
            visible.extend(variants.iter().map(|above| (above.name.clone(), above.number.clone().expect("every flag has a const"))));
            let init = if self.eat(&Tok::Assign) {
                self.in_const = true;
                let init = self.expr();
                self.in_const = false;
                init?
            } else {
                // A flag with nothing written is the bit after the highest bit of the flags
                // above it, which is found with the consts: a method no program can write.
                next_flag(variants.iter().map(|above| above.name.as_str()), span)
            };
            self.consts_found.push(ConstDecl { public: false, name: full.clone(), name_span: span, ty, init, local: Some(format!("{name}.{variant}")), visible, assert: None });
            number = Some(full);
        } else if *self.peek() == Tok::Assign && union {
            return Err(Diag::error(self.span(), "a union has no numbers: its variants carry data, and an enum's variants stand for numbers")
                .hint(format!("`enum {name} : int`, whose variants carry nothing")));
        } else if *self.peek() == Tok::Assign {
            let assign = self.bump().span;
            let Some((ty, ty_span)) = numbers else {
                let diag = Diag::error(assign, "a variant has a number only in an enum that names the integer type of its numbers").hint(format!("`enum {name} : int`"));
                return Err(match int_at {
                    Some(at) => diag.fix(at, " : int"),
                    None => diag,
                });
            };
            if !fields.is_empty() {
                return Err(Diag::error(span, "a variant with a number carries nothing"));
            }
            let full = format!("{variant}#{}", span.start);
            let ty = TypeExpr { mode: None, holder: None, checked: false, locked: false, atomic: None, raw: 0, vector: false, name: ty.name().to_string(), args: Vec::new(), suffixes: Vec::new(), span: ty_span };
            let visible: Vec<(String, String)> = self.visible.iter().flatten().cloned().collect();
            self.in_const = true;
            let init = self.expr();
            self.in_const = false;
            self.consts_found.push(ConstDecl { public: false, name: full.clone(), name_span: span, ty, init: init?, local: Some(format!("{name}.{variant}")), visible, assert: None });
            number = Some(full);
        }
        if numbers.is_some() && !fields.is_empty() {
            return Err(Diag::error(span, "the variants of an enum with numbers carry nothing")
                .note("a number stands for one variant, and a variant that carries values is more than a number"));
        }
        self.extent(span, member_start);
        variants.push(VariantDecl { name: variant, span, fields, number });
        if *self.peek() == Tok::Comma {
            return Err(Diag::error(self.span(), "variants are separated by line ends, not commas")
                .hint("write each variant on its own line"));
        }
        if *self.peek() != Tok::RBrace {
            self.expect(Tok::Newline, "end of line")?;
        }
        self.skip_newlines();
        Ok(())
    }

    /// The rest of a function after its return type and name. In a struct body the first
    /// parameter may be `this`, `read this` or `ref this`.
    fn func(&mut self, ret: TypeExpr, name: String, name_span: Span, in_struct: bool) -> Res<Func> {
        if !in_struct || !self.catching() {
            return self.func_in(ret, name, name_span, in_struct);
        }
        // A method tells its first mistake as a declaration of its own, whatever its struct told
        // (choice 2519).
        let told = std::mem::replace(&mut self.told, false);
        let from = std::mem::replace(&mut self.unit_from, self.i);
        let found = self.func_in(ret, name, name_span, in_struct);
        let found = found.map_err(|wrong| {
            let span = wrong.span;
            self.record(wrong);
            self.told_by_method = true;
            Diag::error(span, "told by the method")
        });
        self.told = told;
        self.unit_from = from;
        found
    }

    fn func_in(&mut self, ret: TypeExpr, name: String, name_span: Span, in_struct: bool) -> Res<Func> {
        let name_text = name.clone();
        let mut generics = self.type_params(&name_text)?;
        // A method sees the type parameters of its type, and may ask more of them (choice 2818).
        let mut owner_generics: Vec<TypeParam> = match in_struct {
            true => self.owner_generics.iter().map(|param| TypeParam { asked: None, ..param.clone() }).collect(),
            false => Vec::new(),
        };
        // Its own are other names (choice 2813): one name is one type in the whole method.
        if let Some((own, of_type)) = generics.iter().find_map(|own| owner_generics.iter().find(|of_type| of_type.name == own.name).map(|of_type| (own, of_type))) {
            return Err(Diag::error(own.span, format!("`{}` is a type parameter of the type `{name_text}` is written in already", own.name))
                .related(of_type.span, "the type parameter of the type")
                .hint("the method sees it as it is; a type parameter of its own has another name, as `U`"));
        }
        self.expect(Tok::LParen, "`(`")?;
        let mut this = None;
        let mut this_ty = None;
        let mut params: Vec<Param> = Vec::new();
        while *self.peek() != Tok::RParen {
            let start = self.span();
            if let Some(span) = self.ellipsis() {
                return Err(Diag::error(span, "a function of SG takes a fixed count of arguments: only a function of C, declared in an `extern` block, takes `...`")
                    .hint("several values of one type are given as a slice: `read int[] values`"));
            }
            let is_this = |tok: &Tok| matches!(tok, Tok::Ident(word) if word == "this");
            let mode = match self.peek() {
                tok if is_this(tok) => Some(This::Value),
                Tok::Read if is_this(self.peek_at(1)) => Some(This::Read),
                Tok::Ref if is_this(self.peek_at(1)) => Some(This::Ref),
                _ => None,
            };
            if let Some(mode) = mode {
                if mode != This::Value {
                    self.bump();
                }
                let span = start.to(self.bump().span);
                if !in_struct {
                    return Err(Diag::error(span, "`this` can only be a parameter of a method")
                        .hint("a method is written inside the body of its struct, enum or union"));
                }
                if this.is_some() || !params.is_empty() {
                    return Err(Diag::error(span, "`this` must be the first parameter"));
                }
                this = Some(mode);
            } else {
                let mut ty = self.type_expr()?;
                // `read FolderRef this`: `this` with a type, the value that holds the struct.
                if matches!(self.peek(), Tok::Ident(word) if word == "this") {
                    let span = start.to(self.bump().span);
                    if !in_struct {
                        return Err(Diag::error(span, "`this` can only be a parameter of a method")
                            .hint("a method is written inside the body of its struct, enum or union"));
                    }
                    if this.is_some() || !params.is_empty() {
                        return Err(Diag::error(span, "`this` must be the first parameter"));
                    }
                    let mode = match ty.mode.take() {
                        Some(Mode::Read) => This::Read,
                        Some(Mode::Ref) => {
                            return Err(Diag::error(span, "`this` with a type is taken with `read` or as it is, not with `ref`")
                                .hint("`read` lends the value that holds it, and what it holds is changed through that"));
                        }
                        None => This::Value,
                    };
                    this = Some(mode);
                    this_ty = Some(ty);
                } else {
                    // `int answer(void)`, as C writes a function without parameters (#45).
                    if ty.name == "void" && params.is_empty() && ty.suffixes.is_empty() && ty.raw == 0 && ty.mode.is_none() && *self.peek() == Tok::RParen {
                        return Err(Diag::error(ty.span, "a function without parameters has nothing between its parentheses")
                            .hint(format!("`{name_text}()`"))
                            .fix(ty.span, ""));
                    }
                    // The language server asks what type may be written at `HOLE` (choice 2527),
                    // and the name is not written yet.
                    let (name, span) = match self.src[ty.span.start..ty.span.end].contains(crate::check::HOLE) && matches!(self.peek(), Tok::Comma | Tok::RParen) {
                        true => (format!("{}Name", crate::check::HOLE), Span::new(ty.span.end, ty.span.end)),
                        false => self.ident("a parameter name")?,
                    };
                    self.declares(span, Named::Parameter);
                    if self.signature && *self.peek() == Tok::Assign {
                        return Err(Diag::error(self.span(), "a default value in a method of an interface is not in the language yet").note("for now each call through an interface gives every argument"));
                    }
                    let default = match *self.peek() == Tok::Assign {
                        true => Some(self.param_default(&name_text, &name, span, &ty)?),
                        false => None,
                    };
                    // A call leaves arguments out only at its end (choice 1620).
                    if default.is_none() {
                        if let Some(before) = params.iter().rev().find(|param| param.default.is_some()) {
                            return Err(Diag::error(span, format!("`{name}` comes after `{}`, which has a default value, so it needs one too", before.name))
                                .note("a call leaves arguments out only at its end, so the parameters with a default value come last"));
                        }
                    }
                    params.push(Param { ty, name, span, default });
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen, "`)`")?;
        // `from a, b`: where a returned borrow comes from.
        let mut from = Vec::new();
        if matches!(self.peek(), Tok::Ident(word) if word == "from") {
            let first = self.i;
            self.bump();
            self.mark(first, Role::Clause);
            loop {
                let (name, start) = self.ident("the name of a parameter")?;
                let source = match self.eat(&Tok::Dot) {
                    true => Some(self.ident("the name of a source")?.0),
                    false => None,
                };
                from.push(FromItem { name, source, span: Span::new(start.start, self.prev_end()) });
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
        }
        match in_struct {
            // The `where` of a method asks of the type parameters of its type and of its own.
            true => {
                let own = generics.len();
                let mut all: Vec<TypeParam> = owner_generics.drain(..).chain(generics.drain(..)).collect();
                let read = self.conditions(&name_text, &mut all, true);
                generics = all.split_off(all.len() - own);
                owner_generics = all;
                read?
            }
            false => self.conditions(&name_text, &mut generics, false)?,
        }
        // The signature of a method in an interface (choice 2904): the method without its body.
        let body = match self.signature {
            true if *self.peek() == Tok::LBrace => {
                return Err(Diag::error(self.span(), format!("`{name_text}` has a body, and an interface holds only the signature of a method"))
                    .note("each type that names the interface writes the method; what would be the same for all of them is a function that asks for the interface with `where`")
                    .hint(format!("`{}`", self.src[ret.span.start..self.prev_end()].trim())));
            }
            true => Vec::new(),
            false => self.block()?,
        };
        Ok(Func { public: false, is_async: false, yields: false, export: false, ret, name, name_span, this, this_ty, params, from, body, foreign: None, variadic: false, generics, owner_generics, made_of: None })
    }

    /// `<T, U>` after the name of a function: the types each call chooses (choices 2812-2815).
    fn type_params(&mut self, func: &str) -> Res<Vec<TypeParam>> {
        let mut list: Vec<TypeParam> = Vec::new();
        let first = self.i;
        if !self.eat(&Tok::Lt) {
            return Ok(list);
        }
        loop {
            if self.at_word("from") && matches!(self.peek_at(1), Tok::Ident(_)) {
                return Err(Diag::error(self.span(), "a function names where a borrow comes from after its parameters, not among its type parameters")
                    .hint(format!("`{func}(...) from {}`", match self.peek_at(1) { Tok::Ident(name) => name.as_str(), _ => "name" })));
            }
            let (name, span) = self.ident("the name of a type parameter")?;
            if let Some(other) = list.iter().find(|param| param.name == name) {
                return Err(Diag::error(span, format!("`{name}` is written twice among the type parameters of `{func}`")).related(other.span, "the other one"));
            }
            self.declares(span, Named::TypeParameter);
            list.push(TypeParam { name, span, bounds: Vec::new(), clause: None, asked: None });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::Gt, "`>`")?;
        self.mark(first, Role::Type);
        Ok(list)
    }

    /// `where T : IComparable, IHashable` after the parameters of a function, one for each type
    /// parameter that is asked for an interface (choices 2816-2817). A `where` may start a line.
    ///
    /// After the head of a struct too, for its own type parameters; and after the parameters of
    /// a method of a generic struct (`method`), for those of the struct: what the method asks
    /// is added to what the struct asks (choice 2818).
    fn conditions(&mut self, func: &str, generics: &mut [TypeParam], method: bool) -> Res<()> {
        // What the type asked of each type parameter, before its method asks more.
        let asked_by_type: Vec<usize> = generics.iter().map(|param| param.bounds.len()).collect();
        let mut clauses: Vec<Option<Span>> = vec![None; generics.len()];
        loop {
            let mut ahead = 0;
            while *self.peek_at(ahead) == Tok::Newline {
                ahead += 1;
            }
            let at_where = matches!(self.peek_at(ahead), Tok::Ident(word) if word == "where") && matches!(self.peek_at(ahead + 1), Tok::Ident(_));
            if !at_where {
                // `where T : IComparable from a`: where a borrow comes from is said first.
                if clauses.iter().any(Option::is_some) && self.at_word("from") && matches!(self.peek_at(1), Tok::Ident(_)) {
                    return Err(Diag::error(self.span(), "what a returned borrow comes from is written before the `where`")
                        .hint(format!("`{func}(...) from ... where ...`")));
                }
                return Ok(());
            }
            for _ in 0..ahead {
                self.bump();
            }
            let first = self.i;
            let word = self.bump().span;
            self.mark(first, Role::Clause);
            let (name, span) = self.ident("the name of a type parameter")?;
            let Some(place) = generics.iter().position(|param| param.name == name) else {
                let diag = match method {
                    true => Diag::error(span, format!("`{name}` is not a type parameter of `{func}` or of the type it is written in")),
                    false => Diag::error(span, format!("`{name}` is not a type parameter of `{func}`")),
                };
                return Err(match (&*generics, method) {
                    ([], true) => diag.note("the `where` of a method asks an interface of a type parameter of its own or of its type, and neither has one"),
                    ([], false) if self.where_of_type.is_some() => {
                        let word = self.where_of_type.unwrap_or("struct");
                        diag.note(format!("`where` asks an interface of a type parameter, and this {word} has none")).hint(format!("`{word} {func}<{name}> where {name} : IComparable`"))
                    }
                    ([], false) => diag.note("`where` asks an interface of a type parameter, and this function has none").hint(format!("`{func}<{name}>(...) where {name} : IComparable`")),
                    (all, _) => diag.hint(format!("its type parameters: {}", all.iter().map(|param| format!("`{}`", param.name)).collect::<Vec<_>>().join(", "))),
                });
            };
            let param = &mut generics[place];
            if let Some(clause) = clauses[place] {
                return Err(Diag::error(span, format!("`{name}` has a `where` already"))
                    .related(clause, "the other one")
                    .hint(format!("one `where` names every interface of a type parameter: `where {name} : IComparable, IHashable`")));
            }
            self.expect(Tok::Colon, "`:`")?;
            loop {
                let (bound, at) = self.interface_name("the name of an interface")?;
                if let Some(earlier) = param.bounds.iter().position(|(other, _)| *other == bound) {
                    return Err(match earlier < asked_by_type[place] {
                        true => Diag::error(at, format!("`{name}` is `{bound}` in every method: the type asks for it")).related(param.bounds[earlier].1, "asked for here"),
                        false => Diag::error(at, format!("`{bound}` is written twice for `{name}`")),
                    });
                }
                param.bounds.push((bound, at));
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            let clause = Span::new(word.start, self.prev_end());
            clauses[place] = Some(clause);
            param.clause = Some(clause);
            param.asked = Some(span);
        }
    }

    /// `...` as a parameter, taken with its span: `..` and `.` written together.
    fn ellipsis(&mut self) -> Option<Span> {
        if *self.peek() != Tok::DotDot || *self.peek_at(1) != Tok::Dot {
            return None;
        }
        let (first, second) = (self.toks[self.i].span, self.toks[self.i + 1].span);
        if first.end != second.start {
            return None;
        }
        self.bump();
        self.bump();
        Some(first.to(second))
    }

    /// `async` in front of a method, as in front of a function at the top level.
    fn eat_async(&mut self) -> Res<bool> {
        if self.at_word("export") {
            return Err(Diag::error(self.span(), "a method is not called by C: `export` is written on a function at the top level")
                .hint("C reaches a value through the pointer it is given: `export void step(raw void data) { var s = unsafe (ref State)data ... }`"));
        }
        if self.at_word("async") {
            self.bump();
            return Ok(true);
        }
        Ok(false)
    }

    /// `yield` in front of the type of a function or a method: an iterator function. `async`
    /// after it is told of here, as it is refused in front of it.
    fn eat_yield(&mut self) -> Res<bool> {
        if !self.at_word("yield") {
            return Ok(false);
        }
        self.bump();
        if self.at_word("async") {
            return Err(Diag::error(self.span(), "an iterator function is not async").note("`yield` in an async function is not in the language yet").hint("give the items a channel: `async void produce(Channel<long> out)`"));
        }
        Ok(true)
    }

    fn open_brace(&mut self) -> Res<Span> {
        if *self.peek() == Tok::Newline && *self.peek_at(1) == Tok::LBrace {
            return Err(Diag::error(self.toks[self.i + 1].span, "`{` cannot start a new line")
                .hint("put `{` at the end of the previous line"));
        }
        self.expect(Tok::LBrace, "`{`")
    }

    fn block(&mut self) -> Res<Block> {
        self.nest(|parser| parser.block_in())
    }

    fn block_in(&mut self) -> Res<Block> {
        let open = self.open_brace()?;
        let outer = std::mem::replace(&mut self.struct_literals, true);
        self.visible.push(Vec::new());
        self.visible_statics.push(Vec::new());
        let mut stmts = Vec::new();
        self.lines(open, |parser| {
            stmts.push(parser.stmt()?);
            stmts.append(&mut parser.pending);
            if *parser.peek() != Tok::RBrace {
                parser.expect(Tok::Newline, "end of line")?;
            }
            parser.skip_newlines();
            Ok(())
        })?;
        self.struct_literals = outer;
        self.visible.pop();
        self.visible_statics.pop();
        Ok(stmts)
    }

    /// The condition of an `if` or a `while`. `=` after it, or in brackets inside it, is a
    /// comparison written with one `=`.
    fn condition(&mut self) -> Res<Expr> {
        let outer = std::mem::replace(&mut self.condition, true);
        let cond = self.head_expr(false);
        self.condition = outer;
        let cond = cond?;
        if *self.peek() == Tok::Assign {
            return Err(self.assigned_in_condition());
        }
        Ok(cond)
    }

    fn assigned_in_condition(&self) -> Diag {
        Diag::error(self.span(), "an assignment cannot be a condition").hint("comparison is written `==`").fix(self.span(), "==")
    }

    /// The block of an `if` or a `while`. A struct built in its condition, `while p != Point {
    /// x = 3, y = 0 } {`, was read as the block (#24): the error says to put it in brackets.
    fn head_block(&mut self) -> Res<Block> {
        let Some(name) = self.struct_ahead() else { return self.block() };
        let brace = self.i;
        // Read as a try: its mistake is looked at here, not told where it is.
        let block = self.trial(Self::block);
        let misread = match &block {
            Err(diag) => diag.msg == "expected end of line, found `,`",
            Ok(_) => *self.peek() == Tok::LBrace,
        };
        match misread {
            true => Err(self.struct_in_condition(name, brace)),
            false => block,
        }
    }

    /// The span of the type name before the next token, when it is `{` and `name =` follows,
    /// as in a struct built in place: `Point { x = 3`.
    fn struct_ahead(&self) -> Option<Span> {
        if *self.peek() != Tok::LBrace || self.i == 0 || !matches!(self.peek_at(1), Tok::Ident(_)) || *self.peek_at(2) != Tok::Assign {
            return None;
        }
        let Tok::Ident(name) = &self.toks[self.i - 1].tok else { return None };
        if !name.starts_with(|first: char| first.is_ascii_uppercase()) {
            return None;
        }
        let mut first = self.i - 1;
        while first >= 2 && self.toks[first - 1].tok == Tok::Dot && matches!(self.toks[first - 2].tok, Tok::Ident(_)) {
            first -= 2;
        }
        Some(self.toks[first].span.to(self.toks[self.i - 1].span))
    }

    fn struct_in_condition(&self, name: Span, brace: usize) -> Diag {
        let mut depth = 0;
        let mut end = None;
        for token in &self.toks[brace..] {
            match token.tok {
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(token.span);
                        break;
                    }
                }
                Tok::Eof => break,
                _ => {}
            }
        }
        let mut diag = Diag::error(name, "a struct built in a condition is written in brackets, since `{` here starts the block");
        match end {
            Some(end) => {
                let built = &self.src[name.start..end.end];
                diag.span = name.to(end);
                diag.hint(format!("`{}`", self.line_with(name.start, end.end, &format!("({built})")))).fix(name.to(end), format!("({built})"))
            }
            None => diag.hint("`(Point { x = 3, y = 0 })`"),
        }
    }

    /// A condition or range bound: a struct literal must be parenthesized here.
    fn head_expr(&mut self, range_bound: bool) -> Res<Expr> {
        let outer = std::mem::replace(&mut self.struct_literals, false);
        let result = if range_bound { self.binary(BITWISE) } else { self.expr() };
        self.struct_literals = outer;
        result
    }

    /// How many tokens the type written `n` tokens ahead takes: a name, `<...>`, any `*` and
    /// `?`. `None` if no type is written there.
    fn type_len(&self, start: usize) -> Option<usize> {
        let holder = matches!(self.peek_at(start), Tok::Ident(word) if word == "shared" || word == "weak");
        let mut first = if holder { start + 1 } else { start };
        if holder && matches!(self.peek_at(first), Tok::Ident(word) if word == "checked" || word == "locked") {
            first += 1;
        }
        while matches!(self.peek_at(first), Tok::Ident(word) if word == "raw" || word == "atomic") {
            first += 1;
        }
        if matches!(self.peek_at(first), Tok::Ident(word) if word == "vector") && matches!(self.peek_at(first + 1), Tok::Ident(_)) {
            first += 1;
        }
        let mut n;
        if *self.peek_at(first) == Tok::LParen {
            // `(int, string)`, `(int quotient, int remainder)`: two items or more.
            n = first;
            let mut items = 0;
            loop {
                n += 1;
                if matches!(self.peek_at(n), Tok::Read | Tok::Ref) {
                    n += 1;
                }
                n += self.type_len(n)?;
                if matches!(self.peek_at(n), Tok::Ident(_)) {
                    n += 1;
                }
                items += 1;
                match self.peek_at(n) {
                    Tok::Comma => {}
                    Tok::RParen if items > 1 => break,
                    _ => return None,
                }
            }
            n += 1;
        } else {
            if !matches!(self.peek_at(first), Tok::Ident(_)) {
                return None;
            }
            n = first + 1;
            while *self.peek_at(n) == Tok::Dot && matches!(self.peek_at(n + 1), Tok::Ident(_)) {
                n += 2;
            }
        }
        if *self.peek_at(first) != Tok::LParen && *self.peek_at(n) == Tok::Lt {
            loop {
                n += 1;
                if matches!(self.peek_at(n), Tok::Read | Tok::Ref) {
                    n += 1;
                }
                n += self.type_len(n)?;
                match self.peek_at(n) {
                    Tok::Comma => {}
                    Tok::Gt => break,
                    _ => return None,
                }
            }
            n += 1;
        }
        loop {
            match self.peek_at(n) {
                Tok::Star | Tok::Question => n += 1,
                // `int?? count = null` reads as a declaration, which the type then refuses.
                Tok::QuestionQuestion if matches!(self.peek_at(n + 1), Tok::Ident(_)) && *self.peek_at(n + 2) == Tok::Assign => n += 1,
                Tok::LBracket if *self.peek_at(n + 1) == Tok::RBracket => n += 2,
                Tok::LBracket if matches!(self.peek_at(n + 1), Tok::Int(_) | Tok::Ident(_)) && *self.peek_at(n + 2) == Tok::RBracket => n += 3,
                Tok::LBracket if self.type_word(first) => match self.count_len(n) {
                    Some(len) => n += len,
                    None => break,
                },
                _ => break,
            }
        }
        Some(n - start)
    }

    /// Whether the name `n` tokens ahead is one of a type, as far as the parser can tell: a
    /// type of the language written in small letters (`int`, `byte`), or a name that starts with
    /// a capital letter, as the names of types do and those of variables do not.
    fn type_word(&self, n: usize) -> bool {
        match self.peek_at(n) {
            Tok::Ident(word) => Ty::from_name(word).is_some() || word.starts_with(|c: char| c.is_ascii_uppercase()),
            _ => false,
        }
    }

    /// How many tokens `[ ... ]` takes, `n` tokens ahead, when what is inside is more than a
    /// number or a name on one line (`[Rows * Cols]`); `None` otherwise.
    fn count_len(&self, n: usize) -> Option<usize> {
        let mut depth = 0;
        let mut at = n + 1;
        loop {
            match self.peek_at(at) {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::RBracket if depth == 0 => break,
                Tok::RBracket => depth -= 1,
                Tok::Newline | Tok::Eof | Tok::LBrace | Tok::RBrace | Tok::Comma | Tok::Assign => return None,
                _ => {}
            }
            at += 1;
        }
        (at - n > 2).then_some(at - n + 1)
    }

    /// The count of an array written as more than a number or the name of a const, from token
    /// `start` (just after `[`) to the `]`.
    fn count_not_written(&self, start: usize) -> Diag {
        let mut end = self.i;
        while end + 1 < self.toks.len() && !matches!(self.toks[end].tok, Tok::RBracket | Tok::Newline | Tok::Eof) {
            end += 1;
        }
        let span = Span::new(self.toks[start].span.start, self.toks[end.max(start + 1) - 1].span.end);
        let written = &self.src[span.start..span.end];
        Diag::error(span, "the count of an array is a number or the name of a const, not a calculation")
            .hint(format!("give it a name first: `const int Count = {written}`, then `[Count]`"))
    }

    /// The type comes first: `int x = 1`, `Node*? list = null`, `Result<int, E> r = f()`. A
    /// type and then a name is a declaration.
    fn at_declaration(&self) -> bool {
        // `await task` is not a variable `task` of the type `await`, nor `unsafe p[0] = 1` one of
        // the type `unsafe`.
        !self.at_word("await") && !self.at_word("unsafe") && self.type_len(0).is_some_and(|n| matches!(self.peek_at(n), Tok::Ident(_)) && !self.at_cond(n))
    }

    /// Whether the `?` that ends what reads as a type of `n` tokens begins `c ? a : b`
    /// instead: `flag ? x : y`, `flag ? x.y : z`. A name that ends the line, or is followed by
    /// `=`, is declared (`int? x = 1`).
    fn at_cond(&self, n: usize) -> bool {
        *self.peek_at(n - 1) == Tok::Question && !matches!(self.peek_at(n + 1), Tok::Assign | Tok::Newline | Tok::Eof | Tok::RBrace)
    }

    /// `(int a, int b) = ...`: a tuple type whose every item has a name, and then `=`, where it
    /// is written and the names.
    fn named_items(&self) -> Option<(Span, Vec<String>)> {
        let n = self.type_len(0).filter(|n| *self.peek_at(*n) == Tok::Assign)?;
        let (mut names, mut items, mut depth) = (Vec::new(), 1, 0);
        for at in self.i..self.i + n {
            match &self.toks[at].tok {
                Tok::LParen | Tok::Lt | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::Gt | Tok::RBracket => depth -= 1,
                Tok::Comma if depth == 1 => items += 1,
                Tok::Ident(name) if depth == 1 && matches!(self.toks[at + 1].tok, Tok::Comma | Tok::RParen) && matches!(self.toks[at - 1].tok, Tok::Ident(_) | Tok::Gt | Tok::RParen | Tok::RBracket | Tok::Question | Tok::Star) => names.push(name.clone()),
                _ => {}
            }
        }
        (names.len() == items).then(|| (Span::new(self.span().start, self.toks[self.i + n - 1].span.end), names))
    }

    /// Whether a declaration starts here and is followed by `=`.
    fn at_initialized_declaration(&self) -> bool {
        self.at_declaration() && self.type_len(0).is_some_and(|n| *self.peek_at(n + 1) == Tok::Assign)
    }

    /// Whether only line ends stand between here and the `}` that closes the block.
    fn at_block_end(&self) -> bool {
        let mut n = 0;
        while *self.peek_at(n) == Tok::Newline {
            n += 1;
        }
        *self.peek_at(n) == Tok::RBrace
    }

    fn stmt(&mut self) -> Res<Stmt> {
        match self.stmt_or_tail(Tail::Never)? {
            Ok(stmt) => Ok(stmt),
            Err(_) => unreachable!("a tail expression is only read when asked for"),
        }
    }

    /// A statement, or an expression that is the value of a `match` arm (see `Tail`).
    fn stmt_or_tail(&mut self, tail: Tail) -> Res<Result<Stmt, Expr>> {
        let tail_ok = |parser: &Self| match tail {
            Tail::Never => false,
            Tail::LastLine => parser.at_block_end(),
            Tail::Always => true,
        };
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Var if *self.peek_at(1) == Tok::LParen => {
                self.bump();
                self.unpack()?
            }
            // `(int a, int b) = pair`, as C# writes it: the items are named with `var`.
            Tok::LParen if self.named_items().is_some() => {
                let (at, names) = self.named_items().expect("tested above");
                return Err(Diag::error(at, "the items of a tuple are named with `var`, and take their types from it").hint_fix(at, format!("var ({})", names.join(", "))));
            }
            Tok::Var => {
                self.bump();
                let (name, name_span) = self.ident("a variable name")?;
                self.declares(name_span, Named::Variable);
                self.expect(Tok::Assign, "`=`")?;
                let init = self.declared_value(&name)?;
                StmtKind::Let { ty: None, name, name_span, init, unpack: None }
            }
            Tok::If => self.if_stmt()?,
            Tok::While => {
                self.bump();
                let cond = self.condition()?;
                let body = self.head_block()?;
                StmtKind::While { cond, body, after: Vec::new(), label: None }
            }
            Tok::For => {
                self.bump();
                // `for (k, v) in map` (choice 2749): the loop names what it is given.
                if *self.peek() == Tok::LParen {
                    return Err(Diag::error(self.span(), "a `for` has one loop variable, and takes no tuple apart")
                        .note("an item of a map is an entry: `entry.key` and `entry.value`")
                        .hint("name the item, and take it apart in the loop: `for item in xs { var (a, b) = item ... }`"));
                }
                let (var, var_span) = self.ident("a loop variable")?;
                self.declares(var_span, Named::Variable);
                if *self.peek() == Tok::Comma {
                    return Err(self.two_loop_names(&var));
                }
                self.expect(Tok::In, "`in`")?;
                if let Some((from, to)) = self.reversed_range()? {
                    let body = self.block()?;
                    StmtKind::For { var, var_span, from, to, body, reversed: true, label: None }
                } else {
                    let mark = self.i;
                    let mut from = self.head_expr(true)?;
                    // What goes over is read up to `..`, which binds more loosely than a
                    // comparison; anything else is read whole, as an `if` reads its condition
                    // (`for x in c ? a : b {`).
                    if matches!(self.peek(), Tok::Question | Tok::QuestionQuestion | Tok::AndAnd | Tok::OrOr | Tok::Eq | Tok::Ne | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge | Tok::Is) {
                        self.i = mark;
                        from = self.head_expr(false)?;
                    }
                    if *self.peek() == Tok::DotDotEq {
                        let eq = self.bump().span;
                        let diag = Diag::error(eq, "`..=` is written only in a pattern; a `for` goes up to its end, without it");
                        let to = self.trial(|parser| parser.head_expr(true)).ok().filter(|to| written_plain(to) && *self.peek() == Tok::LBrace);
                        return Err(match to {
                            Some(to) => {
                                let (from, end) = (&self.src[from.span.start..from.span.end], one_past(self.src, &to));
                                diag.hint(format!("`for {var} in {from}..{end}`")).fix(eq.to(to.span), format!("..{end}"))
                            }
                            None => diag.hint("`for i in a..b + 1`"),
                        });
                    }
                    if self.eat(&Tok::DotDot) {
                        let to = self.head_expr(true)?;
                        let body = self.block()?;
                        StmtKind::For { var, var_span, from, to, body, reversed: false, label: None }
                    } else {
                        let body = self.block()?;
                        StmtKind::ForEach { var, var_span, iter: from, body, by: None, label: None, over: None }
                    }
                }
            }
            // `read folder as f { ... }`; anything else that starts with `read` or `ref` is read
            // again as an expression.
            Tok::Read | Tok::Ref if self.as_block_ahead() => {
                let mutable = self.bump().tok == Tok::Ref;
                let value = self.head_expr(false)?;
                self.bump();
                let (name, name_span) = self.ident("a name for what is opened")?;
                self.declares(name_span, Named::Variable);
                let body = self.block()?;
                StmtKind::As { mutable, value, name, name_span, body }
            }
            // `read int[] part = read xs`: a variable takes a borrow from its value, not from a
            // word in its type (#37).
            Tok::Read | Tok::Ref if self.type_len(1).is_some_and(|n| matches!(self.peek_at(n + 1), Tok::Ident(_)) && *self.peek_at(n + 2) == Tok::Assign) => {
                let word = if self.bump().tok == Tok::Ref { "ref" } else { "read" };
                let ty = self.type_expr()?;
                let (name, _) = self.ident("a variable name")?;
                self.bump();
                let init = self.expr()?;
                let (ty_text, init_text) = (&self.src[ty.span.start..ty.span.end], &self.src[init.span.start..init.span.end]);
                let hint = match init_text.strip_prefix(word).is_some_and(|rest| rest.starts_with(' ')) {
                    true => format!("`var {name} = {init_text}` borrows"),
                    false => format!("`{ty_text} {name} = {init_text}` keeps a value of its own; `var {name} = {word} ...` borrows one"),
                };
                return Err(Diag::error(Span::new(start.start, ty.span.end), format!("a variable is not declared with `{word}` in its type; it borrows when its value is a borrow")).hint(hint));
            }
            // `lock total as c { ... }`, `lock a as x, b as y { ... }`, `lock q as x when c { ... }`
            Tok::Ident(word) if word == "lock" => self.lock_stmt(false)?,
            // `await lock q as x when c { ... }`, in an async function.
            Tok::Ident(word) if word == "await" && matches!(self.peek_at(1), Tok::Ident(next) if next == "lock") => {
                self.bump();
                self.lock_stmt(true)?
            }
            // `const int Size = 64`: seen from here to the end of the block.
            Tok::Ident(word) if word == "const" => {
                let mut decl = self.const_decl()?;
                if decl.assert.is_some() {
                    // No name to be seen: what it checks is checked with the consts.
                    let (name, name_span) = (decl.name.clone(), decl.name_span);
                    decl.local = Some(name.clone());
                    self.consts_found.push(decl);
                    return Ok(Ok(Stmt { kind: StmtKind::Const { name: name.clone(), name_span, full: name }, span: Span::new(start.start, self.prev_end()) }));
                }
                let written = std::mem::take(&mut decl.name);
                let full = format!("{written}#{}", decl.name_span.start);
                decl.name = full.clone();
                decl.local = Some(written.clone());
                let name_span = decl.name_span;
                self.consts_found.push(decl);
                self.visible.last_mut().expect("a statement is inside a block").push((written.clone(), full.clone()));
                StmtKind::Const { name: written, name_span, full }
            }
            // `static int Hits = ...`: one value for the whole program, its name seen from here to
            // the end of the block.
            Tok::Ident(word) if word == "static" => {
                let (mut decl, mut init) = self.static_decl()?;
                let written = std::mem::take(&mut decl.name);
                let full = format!("{written}#{}", decl.name_span.start);
                decl.name = full.clone();
                decl.init = static_init(&full);
                init.name = decl.init.clone();
                decl.local = Some(written.clone());
                let name_span = decl.name_span;
                self.statics_found.push((decl, init));
                self.visible_statics.last_mut().expect("a statement is inside a block").push((written.clone(), full.clone()));
                StmtKind::Static { name: written, name_span, full }
            }
            // `unsafe { ... }`; `unsafe` in front of a value is read as an expression.
            Tok::Ident(word) if word == "unsafe" && *self.peek_at(1) == Tok::LBrace => {
                self.bump();
                StmtKind::Unsafe(self.block()?)
            }
            Tok::Return => {
                self.bump();
                if matches!(self.peek(), Tok::Newline | Tok::RBrace | Tok::Eof) {
                    StmtKind::Return(None)
                } else {
                    StmtKind::Return(Some(self.expr()?))
                }
            }
            // `yield x`: gives `x` to a round of the `for` that goes over this function.
            Tok::Ident(word) if word == "yield" => {
                let word = self.bump().span;
                if matches!(self.peek(), Tok::Newline | Tok::RBrace | Tok::Eof) {
                    return Err(Diag::error(word, "`yield` gives a value").note("an iterator function ends where its body ends, or at a `return`").hint("`yield x`"));
                }
                StmtKind::Yield(self.expr()?)
            }
            Tok::Break => {
                self.bump();
                let label = self.loop_named()?;
                self.no_value_after("break")?;
                StmtKind::Break(label)
            }
            Tok::Continue => {
                self.bump();
                let label = self.loop_named()?;
                self.no_value_after("continue")?;
                StmtKind::Continue(label)
            }
            // `outer: for ...`, `outer: while ...`: a loop with a name, which `break outer` and
            // `continue outer` leave or go on with from a loop inside it.
            Tok::Ident(_) if *self.peek_at(1) == Tok::Colon => {
                let (name, span) = self.ident("the name of a loop")?;
                let colon = self.i;
                self.bump();
                self.mark(colon, Role::Label);
                if !matches!(self.peek(), Tok::For | Tok::While) {
                    return Err(self.unexpected("`for` or `while`").note("a name followed by `:` names the loop after it: `outer: for i in 0..n { ... }`"));
                }
                let mut stmt = self.stmt()?;
                let label = Some(Label { name, span });
                match &mut stmt.kind {
                    StmtKind::While { label: named, .. } | StmtKind::For { label: named, .. } | StmtKind::ForEach { label: named, .. } => *named = label,
                    _ => unreachable!("a `for` or a `while` was read"),
                }
                stmt.span = start.to(stmt.span);
                return Ok(Ok(stmt));
            }
            Tok::Match => {
                let expr = self.match_expr()?;
                if tail_ok(self) {
                    return Ok(Err(expr));
                }
                StmtKind::Expr(expr)
            }
            Tok::Else => {
                let diag = Diag::error(start, "`else` cannot start a new line").hint("put `else` on the same line as `}`: `} else {`");
                // The `}` it follows ends the line before.
                let before = self.src[..start.start].trim_end();
                return Err(match before.ends_with('}') {
                    true => diag.fix(Span::new(before.len(), start.start), " "),
                    false => diag,
                });
            }
            Tok::AndAnd | Tok::OrOr | Tok::Plus | Tok::Star | Tok::Slash | Tok::Percent | Tok::Eq | Tok::Ne
            | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge | Tok::QuestionQuestion | Tok::Question | Tok::Colon | Tok::Amp | Tok::Pipe | Tok::Caret | Tok::Shl => {
                let text = self.peek().describe();
                // `++count`
                if *self.peek() == Tok::Plus && *self.peek_at(1) == Tok::Plus {
                    if let Tok::Ident(name) = self.peek_at(2) {
                        let written = format!("{name} += 1");
                        let named = self.toks[self.i + 2].span;
                        return Err(Diag::error(start, format!("a line cannot start with {text}")).hint(format!("there is no `++`: `{written}`")).fix(start.to(named), written));
                    }
                }
                return Err(Diag::error(start, format!("a line cannot start with {text}"))
                    .hint(format!("the statement ended on the previous line; to continue it, put {text} at the end of that line")));
            }
            Tok::Ident(word) if word == "test" && self.at_test() => {
                return Err(Diag::error(start, "a test is written at the top level of the file, not inside a function"));
            }
            _ if self.at_declaration() && (tail == Tail::Never || self.at_initialized_declaration()) => {
                let ty = self.type_expr()?;
                let (name, name_span) = self.ident("a variable name")?;
                self.declares(name_span, Named::Variable);
                if *self.peek() != Tok::Assign {
                    let written = &self.src[ty.span.start..ty.span.end];
                    return Err(self
                        .unexpected("`=`")
                        .hint(format!("a variable is declared with an initial value: `{written} {name} = ...`")));
                }
                self.bump();
                let init = self.declared_value(&name)?;
                StmtKind::Let { ty: Some(ty), name, name_span, init, unpack: None }
            }
            _ => {
                let expr = self.expr()?;
                if let Some(op) = assign_op(self.peek()) {
                    if let ExprKind::Unsafe(target) = &expr.kind {
                        let text = &self.src[target.span.start..target.span.end];
                        return Err(Diag::error(expr.span, "`unsafe` in front of a value is for reading it; a write is a statement")
                            .hint(format!("write it inside a block: `unsafe {{ {text} = ... }}`")));
                    }
                    // `p?.x = 5`: `?.` reads (the `match` it is read as is no place).
                    if let ExprKind::Match { subject, arms, .. } = &expr.kind {
                        if matches!(arms.get(1).map(|arm| &arm.pattern.kind), Some(PatternKind::Bind(held)) if held.starts_with(OR_NULL)) {
                            let (tested, plain) = (self.src[subject.span.start..subject.span.end].to_string(), self.src[expr.span.start..expr.span.end].replace("?.", "."));
                            let (at, sign) = (expr.span, op.map_or("=".to_string(), |op| format!("{}=", op.symbol())));
                            self.bump();
                            let value = self.expr()?;
                            let value = &self.src[value.span.start..value.span.end];
                            return Err(Diag::error(at, "`?.` only reads: a field is written through a value that is there")
                                .hint(format!("test it first: `if {tested} is not null {{ {plain} {sign} {value} }}`")));
                        }
                    }
                    if !expr.is_place() {
                        let diag = Diag::error(expr.span, "the left side of an assignment must be a variable, a field or an item");
                        // `counts.getOrAdd(word, 0) += 1`: what a call lends is written through a name.
                        return Err(match &expr.kind {
                            ExprKind::Method { .. } | ExprKind::Call { .. } => {
                                let text = &self.src[expr.span.start..expr.span.end];
                                diag.hint(format!("a call is not a place to write to; if it gives a `ref`, write through a variable: `var slot = {text}`, then `slot {}= ...`", op.map_or("", |op| op.symbol())))
                            }
                            // `(a, b) = (b, a)` (choice 2749): each place is written on its own.
                            ExprKind::Tuple(items) => {
                                let names: Vec<&str> = items.iter().map(|item| &self.src[item.span.start..item.span.end]).collect();
                                let diag = diag.note("a tuple is a value, not a list of places: each place is given its value on its own line");
                                match names.as_slice() {
                                    [a, b] => diag.hint(format!("to exchange two values: `swap(ref {a}, ref {b})`; new names for the items of a tuple: `var ({a}, {b}) = ...`")),
                                    _ => diag.hint(format!("new names for the items of a tuple: `var ({}) = ...`", names.join(", "))),
                                }
                            }
                            _ => diag,
                        });
                    }
                    self.bump();
                    let value = self.expr()?;
                    match (&expr.kind, op) {
                        (ExprKind::Var(name), None) if name == "_" => StmtKind::Discard(value),
                        _ => StmtKind::Assign { target: expr, op, value, through: false },
                    }
                } else if tail_ok(self) {
                    return Ok(Err(expr));
                } else if is_statement(&expr) {
                    StmtKind::Expr(expr)
                } else if self.src[expr.span.start..expr.span.end].contains(crate::check::HOLE) {
                    // The language server asks what may be written at `p.` (choice 2527): the
                    // checker reads what is in front, and tells that the value is not used.
                    StmtKind::Expr(expr)
                } else if let ExprKind::Cond { cond, .. } = &expr.kind {
                    let text = &self.src[cond.span.start..cond.span.end];
                    return Err(Diag::error(expr.span, "`?:` gives a value; it is not a statement")
                        .hint(format!("to do one thing or the other, write an `if`: `if {text} {{ ... }} else {{ ... }}`")));
                } else {
                    let diag = Diag::error(expr.span, "the value of this expression is not used");
                    // `count--` with a call on the next line reads as `count - -call()`.
                    if let ExprKind::Binary(BinOp::Sub, left, right) = &expr.kind {
                        if matches!(right.kind, ExprKind::Unary(UnOp::Neg, _)) && self.src[left.span.end..].trim_start().starts_with("--") {
                            let name = &self.src[left.span.start..left.span.end];
                            let signs = self.src[left.span.end..].find("--").map_or(left.span.end, |at| left.span.end + at + 2);
                            let written = format!("{name} -= 1");
                            return Err(diag.hint(format!("there is no `--`: `{written}`")).fix(Span::new(left.span.start, signs), written));
                        }
                    }
                    return Err(diag.hint("only a call, an assignment or a declaration can be a statement"));
                }
            }
        };
        Ok(Ok(Stmt { kind, span: Span::new(start.start, self.prev_end()) }))
    }

    /// Whether `read x as name {` starts here: the word `as` follows the value.
    /// The name after `break` or `continue`, if one is written on the same line.
    /// `if c { a } else { b }`, each part on the line of the `if`, written as `c ? a : b`.
    fn if_as_value(&self) -> Option<String> {
        let tok = |at: usize| self.toks.get(at).map_or(&Tok::Eof, |token| &token.tok);
        let text = |from: usize, to: usize| self.src[self.toks[from].span.start..self.toks[to].span.end].trim().to_string();
        // The text between the `{` at `at` and its `}`, with no line end, and where it ends.
        let braced = |at: usize| -> Option<(String, usize)> {
            if *tok(at) != Tok::LBrace {
                return None;
            }
            let mut depth = 0;
            for end in at.. {
                match tok(end) {
                    Tok::LBrace => depth += 1,
                    Tok::RBrace => {
                        depth -= 1;
                        if depth == 0 {
                            return (end > at + 1).then(|| (text(at + 1, end - 1), end + 1));
                        }
                    }
                    Tok::Newline | Tok::Eof => return None,
                    _ => {}
                }
            }
            None
        };
        let mut open = self.i + 1;
        let mut depth = 0;
        loop {
            match tok(open) {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::LBrace if depth == 0 => break,
                Tok::Newline | Tok::Eof => return None,
                _ => {}
            }
            open += 1;
        }
        if open == self.i + 1 {
            return None;
        }
        let cond = text(self.i + 1, open - 1);
        let (then, after) = braced(open)?;
        if *tok(after) != Tok::Else {
            return None;
        }
        let (els, _) = braced(after + 1)?;
        Some(format!("`{cond} ? {then} : {els}`"))
    }

    /// `for i, x in read xs {`: a `for` has one name; the positions are a range (#24).
    fn two_loop_names(&self, var: &str) -> Diag {
        let diag = Diag::error(self.span(), "a `for` has one loop variable");
        let over = (|| {
            let at = (self.i..self.toks.len()).find(|&at| matches!(self.toks[at].tok, Tok::In | Tok::LBrace | Tok::Newline | Tok::Eof))?;
            if self.toks[at].tok != Tok::In {
                return None;
            }
            let mut first = at + 1;
            if matches!(self.toks.get(first)?.tok, Tok::Read | Tok::Ref) {
                first += 1;
            }
            let last = (first..self.toks.len()).find(|&end| matches!(self.toks[end].tok, Tok::LBrace | Tok::Newline | Tok::Eof))?;
            (last > first && self.toks[last].tok == Tok::LBrace).then(|| self.src[self.toks[first].span.start..self.toks[last - 1].span.end].to_string())
        })();
        match over {
            Some(over) if over.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.') => {
                diag.hint(format!("with the positions: `for {var} in 0..{over}.length()`, and the item is `{over}[{var}]`"))
            }
            _ => diag.hint(format!("with the positions: `for {var} in 0..xs.length()`, and the item is `xs[{var}]`")),
        }
    }

    /// `break 5`: a loop gives no value (#24).
    fn no_value_after(&self, word: &str) -> Res<()> {
        if !self.starts_value() && !matches!(self.peek(), Tok::Minus) {
            return Ok(());
        }
        let diag = Diag::error(self.span(), format!("`{word}` takes no value"));
        Err(match word {
            "break" => diag.hint("set a variable before the `break`, or put the loop in a function of its own and `return` the value"),
            _ => diag,
        })
    }

    fn loop_named(&mut self) -> Res<Option<Label>> {
        if !matches!(self.peek(), Tok::Ident(_)) {
            return Ok(None);
        }
        let (name, span) = self.ident("the name of a loop")?;
        Ok(Some(Label { name, span }))
    }

    /// `(a..b).reversed()` at the head of a `for`: the range, gone over from its end down.
    /// Anything else in front of `{` is left to be read as before.
    fn reversed_range(&mut self) -> Res<Option<(Expr, Expr)>> {
        if *self.peek() != Tok::LParen {
            return Ok(None);
        }
        let at = self.i;
        self.bump();
        let from = match self.trial(|parser| parser.head_expr(true)) {
            Ok(from) if *self.peek() == Tok::DotDot => from,
            _ => {
                self.i = at;
                return Ok(None);
            }
        };
        self.bump();
        let to = self.head_expr(true)?;
        let open = self.span();
        self.expect(Tok::RParen, "`)`")?;
        let reversed = *self.peek() == Tok::Dot && matches!(self.peek_at(1), Tok::Ident(word) if word == "reversed") && *self.peek_at(2) == Tok::LParen && *self.peek_at(3) == Tok::RParen;
        // A range being written where the language server asks what goes there (choice 2527)
        // is read before its `.reversed()` is.
        if !reversed && self.src[from.span.start..to.span.end].contains(crate::check::HOLE) {
            return Ok(Some((from, to)));
        }
        if !reversed {
            return Err(Diag::error(open.to(self.span()), "a range in brackets is gone over with `.reversed()`")
                .hint("`for i in (0..n).reversed()` goes from `n - 1` down to `0`; `for i in 0..n` goes up, with no brackets"));
        }
        for _ in 0..4 {
            self.bump();
        }
        Ok(Some((from, to)))
    }

    /// `lock a as x, b as y when c { ... }`, from the word `lock`; `when c` may be left out.
    fn lock_stmt(&mut self, awaited: bool) -> Res<StmtKind> {
        self.bump();
        // `lock (read token) queue as q when ...`: a token in parentheses, as `select` takes
        // one. `lock (queue) as q` is a value in parentheses, followed by `as`.
        let mut token = None;
        if *self.peek() == Tok::LParen {
            let at = self.i;
            self.bump();
            let inner = self.bracketed(|p| p.expr())?;
            self.expect(Tok::RParen, "`)`")?;
            match self.peek() {
                Tok::Ident(word) if word == "as" => self.i = at,
                _ => token = Some(Box::new(inner)),
            }
        }
        let mut items = Vec::new();
        loop {
            let value = self.head_expr(false)?;
            if !matches!(self.peek(), Tok::Ident(word) if word == "as") {
                return Err(self.unexpected("`as` and a name for what is locked").hint("`lock total as c { c += 1 }`"));
            }
            self.bump();
            let (name, name_span) = self.ident("a name for what is locked")?;
            self.declares(name_span, Named::Variable);
            items.push(LockItem { value, name, name_span });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        let when = match self.peek() {
            Tok::Ident(word) if word == "when" => {
                self.bump();
                Some(Box::new(self.head_expr(false)?))
            }
            _ => None,
        };
        let body = self.block()?;
        // `cancelled { ... }` after the block of a `lock` given a token: a word only there.
        let cancelled = match (&token, self.peek()) {
            (Some(_), Tok::Ident(word)) if word == "cancelled" && *self.peek_at(1) == Tok::LBrace => {
                self.bump();
                Some(self.block()?)
            }
            _ => None,
        };
        Ok(StmtKind::Lock { items, when, awaited, body, token, cancelled })
    }

    fn as_block_ahead(&mut self) -> bool {
        let at = self.i;
        self.bump();
        let found = self.trial(|parser| parser.head_expr(false)).is_ok() && matches!(self.peek(), Tok::Ident(word) if word == "as");
        self.i = at;
        found
    }

    /// `match subject { pattern [when condition] => body ... }`: one arm per line.
    fn match_expr(&mut self) -> Res<Expr> {
        let start = self.bump().span;
        let subject = self.head_expr(false)?;
        self.open_brace()?;
        let outer = std::mem::replace(&mut self.struct_literals, true);
        let mut arms = Vec::new();
        self.skip_newlines();
        while *self.peek() != Tok::RBrace {
            if *self.peek() == Tok::Eof {
                return Err(self.unexpected("`}`"));
            }
            let arm_start = self.span();
            let pattern = self.pattern(false)?;
            let guard = if matches!(self.peek(), Tok::Ident(word) if word == "when") {
                self.bump();
                Some(self.expr()?)
            } else {
                None
            };
            self.expect(Tok::FatArrow, "`=>`")?;
            let (body, value) = match self.peek() {
                Tok::LBrace => self.arm_block()?,
                _ => match self.stmt_or_tail(Tail::Always)? {
                    Ok(stmt) => (std::iter::once(stmt).chain(self.pending.drain(..)).collect(), None),
                    Err(value) => (Vec::new(), Some(value)),
                },
            };
            arms.push(Arm { pattern, guard, body, value, span: Span::new(arm_start.start, self.prev_end()) });
            if *self.peek() == Tok::Comma {
                return Err(Diag::error(self.span(), "arms are separated by line ends, not commas")
                    .hint("write each arm on its own line"));
            }
            if *self.peek() != Tok::RBrace {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
        }
        self.bump();
        self.struct_literals = outer;
        let span = Span::new(start.start, self.prev_end());
        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Match { subject: Box::new(subject), arms, borrowed: false }, span })
    }

    /// Whether the word `select` at `at` tokens from here starts a `select`: `{` follows it,
    /// or a token in brackets and then `{`. Where `{` would start the block of an `if`, a
    /// `while`, a `for` or a `match`, the word is a name.
    fn at_select(&self, at: usize) -> bool {
        if !self.struct_literals {
            return false;
        }
        match self.peek_at(at + 1) {
            Tok::LBrace => true,
            Tok::LParen => {
                let mut depth = 0usize;
                let mut n = at + 1;
                loop {
                    match self.peek_at(n) {
                        Tok::LParen => depth += 1,
                        Tok::RParen => {
                            depth -= 1;
                            if depth == 0 {
                                return *self.peek_at(n + 1) == Tok::LBrace;
                            }
                        }
                        Tok::Eof => return false,
                        _ => {}
                    }
                    n += 1;
                }
            }
            _ => false,
        }
    }

    /// `select [(token)] { arm => body ... }`, from the word `select` (`start` is where the
    /// expression starts, at `await` when it is written). An arm is `ended`, `cancelled`, a
    /// call with `as name` (a receive) or a call without it (a send); the checker sees that
    /// each call is the one it should be.
    fn select_expr(&mut self, start: Span) -> Res<Expr> {
        self.bump();
        let token = match *self.peek() == Tok::LParen {
            true => {
                self.bump();
                let token = self.bracketed(|p| p.expr())?;
                self.expect(Tok::RParen, "`)`")?;
                Some(Box::new(token))
            }
            false => None,
        };
        self.open_brace()?;
        let outer = std::mem::replace(&mut self.struct_literals, true);
        let mut arms = Vec::new();
        self.skip_newlines();
        while *self.peek() != Tok::RBrace {
            if *self.peek() == Tok::Eof {
                return Err(self.unexpected("`}`"));
            }
            let arm_start = self.span();
            let op = match self.peek() {
                Tok::Ident(word) if (word == "ended" || word == "cancelled") && *self.peek_at(1) == Tok::FatArrow => {
                    let ended = word == "ended";
                    self.bump();
                    if ended { SelectOp::Ended } else { SelectOp::Cancelled }
                }
                _ => {
                    let call = self.expr()?;
                    match self.at_word("as") {
                        true => {
                            self.bump();
                            let (name, name_span) = self.ident("a name for the item received, or `_`")?;
                            self.declares(name_span, Named::Variable);
                            SelectOp::Receive { call, name, name_span }
                        }
                        false => SelectOp::Send { call, kept: false },
                    }
                }
            };
            if matches!(self.peek(), Tok::Ident(word) if word == "when") {
                return Err(Diag::error(self.span(), "an arm of a `select` has no condition")
                    .note("an arm whose channel has ended is never chosen, so none needs to be turned off by hand"));
            }
            self.expect(Tok::FatArrow, "`=>`")?;
            let (body, value) = match self.peek() {
                Tok::LBrace => self.arm_block()?,
                _ => match self.stmt_or_tail(Tail::Always)? {
                    Ok(stmt) => (vec![stmt], None),
                    Err(value) => (Vec::new(), Some(value)),
                },
            };
            arms.push(SelectArm { op, body, value, span: Span::new(arm_start.start, self.prev_end()) });
            if *self.peek() == Tok::Comma {
                return Err(Diag::error(self.span(), "arms are separated by line ends, not commas")
                    .hint("write each arm on its own line"));
            }
            if *self.peek() != Tok::RBrace {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
        }
        self.bump();
        self.struct_literals = outer;
        let span = Span::new(start.start, self.prev_end());
        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Select { arms, token, awaited: false }, span })
    }

    /// The block of a `match` arm: statements, and the last line may be the value.
    fn arm_block(&mut self) -> Res<(Block, Option<Expr>)> {
        self.open_brace()?;
        let outer = std::mem::replace(&mut self.struct_literals, true);
        self.visible.push(Vec::new());
        self.visible_statics.push(Vec::new());
        let mut stmts = Vec::new();
        let mut value = None;
        self.skip_newlines();
        while *self.peek() != Tok::RBrace {
            if *self.peek() == Tok::Eof {
                return Err(self.unexpected("`}`"));
            }
            match self.stmt_or_tail(Tail::LastLine)? {
                Ok(stmt) => {
                    stmts.push(stmt);
                    stmts.append(&mut self.pending);
                }
                Err(expr) => value = Some(expr),
            }
            if *self.peek() != Tok::RBrace {
                self.expect(Tok::Newline, "end of line")?;
            }
            self.skip_newlines();
        }
        self.bump();
        self.struct_literals = outer;
        self.visible.pop();
        self.visible_statics.pop();
        Ok((stmts, value))
    }

    /// `Circle(r)`, `Rect(w, _)`, `Add(Number(a), _)`, `Empty`, `"if"`, `42`, `_`, `var other`.
    /// `is_test`: after `is`, where `||` may follow the pattern as the operator.
    fn pattern(&mut self, is_test: bool) -> Res<Pattern> {
        self.alternatives(false, is_test)
    }

    /// `Add(_, _) or Multiply(_, _)`: one pattern, or several joined by `or`.
    fn alternatives(&mut self, inside: bool, is_test: bool) -> Res<Pattern> {
        let first = self.ranged(inside)?;
        let start = first.span.start;
        let mut list = vec![first];
        loop {
            match self.peek() {
                Tok::Or => {
                    self.bump();
                    self.skip_newlines();
                    list.push(self.ranged(inside)?);
                }
                Tok::Pipe => return Err(self.joined_wrong("|")),
                Tok::OrOr if !is_test => return Err(self.joined_wrong("||")),
                _ => break,
            }
        }
        if list.len() == 1 {
            return Ok(list.pop().expect("one pattern"));
        }
        Ok(Pattern { kind: PatternKind::Or(list), span: Span::new(start, self.prev_end()) })
    }

    /// `'+' | '-'` or `'+' || '-'` in a pattern.
    fn joined_wrong(&self, written: &str) -> Diag {
        Diag::error(self.span(), format!("patterns are joined with `or`, not `{written}`"))
            .note("`|` and `||` are operators on values; a pattern is not a value: `'+' or '-'`")
            .hint_fix(self.span(), "or")
    }

    /// A pattern, or a range of numbers or characters: `'a'..='z'`, `0..=9`.
    fn ranged(&mut self, inside: bool) -> Res<Pattern> {
        let low = self.pattern_at(inside)?;
        let end = |pattern: &Pattern| match pattern.kind {
            PatternKind::Int(value) => Some(value.to_string()),
            PatternKind::Char(value) => Some(format!("'{}'", value.escape_default())),
            _ => None,
        };
        match self.peek() {
            Tok::DotDotEq => {}
            Tok::DotDot => {
                let diag = Diag::error(self.span(), "a range in a pattern takes its last value too, and is written with `..=`");
                let Some(first) = end(&low) else { return Err(diag) };
                return Err(match self.peek_at(1) {
                    Tok::Int(last) => diag.hint(format!("`{first}..={last}`")).fix(self.span(), "..="),
                    Tok::Char(last) => diag.hint(format!("`{first}..='{}'`", last.escape_default())).fix(self.span(), "..="),
                    _ => diag,
                });
            }
            _ => return Ok(low),
        }
        let dots = self.bump().span;
        if end(&low).is_none() {
            return Err(Diag::error(low.span.to(dots), "a range in a pattern goes from a number or a character to another"));
        }
        // `0..=int.MaxValue`: a constant is not an end of a range yet.
        if let (Tok::Ident(owner), Tok::Dot, Tok::Ident(name)) = (self.peek(), self.peek_at(1), self.peek_at(2)) {
            let span = self.span().to(self.toks[self.i + 2].span);
            return Err(Diag::error(span, "a range in a pattern ends with a number or a character")
                .note(format!("a constant such as `{owner}.{name}` is not an end of a range yet; write its number")));
        }
        let high = self.pattern_at(inside)?;
        if end(&high).is_none() {
            return Err(Diag::error(high.span, "a range in a pattern ends with a number or a character"));
        }
        let span = low.span.to(high.span);
        Ok(Pattern { kind: PatternKind::Range(Box::new(low), Box::new(high)), span })
    }

    /// A pattern; `inside` is true within the parentheses of a variant, where a name alone
    /// takes the value.
    fn pattern_at(&mut self, inside: bool) -> Res<Pattern> {
        self.nest(|parser| parser.pattern_at_in(inside))
    }

    fn pattern_at_in(&mut self, inside: bool) -> Res<Pattern> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Var if inside => {
                self.bump();
                let (name, span) = self.ident("a variable name")?;
                return Err(Diag::error(start.to(span), "inside the parentheses a name alone takes the value; `var` is not written there").hint_fix(start.to(span), name));
            }
            Tok::Var => {
                self.bump();
                let (name, span) = self.ident("a variable name")?;
                self.declares(span, Named::Variable);
                PatternKind::Bind(name)
            }
            Tok::Ident(word) if word == "_" => {
                self.bump();
                PatternKind::Wildcard
            }
            Tok::Null => {
                self.bump();
                PatternKind::Null
            }
            Tok::True | Tok::False => PatternKind::Bool(self.bump().tok == Tok::True),
            Tok::Char(value) => {
                self.bump();
                PatternKind::Char(value)
            }
            Tok::Int(_) | Tok::Float(_) | Tok::Minus => {
                let negative = self.eat(&Tok::Minus);
                if let Tok::Float(_) = self.peek() {
                    let span = start.to(self.span());
                    return Err(Diag::error(span, "a fractional number cannot be a pattern")
                        .note("two fractional numbers are seldom exactly equal; compare in an `if`: `if x < 0.5 { ... }`"));
                }
                let Tok::Int(value) = *self.peek() else { return Err(self.unexpected("a number")) };
                let span = start.to(self.bump().span);
                let value = if negative { -(value as i128) } else { value as i128 };
                if !(IntTy::Long.min()..=IntTy::Ulong.max()).contains(&value) {
                    return Err(Diag::error(span, format!("{value} does not fit in any integer type")));
                }
                PatternKind::Int(value)
            }
            Tok::Str(text) => {
                self.bump();
                PatternKind::Str(text)
            }
            // `(0, _)`, `(Ok(n), null)`: an item each, a name alone takes it (choice 2765).
            Tok::LParen => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip_newlines();
                    items.push(self.alternatives(true, false)?);
                    self.skip_newlines();
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen, "`,` or `)`")?;
                let span = Span::new(start.start, self.prev_end());
                // The first item being written, where the language server asks what goes
                // there (choice 2527), is read as the pattern it is, for the names around it.
                if items.len() == 1 && self.src[span.start..span.end].contains(crate::check::HOLE) {
                    return Ok(items.pop().expect("one item"));
                }
                if items.len() == 1 {
                    return Err(Diag::error(span, "a tuple has two items or more, and these parentheses hold one pattern")
                        .hint("a pattern is written without parentheses around it"));
                }
                PatternKind::Tuple(items)
            }
            Tok::Interp(_) => {
                return Err(Diag::error(start, "a pattern is a text as it is written, without `$`")
                    .note("to compare with a text that is built, use `==` in an `if` or a `when`"))
            }
            Tok::Ident(_) => {
                let (name, name_span) = self.ident("a variant name")?;
                // `int.MinValue..=0`: a constant is not an end of a range yet.
                if let (Tok::Dot, Tok::Ident(constant), Tok::DotDot | Tok::DotDotEq) = (self.peek(), self.peek_at(1), self.peek_at(2)) {
                    let span = start.to(self.toks[self.i + 1].span);
                    return Err(Diag::error(span, "a range in a pattern goes from a number or a character to another")
                        .note(format!("a constant such as `{name}.{constant}` is not an end of a range yet; write its number")));
                }
                if *self.peek() == Tok::Dot {
                    let diag = Diag::error(start.to(self.span()), "a pattern names the variant alone, without its type");
                    return Err(match self.peek_at(1) {
                        Tok::Ident(variant) => diag.hint(format!("`{variant}`")).fix(start.to(self.span()), ""),
                        _ => diag,
                    });
                }
                if inside && *self.peek() != Tok::LParen {
                    // A name with a capital letter there is a variant or a const, not a binding.
                    if !name.starts_with(char::is_uppercase) {
                        self.declares(name_span, Named::Variable);
                    }
                    PatternKind::Bind(name)
                } else {
                    let mut args = None;
                    if self.eat(&Tok::LParen) {
                        let mut list = Vec::new();
                        while *self.peek() != Tok::RParen {
                            list.push(self.alternatives(true, false)?);
                            if !self.eat(&Tok::Comma) {
                                break;
                            }
                        }
                        self.expect(Tok::RParen, "`)`")?;
                        args = Some(list);
                    }
                    PatternKind::Variant { name, args, index: 0 }
                }
            }
            _ => {
                return Err(self
                    .unexpected("a pattern")
                    .note("a pattern is a variant such as `Circle(r)`, a number, a character, a text, a range such as `'a'..='z'`, `null`, `true`, `false`, a tuple such as `(0, _)`, `_`, or `var name`; patterns are joined with `or`"))
            }
        };
        Ok(Pattern { kind, span: Span::new(start.start, self.prev_end()) })
    }

    fn if_stmt(&mut self) -> Res<StmtKind> {
        self.bump();
        let cond = self.condition()?;
        let then = self.head_block()?;
        let els = if self.eat(&Tok::Else) {
            if *self.peek() == Tok::If {
                let start = self.span();
                let kind = self.if_stmt()?;
                Some(vec![Stmt { kind, span: Span::new(start.start, self.prev_end()) }])
            } else {
                Some(self.block()?)
            }
        } else {
            None
        };
        Ok(StmtKind::If { cond, then, els, after: Vec::new() })
    }

    /// The value a variable is declared with, read with its name at hand for the hints.
    /// `var (q, r) = divide(7, 2)`, `var (name, _) = read pair`, `var ((a, b), c) = e`: the
    /// items of a tuple, each under a name, by their places (choice 2745). Read as a variable
    /// whose name is what the parentheses hold, which no program can write, `var (q, r) = e`,
    /// and then one variable for each name, `var q = (q, r).0`, `var r = (q, r).1`; with `read`
    /// or `ref` in front of the value, each a borrow of its item, `var q = read (q, r).0`. The
    /// first statement is given back, the others wait in `pending`.
    fn unpack(&mut self) -> Res<StmtKind> {
        let places = self.unpack_places()?;
        self.expect(Tok::Assign, "`=`")?;
        let init = self.expr()?;
        let lent = match &init.kind {
            ExprKind::Borrow { mutable: false, .. } => Some(Mode::Read),
            ExprKind::Borrow { mutable: true, .. } => Some(Mode::Ref),
            _ => None,
        };
        let mut stmts = Vec::new();
        let first = self.unpacked(&places, init, lent, &mut stmts);
        self.pending.extend(stmts);
        Ok(first)
    }

    fn unpack_places(&mut self) -> Res<UnpackPlace> {
        let open = self.expect(Tok::LParen, "`(`")?;
        let mut items = Vec::new();
        loop {
            let item = match self.peek().clone() {
                Tok::LParen => self.unpack_places()?,
                Tok::Ident(word) if word == "_" => UnpackPlace::Skip(self.bump().span),
                Tok::Ident(_) => {
                    let (name, span) = self.ident("a variable name")?;
                    self.declares(span, Named::Variable);
                    UnpackPlace::Name(name, span)
                }
                Tok::Var => {
                    return Err(Diag::error(self.span(), "`var` is written once, in front of the parentheses").hint("`var (q, r) = divide(7, 2)`").fix(Span::new(self.span().start, self.toks[self.i + 1].span.start), ""));
                }
                // `var (0, y) = pair`: a pattern that may not match (choice 2770).
                Tok::Int(_) | Tok::Float(_) | Tok::Minus | Tok::Char(_) | Tok::Str(_) | Tok::Interp(_) | Tok::Null | Tok::True | Tok::False => {
                    return Err(Diag::error(self.span(), "`var (..)` names every item, and a value here would be a pattern that may not match")
                        .note("a pattern that may not match is written in a `match` or after `is`")
                        .hint("`if pair is (0, y) { ... }`, or `match pair { (0, y) => ..., _ => ... }`"));
                }
                _ => return Err(self.unexpected("a name, `_` or `(`").note("`var (q, r) = pair` gives each item of a tuple a name, by its place; `_` passes one over")),
            };
            items.push(item);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen, "`,` or `)`")?;
        let span = Span::new(open.start, self.prev_end());
        if items.len() == 1 {
            return Err(Diag::error(span, "a tuple has two items or more, and these parentheses name one").hint("one value is declared without parentheses: `var name = value`"));
        }
        if items.iter().all(|item| matches!(item, UnpackPlace::Skip(_))) {
            return Err(Diag::error(span, "every item is passed over with `_`").hint("to run the value and drop it: `_ = value`"));
        }
        Ok(UnpackPlace::Tuple(items, span))
    }

    /// The statements of one pair of parentheses of `var (...) = init`, the first given back.
    fn unpacked(&mut self, places: &UnpackPlace, init: Expr, lent: Option<Mode>, stmts: &mut Vec<Stmt>) -> StmtKind {
        let UnpackPlace::Tuple(items, span) = places else { unreachable!("parentheses were read") };
        let hidden = places.written();
        let mut marked = Vec::new();
        let mut later = Vec::new();
        for (place, item) in items.iter().enumerate() {
            let at = item.span();
            let (name, name_span) = match item {
                UnpackPlace::Skip(_) => {
                    marked.push((None, at));
                    continue;
                }
                UnpackPlace::Name(name, at) => (name.clone(), *at),
                UnpackPlace::Tuple(..) => (item.written(), at),
            };
            marked.push((Some(name.clone()), at));
            let recv = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Var(hidden.clone()), span: *span };
            let field = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Field { recv: Box::new(recv), name: place.to_string(), name_span: at, index: 0 }, span: at };
            let value = match lent {
                Some(mode) => Expr { ty: Ty::Void, moved: false, kind: ExprKind::Borrow { mutable: mode == Mode::Ref, expr: Box::new(field) }, span: at },
                None => field,
            };
            later.push((item, name, name_span, value));
        }
        let first = StmtKind::Let { ty: None, name: hidden, name_span: *span, init, unpack: Some(Box::new(Unpack { places: marked, lent, span: *span })) };
        for (item, name, name_span, value) in later {
            match item {
                // The statements of the parentheses inside follow the one that names them.
                UnpackPlace::Tuple(..) => {
                    let mut inner = Vec::new();
                    let kind = self.unpacked(item, value, lent, &mut inner);
                    stmts.push(Stmt { kind, span: name_span });
                    stmts.append(&mut inner);
                }
                _ => stmts.push(Stmt { kind: StmtKind::Let { ty: None, name, name_span, init: value, unpack: None }, span: name_span }),
            }
        }
        first
    }

    fn declared_value(&mut self, name: &str) -> Res<Expr> {
        let outer = self.declaring.replace(name.to_string());
        let value = self.expr();
        self.declaring = outer;
        value
    }

    /// `c ? a : b` binds loosest, then `a ?? b`; both group to the right, as in C#.
    fn expr(&mut self) -> Res<Expr> {
        self.nest(|parser| parser.expr_in())
    }

    fn expr_in(&mut self) -> Res<Expr> {
        let cond = self.coalesce()?;
        if *self.peek() != Tok::Question {
            return Ok(cond);
        }
        self.bump();
        let then = self.cond_arm()?;
        if !self.eat(&Tok::Colon) {
            // `: b` on the next line: the line ended the statement, as for a line that starts
            // with `?`.
            let mut ahead = 0;
            while *self.peek_at(ahead) == Tok::Newline {
                ahead += 1;
            }
            if ahead > 0 && *self.peek_at(ahead) == Tok::Colon {
                let at = self.toks[self.i + ahead].span;
                return Err(Diag::error(at, "a line cannot start with `:`")
                    .hint("the statement ended on the previous line; to continue it, put `:` at the end of that line"));
            }
            return Err(self.unexpected("`:`").note("`c ? a : b` gives `a` where `c` holds, otherwise `b`"));
        }
        let els = self.cond_arm()?;
        let span = cond.span.to(els.span);
        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Cond { cond: Box::new(cond), then: Box::new(then), els: Box::new(els) }, span })
    }

    /// An arm of `?:`: a value, never a way out (choice 1915).
    fn cond_arm(&mut self) -> Res<Expr> {
        if *self.peek() == Tok::Return {
            return Err(Diag::error(self.span(), "an arm of `?:` gives a value; it cannot leave the function")
                .hint("leave with an `if`, or with `?? return` on a value that may be `null`"));
        }
        self.expr()
    }

    fn coalesce(&mut self) -> Res<Expr> {
        let left = self.binary(0)?;
        let mark = self.span();
        if !self.eat(&Tok::QuestionQuestion) {
            return Ok(left);
        }
        let written = self.src[left.span.start..left.span.end].to_string();
        // `n ??= 3`, which C# has.
        if *self.peek() == Tok::Assign && self.toks[self.i].span.start == mark.end {
            let at = Span::new(mark.start, self.bump().span.end);
            let value = self.expr()?;
            let end = value.span.end;
            let value = &self.src[value.span.start..value.span.end];
            return Err(Diag::error(at, "there is no `??=`").hint_fix(Span::new(left.span.start, end), format!("{written} = {written} ?? {value}")));
        }
        // `?? break`: only `return` leaves from the right of `??`.
        if matches!(self.peek(), Tok::Break | Tok::Continue) {
            let word = if *self.peek() == Tok::Break { "break" } else { "continue" };
            let name = self.declaring.clone().unwrap_or_else(|| "value".to_string());
            return Err(Diag::error(self.span(), format!("`{word}` cannot stand on the right of `??`: only `return` leaves from there"))
                .hint(format!("test it with `is`: on a `Result`, `if {written} is not Ok({name}) {{ {word} }}`; on a `T?`, `var {name} = {written}`, then `if {name} is null {{ {word} }}`")));
        }
        // The right side can leave the function: `x ?? return Error(...)`.
        let right = if *self.peek() == Tok::Return {
            let start = self.bump().span;
            let value = match self.peek() {
                Tok::Newline | Tok::RBrace | Tok::RParen | Tok::Comma | Tok::Eof => None,
                _ => Some(Box::new(self.expr()?)),
            };
            Expr { ty: Ty::Void, moved: false, kind: ExprKind::Return(value), span: Span::new(start.start, self.prev_end()) }
        } else {
            self.coalesce()?
        };
        let span = left.span.to(right.span);
        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Coalesce { left: Box::new(left), right: Box::new(right), on_result: false }, span })
    }

    /// From loosest to tightest: `||`, `&&`, equality, comparison and `is`, `|`, `^`, `&`,
    /// shifts, additive, multiplicative. The same as C# except that `&`, `^` and `|` bind
    /// tighter than a comparison, so `flags & mask == 0` tests the masked value.
    fn binary(&mut self, level: usize) -> Res<Expr> {
        self.keep(|parser| parser.binary_in(level))
    }

    fn binary_in(&mut self, level: usize) -> Res<Expr> {
        const LEVELS: &[&[(Tok, BinOp)]] = &[
            &[(Tok::OrOr, BinOp::Or)],
            &[(Tok::AndAnd, BinOp::And)],
            &[(Tok::Eq, BinOp::Eq), (Tok::Ne, BinOp::Ne)],
            &[(Tok::Lt, BinOp::Lt), (Tok::Le, BinOp::Le), (Tok::Gt, BinOp::Gt), (Tok::Ge, BinOp::Ge)],
            &[(Tok::Pipe, BinOp::BitOr)],
            &[(Tok::Caret, BinOp::BitXor)],
            &[(Tok::Amp, BinOp::BitAnd)],
            &[(Tok::Shl, BinOp::Shl)],
            &[(Tok::Plus, BinOp::Add), (Tok::Minus, BinOp::Sub)],
            &[(Tok::Star, BinOp::Mul), (Tok::Slash, BinOp::Div), (Tok::Percent, BinOp::Rem)],
        ];
        if level == LEVELS.len() {
            return self.with_expr();
        }
        let mut left = self.binary(level + 1)?;
        loop {
            if level == COMPARISON && *self.peek() == Tok::Is {
                left = self.is_test(left)?;
                continue;
            }
            let op = if level == SHIFT && self.at_shift_right() {
                self.bump();
                BinOp::Shr
            } else if let Some(&(_, op)) = LEVELS[level].iter().find(|(tok, _)| tok == self.peek()) {
                op
            } else {
                return Ok(left);
            };
            let op_span = self.bump().span;
            // `ready &&= ok`, from Ruby and JavaScript: there is no such assignment.
            if matches!(op, BinOp::And | BinOp::Or) && *self.peek() == Tok::Assign && self.span().start == op_span.end {
                let symbol = if op == BinOp::And { "&&" } else { "||" };
                let text = &self.src[left.span.start..left.span.end];
                return Err(Diag::error(op_span.to(self.span()), format!("there is no `{symbol}=`"))
                    .hint(format!("write it out: `{text} = {text} {symbol} ...`")));
            }
            // Each operator of a chain nests the tree one more: `a + b + c` is `(a + b) + c`.
            self.deeper()?;
            let right = self.binary(level + 1)?;
            let span = left.span.to(right.span);
            left = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Binary(op, Box::new(left), Box::new(right)), span };
        }
    }

    /// `>>` is two `>` with nothing between them (see `Tok::Shl`).
    fn at_shift_right(&self) -> bool {
        *self.peek() == Tok::Gt && *self.peek_at(1) == Tok::Gt && self.toks[self.i].span.end == self.toks[self.i + 1].span.start
    }

    /// `x is null`, `x is not null`, `x is Circle(r)`, `x is not Circle`
    fn is_test(&mut self, operand: Expr) -> Res<Expr> {
        self.bump();
        let negated = matches!(self.peek(), Tok::Ident(word) if word == "not");
        if negated {
            self.bump();
        }
        let start = operand.span.start;
        let expr = Box::new(operand);
        let kind = match self.peek() {
            Tok::Null => {
                self.bump();
                ExprKind::IsNull { expr, negated }
            }
            Tok::Ident(word) if word != "_" => {
                let pattern = self.pattern(true)?;
                ExprKind::IsVariant { expr, negated, pattern, by_ref: false }
            }
            // `pair is (0, y)`: a tuple (choice 2769).
            Tok::LParen => {
                let pattern = self.pattern(true)?;
                ExprKind::IsVariant { expr, negated, pattern, by_ref: false }
            }
            _ => return Err(self.unexpected("`null`, a variant name or a tuple").note("`is` tests for `null`, for one variant of an enum or a union, or for the items of a tuple: `pair is (0, y)`")),
        };
        Ok(Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) })
    }

    /// `p with { x = 3 }`: a copy of a struct with the fields written changed, as in C#. It
    /// binds tighter than any binary operator and looser than a prefix, so `try load() with {
    /// ... }` changes what `try` gives.
    fn with_expr(&mut self) -> Res<Expr> {
        let mut expr = self.unary()?;
        while self.at_word("with") && *self.peek_at(1) == Tok::LBrace {
            if !self.struct_literals {
                return Err(Diag::error(self.span(), "`with` needs parentheses here, where `{` starts the block")
                    .hint(format!("`({} with {{ ... }})`", &self.src[expr.span.start..expr.span.end])));
            }
            self.bump();
            let fields = self.struct_fields()?;
            let span = Span::new(expr.span.start, self.prev_end());
            expr = Expr { ty: Ty::Void, moved: false, kind: ExprKind::With { base: Box::new(expr), fields }, span };
        }
        Ok(expr)
    }

    fn unary(&mut self) -> Res<Expr> {
        self.keep(|parser| parser.unary_in())
    }

    fn unary_in(&mut self) -> Res<Expr> {
        let start = self.span();
        let wrap = |kind: fn(Box<Expr>) -> ExprKind, operand: Expr| {
            let span = start.to(operand.span);
            Expr { ty: Ty::Void, moved: false, kind: kind(Box::new(operand)), span }
        };
        match self.peek() {
            Tok::Minus => {
                self.bump();
                // `-2147483648` is one literal; read separately, 2147483648 would not fit in int.
                if let Tok::Int(value) = *self.peek() {
                    if !matches!(self.peek_at(1), Tok::Dot) {
                        let span = start.to(self.bump().span);
                        return int_literal(-(value as i128), span);
                    }
                }
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Unary(UnOp::Neg, e), operand))
            }
            Tok::Bang => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Unary(UnOp::Not, e), operand))
            }
            Tok::Tilde => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Unary(UnOp::BitNot, e), operand))
            }
            // `^n` counts from the end of what is indexed (1921), and only there.
            Tok::Caret => Err(Diag::error(start, "`^` counts from the end of what is indexed, so it is written first between `[ ]`: `xs[^1]`, `xs[..^1]`")
                .note("an index from the end is not a value of its own; the bit inverse is `~x`")),
            Tok::New => {
                self.bump();
                if self.at_word("shared") {
                    self.bump();
                    let checked = self.at_word("checked");
                    let locked = self.at_word("locked");
                    if checked || locked {
                        self.bump();
                    }
                    if self.at_word("checked") || self.at_word("locked") {
                        return Err(Diag::error(self.span(), "a value with several owners is `checked` or `locked`, not both")
                            .note("`checked` lets one task change it, each access checked; `locked` lets several tasks change it, inside a `lock` block"));
                    }
                    let operand = self.nest(|parser| parser.unary())?;
                    let span = start.to(operand.span);
                    return Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::NewShared { value: Box::new(operand), checked, locked }, span });
                }
                if self.at_word("checked") || self.at_word("locked") {
                    let word = if self.at_word("checked") { "checked" } else { "locked" };
                    return Err(Diag::error(self.span(), format!("`{word}` is written after `shared`: `new shared {word} ...`")));
                }
                if self.at_word("weak") {
                    return Err(Diag::error(self.span(), "a `weak` value is not made with `new`: it looks at a `shared` one")
                        .hint("make it `shared` and look at it with `weak`: `var owner = new shared Node { ... }`, then `weak owner`"));
                }
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(ExprKind::New, operand))
            }
            Tok::Ident(word) if word == "share" => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(ExprKind::Share, operand))
            }
            // `atomic 0`: the value as an `atomic int`, like `locked` in `new shared locked 0`.
            // `atomic uint[3] { ... }` is an array of atomic values, since no array is one.
            Tok::Ident(word) if word == "atomic" => {
                self.bump();
                let mut operand = self.nest(|parser| parser.unary())?;
                if let ExprKind::Array { ty, .. } = &mut operand.kind {
                    if ty.atomic.is_none() && ty.raw == 0 && ty.holder.is_none() {
                        atomic_rows(&mut operand);
                        operand.span = start.to(operand.span);
                        return Ok(operand);
                    }
                }
                Ok(wrap(ExprKind::Atomic, operand))
            }
            Tok::Ident(word) if word == "weak" => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(ExprKind::WeakOf, operand))
            }
            // `locked 0` for `new shared locked 0`: a value with several owners is made with
            // `new shared`, and the hint shows the value as written.
            Tok::Ident(word) if word == "checked" || word == "locked" => {
                let word = word.clone();
                self.bump();
                let written = match self.nest(|parser| parser.unary()) {
                    Ok(operand) => self.src[operand.span.start..operand.span.end].to_string(),
                    Err(_) => "...".to_string(),
                };
                let diag = Diag::error(start, format!("a `{word}` value has several owners, and is made with `new shared {word}`")).hint(format!("`new shared {word} {written}`"));
                Err(match written == "..." {
                    true => diag,
                    false => diag.fix(Span::new(start.start, start.start), "new shared "),
                })
            }
            // `await select { ... }`: the select waits as part of the task.
            Tok::Ident(word) if word == "await" && matches!(self.peek_at(1), Tok::Ident(next) if next == "select") && self.at_select(1) => {
                self.bump();
                let mut select = self.select_expr(start)?;
                if let ExprKind::Select { awaited, .. } = &mut select.kind {
                    *awaited = true;
                }
                Ok(select)
            }
            Tok::Ident(word) if word == "await" => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(ExprKind::Await, operand))
            }
            // A prefix, like `try`: `unsafe p[0] + 1` reads one item and adds to it.
            Tok::Ident(word) if word == "unsafe" => {
                self.bump();
                if *self.peek() == Tok::LBrace {
                    return Err(Diag::error(start.to(self.span()), "`unsafe { }` is a block of statements, not a value")
                        .hint("for a value, write `unsafe` in front of it: `var first = unsafe p[0]`"));
                }
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(ExprKind::Unsafe, operand))
            }
            // `(raw byte)p`: a raw pointer read as one to another type; `(CFunc<int, int>)p`:
            // an address as a function of C; `(ref State)data`: an address lent as a value.
            // `(vector byte[16])items` and `(byte[16])v`: an array made a vector and a vector made
            // an array again (2414), read as the casts with `raw` are and told apart by the checker.
            Tok::LParen if matches!(self.peek_at(1), Tok::Ident(word) if word == "raw" || word == "CFunc") || self.lends_address() || self.vector_cast() => {
                self.bump();
                let ty = self.type_expr()?;
                self.expect(Tok::RParen, "`)`")?;
                let operand = self.nest(|parser| parser.unary())?;
                let span = start.to(operand.span);
                Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::RawCast { ty, expr: Box::new(operand) }, span })
            }
            // A prefix, like `await`: `try a().b()` tries the whole chain.
            Tok::Try => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Try { expr: e, kind: TryKind::Null }, operand))
            }
            Tok::Read => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Borrow { mutable: false, expr: e }, operand))
            }
            Tok::Ref => {
                self.bump();
                let operand = self.nest(|parser| parser.unary())?;
                Ok(wrap(|e| ExprKind::Borrow { mutable: true, expr: e }, operand))
            }
            // `(int)x`, `(char)code`: a number type, `char` or `bool` alone in parentheses is a cast.
            Tok::LParen => match self.cast_type() {
                Some(ty) => {
                    self.bump();
                    self.bump();
                    self.bump();
                    let operand = self.nest(|parser| parser.unary())?;
                    let span = start.to(operand.span);
                    Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Cast { ty, expr: Box::new(operand) }, span })
                }
                // `(Block)code`, `(UserId)(a + b)`, `(stock.ItemId)n`: a type of the program in
                // parentheses, then a value.
                None => match self.named_cast() {
                    // The checker tells an alias of a number type or a distinct type from
                    // anything else (choices 2214, 2708).
                    Some((name, tokens)) => {
                        (0..tokens).for_each(|_| drop(self.bump()));
                        let operand = self.nest(|parser| parser.unary())?;
                        let span = start.to(operand.span);
                        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Cast { ty: Ty::Struct(name), expr: Box::new(operand) }, span })
                    }
                    None => self.postfix(),
                },
            },
            _ => self.postfix(),
        }
    }

    /// `(ref State)data`, `(read State)data`: a type behind `ref` or `read` alone in
    /// parentheses, with a value right after it.
    fn lends_address(&self) -> bool {
        if !matches!(self.peek_at(1), Tok::Read | Tok::Ref) {
            return false;
        }
        let Some(n) = self.type_len(2) else { return false };
        *self.peek_at(2 + n) == Tok::RParen && matches!(self.peek_at(3 + n), Tok::Ident(_) | Tok::LParen)
    }

    /// `(vector byte[16])items`, `(byte[16])v`: `vector` and a type in parentheses, or a number
    /// type with one count, with a value right after it. `(Cents[4])v`, a type of the program
    /// with one count, is one when a name follows (choice 2790): `(Handlers[0])(x)` stays a
    /// call of an item.
    fn vector_cast(&self) -> bool {
        let vector = matches!(self.peek_at(1), Tok::Ident(word) if word == "vector");
        let numbers = matches!(self.peek_at(1), Tok::Ident(word) if Ty::from_name(word).is_some_and(|ty| ty.is_number()));
        let named = matches!(self.peek_at(1), Tok::Ident(word) if word.starts_with(char::is_uppercase)) && *self.peek_at(2) == Tok::LBracket;
        if !vector && !numbers && !named {
            return false;
        }
        let Some(n) = self.type_len(1) else { return false };
        // A number type alone is a cast of a number, and one with no count no cast at all.
        if !vector && *self.peek_at(n) != Tok::RBracket {
            return false;
        }
        let after = if named { matches!(self.peek_at(2 + n), Tok::Ident(_)) } else { matches!(self.peek_at(2 + n), Tok::Ident(_) | Tok::LParen) };
        *self.peek_at(1 + n) == Tok::RParen && after
    }

    /// Whether a cast to a type of the program starts at this `(`: the name of the type, with
    /// its modules in front (`stock.ItemId`), and how many tokens the parentheses and the name
    /// take. A name alone in parentheses whose last word starts with a capital letter is one when
    /// a value follows that an expression in parentheses could not be followed by: a name, a
    /// number or a character. `(` follows a cast too when it holds one value, as in C#
    /// (`(UserId)(a + b)`); `(Name)()` and `(Name)(a, b)` stay calls, and `(Name) - 1` a
    /// subtraction.
    fn named_cast(&self) -> Option<(String, usize)> {
        let Tok::Ident(first) = self.peek_at(1) else { return None };
        let (mut name, mut at) = (first.clone(), 2);
        while *self.peek_at(at) == Tok::Dot {
            let Tok::Ident(part) = self.peek_at(at + 1) else { return None };
            name = format!("{name}.{part}");
            at += 2;
        }
        let last = name.rsplit('.').next().unwrap_or(&name);
        if !last.starts_with(char::is_uppercase) || *self.peek_at(at) != Tok::RParen {
            return None;
        }
        let follows = match self.peek_at(at + 1) {
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Char(_) => true,
            Tok::LParen => self.one_value_in_parentheses(at + 1),
            _ => false,
        };
        follows.then_some((name, at + 1))
    }

    /// Whether the `(` that is `n` tokens ahead closes around one value: something is written
    /// in it, with no comma of its own.
    fn one_value_in_parentheses(&self, n: usize) -> bool {
        let (mut depth, mut at) = (0usize, n);
        loop {
            match self.peek_at(at) {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return at > n + 1;
                    }
                }
                Tok::Comma if depth == 1 => return false,
                Tok::Eof => return false,
                _ => {}
            }
            at += 1;
        }
    }

    fn cast_type(&self) -> Option<Ty> {
        let Tok::Ident(name) = self.peek_at(1) else { return None };
        if *self.peek_at(2) != Tok::RParen {
            return None;
        }
        // `(bool)n` is read as a cast too, for the checker to say that a number is not a `bool`.
        Ty::from_name(name).filter(|ty| ty.is_number() || matches!(ty, Ty::Char | Ty::Bool))
    }

    fn postfix(&mut self) -> Res<Expr> {
        let expr = self.primary()?;
        self.postfix_from(expr)
    }

    /// The fields, methods and items read after `expr`.
    fn postfix_from(&mut self, expr: Expr) -> Res<Expr> {
        self.keep(|parser| parser.postfix_from_in(expr))
    }

    fn postfix_from_in(&mut self, mut expr: Expr) -> Res<Expr> {
        loop {
            // Each field, call or index read after another nests the tree one more.
            self.deeper()?;
            if *self.peek() == Tok::LBracket {
                expr = self.index_or_slice(expr)?;
                continue;
            }
            // `a?.b.c`: if `a` is `null`, so is the whole chain, and the rest of it does not
            // run (C#). Read as `match a { null => null, var held => held.b.c }`, where `held`
            // has a name no program can write; the checker lends `a` when it is a place.
            if *self.peek() == Tok::Question && *self.peek_at(1) == Tok::Dot {
                let mark = self.bump().span;
                let held = format!("{OR_NULL}{}", mark.start);
                let start = expr.span.start;
                let stand_in = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Var(held.clone()), span: expr.span };
                let rest = self.postfix_from(stand_in)?;
                let null = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Null, span: mark };
                let arms = vec![
                    Arm { pattern: Pattern { kind: PatternKind::Null, span: mark }, guard: None, body: Vec::new(), value: Some(null), span: mark },
                    Arm { pattern: Pattern { kind: PatternKind::Bind(held), span: mark }, guard: None, body: Vec::new(), span: rest.span, value: Some(rest) },
                ];
                let kind = ExprKind::Match { subject: Box::new(expr), arms, borrowed: false };
                return Ok(Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) });
            }
            if !self.eat(&Tok::Dot) {
                break;
            }
            // `file.lock()`: the word `lock` is the name of a method after a dot (choice 1986),
            // and a name nowhere else.
            let (name, name_span) = match (self.peek(), self.peek_at(1)) {
                (Tok::Ident(word), Tok::LParen) if word == "lock" => ("lock".to_string(), self.bump().span),
                // `pair.0`: an item of a tuple by its place (choice 2745).
                (Tok::Int(place), _) => {
                    let place = place.to_string();
                    (place, self.bump().span)
                }
                _ => self.ident("a field or method name")?,
            };
            // `billing.Line { ... }`: a struct with its module written in front.
            if *self.peek() == Tok::LBrace && self.struct_literals {
                if let Some(module) = dotted(&expr) {
                    let start = expr.span.start;
                    let fields = self.struct_fields()?;
                    let kind = ExprKind::StructLit { name: format!("{}.{name}", self.map.full(&module)), name_span: Span::new(start, name_span.end), types: Vec::new(), fields };
                    expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
                    continue;
                }
            }
            // `pairs.larger<int>(1, 2)`: a generic function of a module, called with its types
            // written (choice 2823). Read as the same call without the module is, as a collection
            // being built, which the checker makes a call of: `a.b < c > (d)` reads so too.
            if *self.peek() == Tok::Lt && !is_memory(&expr) && self.types_then_built() {
                if let Some(module) = dotted(&expr) {
                    let start = expr.span.start;
                    let first = self.i;
                    self.bump();
                    let mut types = vec![self.type_expr()?];
                    while self.eat(&Tok::Comma) {
                        types.push(self.type_expr()?);
                    }
                    self.expect(Tok::Gt, "`>`")?;
                    self.mark(first, Role::Type);
                    let ty = TypeExpr { mode: None, holder: None, checked: false, locked: false, atomic: None, raw: 0, vector: false, name: format!("{}.{name}", self.map.full(&module)), args: types, suffixes: Vec::new(), span: Span::new(start, self.prev_end()) };
                    let kind = self.built_of(ty)?;
                    expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
                    continue;
                }
                // `this.items[0].convert<string>(x)`, `Stack<int>.make<string>()`: a method with
                // type parameters of its own, called with its types written, on a value that is
                // no chain of names.
                if self.types_then_called() {
                    let start = expr.span.start;
                    let first = self.i;
                    self.bump();
                    let mut types = vec![self.type_expr()?];
                    while self.eat(&Tok::Comma) {
                        types.push(self.type_expr()?);
                    }
                    self.expect(Tok::Gt, "`>`")?;
                    self.mark(first, Role::Type);
                    let args = self.args()?;
                    let kind = ExprKind::Method { recv: Box::new(expr), name, name_span, args, callee: Callee::Typed(types) };
                    expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
                    continue;
                }
            }
            // `Memory.sizeOf<int>()`, `Memory.alignOf<int>()`: what C has for the type.
            if (name == "sizeOf" || name == "alignOf") && *self.peek() == Tok::Lt && is_memory(&expr) {
                let start = expr.span.start;
                let first = self.i;
                self.bump();
                let item = self.type_expr()?;
                self.expect(Tok::Gt, "`>`")?;
                self.mark(first, Role::Type);
                self.expect(Tok::LParen, "`(`")?;
                self.expect(Tok::RParen, "`)`")?;
                let kind = ExprKind::SizeOf { item, align: name == "alignOf", of: Ty::Void, path: Box::new([]) };
                expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
                continue;
            }
            // `Memory.offsetOf<Header>(length)`, `Memory.offsetOf<Packet>(header.length)`: where a
            // field lies, a path of field names (choices 2363, 2364).
            if name == "offsetOf" && *self.peek() == Tok::Lt && is_memory(&expr) {
                let start = expr.span.start;
                let first = self.i;
                self.bump();
                let item = self.type_expr()?;
                self.expect(Tok::Gt, "`>`")?;
                self.mark(first, Role::Type);
                self.expect(Tok::LParen, "`(`")?;
                let mut path = Vec::new();
                loop {
                    let (field, span) = self.ident("the name of a field").map_err(|diag| diag.hint(format!("`Memory.offsetOf<{}>(field)`", item.name)))?;
                    let mut indexed = None;
                    if *self.peek() == Tok::LBracket {
                        let at = self.span().start;
                        self.bump();
                        self.expr()?;
                        self.expect(Tok::RBracket, "`]`")?;
                        indexed = Some(Span::new(at, self.prev_end()));
                    }
                    path.push(FieldStep { name: field, span, indexed, owner: String::new(), index: 0 });
                    if *self.peek() != Tok::Dot {
                        break;
                    }
                    self.bump();
                }
                self.expect(Tok::RParen, "`)`")?;
                let kind = ExprKind::SizeOf { item, align: false, of: Ty::Void, path: path.into_boxed_slice() };
                expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
                continue;
            }
            // `Memory.allocate<int>(n)`: the type of the items is written after the name.
            if name == "allocate" && *self.peek() == Tok::Lt && is_memory(&expr) {
                let start = expr.span.start;
                let first = self.i;
                self.bump();
                let item = self.type_expr()?;
                self.expect(Tok::Gt, "`>`")?;
                self.mark(first, Role::Type);
                if *self.peek() != Tok::LParen {
                    return Err(self.unexpected("`(`").hint("`Memory.allocate<int>(count)`"));
                }
                let args = self.args()?;
                expr = Expr { ty: Ty::Void, moved: false, kind: ExprKind::Allocate { item, args }, span: Span::new(start, self.prev_end()) };
                continue;
            }
            let recv = Box::new(expr);
            let kind = if *self.peek() == Tok::LParen {
                let args = self.args()?;
                ExprKind::Method { recv, name, name_span, args, callee: Callee::Plain }
            } else {
                ExprKind::Field { recv, name, name_span, index: 0 }
            };
            let start = match &kind {
                ExprKind::Method { recv, .. } | ExprKind::Field { recv, .. } => recv.span.start,
                _ => unreachable!(),
            };
            expr = Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) };
        }
        Ok(expr)
    }

    /// `text[i]`, or a range of it: `text[a..b]`, `text[..b]`, `text[a..]`, `text[..]`.
    fn index_or_slice(&mut self, recv: Expr) -> Res<Expr> {
        self.bump();
        let start = recv.span.start;
        let recv = Box::new(recv);
        let kind = self.bracketed(|p| {
            let from = match p.peek() {
                Tok::DotDot | Tok::DotDotEq => None,
                _ => Some(Box::new(p.index_end()?)),
            };
            if *p.peek() == Tok::DotDotEq {
                let eq = p.bump().span;
                let diag = Diag::error(eq, "`..=` is written only in a pattern; a range of a text or a slice stops before its end");
                let to = p.trial(|p| p.index_end()).ok().filter(|to| written_plain(to) && *p.peek() == Tok::RBracket);
                return Err(match to {
                    Some(to) => {
                        let (from, end) = (from.as_ref().map_or("", |from| &p.src[from.span.start..from.span.end]), one_past(p.src, &to));
                        diag.hint(format!("`[{from}..{end}]`")).fix(eq.to(to.span), format!("..{end}"))
                    }
                    None => diag.hint("`[a..b + 1]`"),
                });
            }
            if !p.eat(&Tok::DotDot) {
                let index = from.expect("read above when there is no `..`");
                // `xs[^0]` is past the last item whatever the length (1923).
                if let ExprKind::Binary(BinOp::Sub, end, count) = &index.kind {
                    if matches!(end.kind, ExprKind::End) && matches!(count.kind, ExprKind::Int(0, _)) {
                        return Err(Diag::error(index.span, "`^0` is the end itself, past the last item, so this index is always out of range")
                            .hint("the last item is `^1`; `^0` is written as the end of a range: `[a..^0]`"));
                    }
                }
                return Ok(ExprKind::Index { recv, index, kind: IndexKind::Text });
            }
            let to = match p.peek() {
                Tok::RBracket => None,
                _ => Some(Box::new(p.index_end()?)),
            };
            Ok(ExprKind::Slice { recv, from, to })
        })?;
        self.expect(Tok::RBracket, "`]`")?;
        Ok(Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start, self.prev_end()) })
    }

    /// The error for `(value)(4)`: a `Func` is called by the name of a variable or a field
    /// (choice 2797), so a call of what a value in parentheses gives is refused, with the way
    /// to write it.
    fn call_of_value(&self, inner: &Expr, span: Span) -> Diag {
        let written = &self.src[inner.span.start..inner.span.end];
        // The arguments as written, up to the `)` that closes them.
        let mut depth = 0usize;
        let close = self.toks[self.i..].iter().find(|token| {
            match token.tok {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth == 0
        });
        let args = close.map_or("(...)", |close| &self.src[self.span().start..close.span.end]);
        let hint = match &inner.kind {
            ExprKind::Var(_) | ExprKind::Field { .. } => format!("write it without the parentheses: `{written}{args}`"),
            _ => format!("keep it in a variable first: `var h = {written}`, then `h{args}`"),
        };
        Diag::error(span, "a `Func` is called by the name of a variable or a field, not as the value of an expression").hint(hint)
    }

    /// An index or an end of a range. `^n` counts from the end (1921) and is read as `End - n`,
    /// `End` being the length of what is indexed. What follows `^` is one operand, as after
    /// `-`; an operator after it is refused, since `^k + 1` could be read either way (1924).
    fn index_end(&mut self) -> Res<Expr> {
        if *self.peek() != Tok::Caret {
            return self.expr();
        }
        let mark = self.bump().span;
        let at = self.i;
        let count = self.unary()?;
        if matches!(count.kind, ExprKind::Int(value, _) if value < 0) {
            return Err(Diag::error(mark.to(count.span), "a count from the end is not negative: `^1` is the last item")
                .hint("an index from the start is written without `^`"));
        }
        if !matches!(self.peek(), Tok::RBracket | Tok::DotDot | Tok::DotDotEq) {
            self.i = at;
            if let Ok(whole) = self.trial(Self::expr) {
                if matches!(self.peek(), Tok::RBracket | Tok::DotDot | Tok::DotDotEq) {
                    let diag = Diag::error(mark.to(whole.span), "`^` counts one operand from the end; what it counts is put in parentheses");
                    return Err(diag.hint(self.counted_back_hint(&whole)));
                }
            }
            self.i = at;
            self.unary()?;
            return Err(self.unexpected("`]` or `..`"));
        }
        let end = Expr { ty: Ty::Void, moved: false, kind: ExprKind::End, span: mark };
        let span = mark.to(count.span);
        Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Binary(BinOp::Sub, Box::new(end), Box::new(count)), span })
    }

    /// The hint for `xs[^k - 1]`, which reads two ways: `^(k - 1)` counts `k - 1` from the end,
    /// and one before `^k` is `^(k + 1)`. A reading that gives no item (`^(1 - 1)` is `^0`) is
    /// left out, and a count of numbers is worked out.
    fn counted_back_hint(&self, whole: &Expr) -> String {
        let text = &self.src[whole.span.start..whole.span.end];
        let first = format!("`^({text})` counts `{text}` from the end");
        let ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub), left, right) = &whole.kind else { return format!("`^({text})`") };
        if matches!(left.kind, ExprKind::Binary(..)) {
            return format!("`^({text})`");
        }
        let (l, r) = (&self.src[left.span.start..left.span.end], &self.src[right.span.start..right.span.end]);
        let (word, back) = if *op == BinOp::Sub { ("before", "+") } else { ("after", "-") };
        let numbers = match (&left.kind, &right.kind) {
            (ExprKind::Int(a, _), ExprKind::Int(b, _)) => Some((*a, *b)),
            _ => None,
        };
        let (whole_count, other) = match numbers {
            Some((a, b)) => {
                let (whole_count, other) = if *op == BinOp::Sub { (a - b, a + b) } else { (a + b, a - b) };
                (Some(whole_count), match other > 0 {
                    true => format!("`^{other}`"),
                    false => String::new(),
                })
            }
            None => (None, format!("`^({l} {back} {r})`")),
        };
        let second = format!("{r} {word} `^{l}` is {other}");
        match (whole_count.is_some_and(|count| count <= 0), other.is_empty()) {
            (true, false) => second,
            (false, true) | (true, true) => first,
            (false, false) => format!("{first}; {second}"),
        }
    }

    /// Runs `inner` between brackets, where a struct literal is always unambiguous.
    fn bracketed<T>(&mut self, inner: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let outer = std::mem::replace(&mut self.struct_literals, true);
        let result = inner(self);
        self.struct_literals = outer;
        result
    }

    fn args(&mut self) -> Res<Vec<Expr>> {
        self.expect(Tok::LParen, "`(`")?;
        let args = self.bracketed(|p| {
            let mut args = Vec::new();
            while *p.peek() != Tok::RParen {
                if matches!(p.peek(), Tok::Ident(_)) && *p.peek_at(1) == Tok::FatArrow {
                    return Err(Diag::error(p.span().to(p.toks[p.i + 1].span), "there are no lambdas in the language")
                        .hint("write a function and pass its name: `apply(double, 5)`"));
                }
                args.push(p.expr()?);
                if !p.eat(&Tok::Comma) {
                    break;
                }
            }
            Ok(args)
        })?;
        self.expect(Tok::RParen, "`)`")?;
        Ok(args)
    }

    fn primary(&mut self) -> Res<Expr> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Int(value) => {
                self.bump();
                return int_literal(value as i128, start);
            }
            Tok::Float(text) => {
                self.bump();
                ExprKind::Float(text, FloatTy::Double)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Null => {
                self.bump();
                ExprKind::Null
            }
            Tok::Str(text) => {
                self.bump();
                ExprKind::Str(text)
            }
            Tok::Char(value) => {
                self.bump();
                ExprKind::Char(value)
            }
            Tok::Interp(parts) => {
                self.bump();
                ExprKind::Interp(self.interp_parts(parts)?)
            }
            Tok::Match => return self.match_expr(),
            // `select { ... }`, `select (read token) { ... }`: a word only where it starts one
            // (1998); `var select = db.prepare(...)` is a name.
            Tok::Ident(ref word) if word == "select" && self.at_select(0) => return self.select_expr(start),
            Tok::LParen => {
                self.bump();
                let inner = self.bracketed(|p| p.expr())?;
                if self.condition && *self.peek() == Tok::Assign {
                    return Err(self.assigned_in_condition());
                }
                // `(a, b)`: a tuple of the values (choice 2744).
                if *self.peek() == Tok::Comma {
                    let mut items = vec![inner];
                    while self.eat(&Tok::Comma) {
                        items.push(self.bracketed(|p| p.expr())?);
                    }
                    self.expect(Tok::RParen, "`,` or `)`")?;
                    return Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Tuple(items), span: Span::new(start.start, self.prev_end()) });
                }
                self.expect(Tok::RParen, "`)`")?;
                let span = Span::new(start.start, self.prev_end());
                // `(handlers[0])(4)`: a `Func` is called by the name it is kept under (choice 2797).
                if *self.peek() == Tok::LParen {
                    return Err(self.call_of_value(&inner, span));
                }
                return Ok(Expr { ty: Ty::Void, moved: false, kind: inner.kind, span });
            }
            // `for x in List<int> { 1, 2 } {`: the `{` starts the block, so the items are not read.
            Tok::Ident(_) if !self.struct_literals && self.at_braced_collection() => {
                let n = self.type_len(0).expect("a type is written here");
                let ty = &self.src[self.toks[self.i].span.start..self.toks[self.i + n - 1].span.end];
                return Err(Diag::error(self.span(), "a collection with its items needs parentheses here, where `{` starts the block")
                    .hint(format!("`({ty} {{ ... }})`")));
            }
            Tok::Ident(_) if self.at_collection() => {
                let ty = self.type_expr()?;
                self.built_of(ty)?
            }
            Tok::Ident(_) if self.at_array() => {
                let ty = self.type_expr()?;
                let args = if *self.peek() == Tok::LParen { self.args()? } else { Vec::new() };
                let items = match *self.peek() == Tok::LBrace && self.struct_literals {
                    true => Some(self.array_items(&ty)?),
                    false => None,
                };
                ExprKind::Array { ty, args, items }
            }
            // `embed("logo.gif")`: the bytes of a file, read when the program is compiled.
            Tok::Ident(ref word) if word == "embed" && *self.peek_at(1) == Tok::LParen => {
                self.bump();
                let args = self.args()?;
                let span = Span::new(start.start, self.prev_end());
                let written = match args.as_slice() {
                    [Expr { kind: ExprKind::Str(path), .. }] => path.clone(),
                    _ => {
                        return Err(Diag::error(span, "`embed` takes the path of a file, written out as a text")
                            .hint("`const byte[] Logo = embed(\"logo.gif\")`")
                            .note("the file is read when the program is compiled, so its path is known then"));
                    }
                };
                if self.in_text || !self.in_const {
                    return Err(Diag::error(span, "`embed` is written where a const is given its value")
                        .hint("`const byte[] Logo = embed(\"logo.gif\")`, then `Logo` where the bytes are needed"));
                }
                embed_path(&written, span)?;
                self.embeds.push(Embed { written, span, bytes: None });
                ExprKind::Embed(self.embed_base + self.embeds.len() - 1)
            }
            Tok::Ident(_) => {
                let (name, name_span) = self.ident("an expression")?;
                if *self.peek() == Tok::LParen {
                    let args = self.args()?;
                    ExprKind::Call { name, name_span, args, callee: Callee::Plain }
                } else if *self.peek() == Tok::LBrace && self.struct_literals {
                    let fields = self.struct_fields()?;
                    ExprKind::StructLit { name, name_span, types: Vec::new(), fields }
                } else {
                    ExprKind::Var(name)
                }
            }
            Tok::Return => {
                return Err(self.unexpected("an expression").note("inside an expression `return` is written only on the right side of `??` or as an arm of a `match`"))
            }
            _ => return Err(self.no_expression()),
        };
        Ok(Expr { ty: Ty::Void, moved: false, kind, span: Span::new(start.start, self.prev_end()) })
    }

    /// `{ value = 1, next = null }`; fields are separated by commas, line ends do not matter.
    fn struct_fields(&mut self) -> Res<Vec<FieldInit>> {
        let name = match &self.toks[self.i.saturating_sub(1)].tok {
            Tok::Ident(name) => name.clone(),
            _ => String::new(),
        };
        self.bump();
        let fields = self.bracketed(|p| {
            let mut fields = Vec::new();
            p.skip_newlines();
            while *p.peek() != Tok::RBrace {
                // `Scores { 1, 2 }` with `alias Scores = List<int>`: items, not fields.
                let items = fields.is_empty() && name.starts_with(char::is_uppercase)
                    && (matches!(p.peek(), Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Interp(_) | Tok::Char(_) | Tok::True | Tok::False | Tok::Minus)
                        || matches!(p.peek(), Tok::Ident(_)) && matches!(p.peek_at(1), Tok::Comma | Tok::RBrace));
                let (name, span) = p.ident("a field name").map_err(|diag| match items {
                    true => diag.note(format!(
                        "`{name} {{ ... }}` builds a struct, one `field = value` at a time; a collection is built by the name of its type, not by an alias: `List<int> {{ 1, 2 }}`"
                    )),
                    false => diag,
                })?;
                p.expect(Tok::Assign, "`=`")?;
                let value = p.expr()?;
                fields.push(FieldInit { name, span, value, index: 0 });
                p.skip_newlines();
                if !p.eat(&Tok::Comma) {
                    break;
                }
                p.skip_newlines();
            }
            Ok(fields)
        })?;
        self.expect(Tok::RBrace, "`}`")?;
        Ok(fields)
    }

    /// Whether `<`, types, `>` and then `(` are written here: the types of a call, after the
    /// name of the function. Or then `{`, a struct built with its types written, or `.name(`,
    /// a function of such a struct (`shapes.Stack<int> { ... }`, `shapes.Stack<int>.create()`).
    fn types_then_built(&self) -> bool {
        let Some(n) = self.types_end() else { return false };
        match self.peek_at(n + 1) {
            Tok::LParen => true,
            Tok::LBrace => self.struct_literals,
            // `shapes.Option<int>.None` too: a variant that carries nothing (2844).
            Tok::Dot => matches!(self.peek_at(n + 2), Tok::Ident(_)),
            _ => false,
        }
    }

    /// Whether types between `<` and `>` are written here and then the arguments of a call.
    fn types_then_called(&self) -> bool {
        self.types_end().is_some_and(|n| *self.peek_at(n + 1) == Tok::LParen)
    }

    /// Where the `>` is that closes the types written from the `<` here, counted in tokens from
    /// it, when types are what is written.
    fn types_end(&self) -> Option<usize> {
        let mut n = 0;
        loop {
            n += 1;
            if matches!(self.peek_at(n), Tok::Read | Tok::Ref) {
                n += 1;
            }
            n += self.type_len(n)?;
            match self.peek_at(n) {
                Tok::Comma => {}
                Tok::Gt => return Some(n),
                _ => return None,
            }
        }
    }

    /// What is built of a type written with `<...>`, read up to its `>`: a collection with its
    /// arguments or its items, or a struct with its fields, `Pair<int, string> { first = 1,
    /// second = "a" }` (choice 2823). Braces with nothing in them are read as those of a
    /// collection: the checker, which knows the names of the types, tells the two apart.
    fn built_of(&mut self, ty: TypeExpr) -> Res<ExprKind> {
        if *self.peek() == Tok::LBrace && self.struct_literals {
            let mut ahead = 1;
            while *self.peek_at(ahead) == Tok::Newline {
                ahead += 1;
            }
            if matches!(self.peek_at(ahead), Tok::Ident(_)) && *self.peek_at(ahead + 1) == Tok::Assign {
                let plain = ty.mode.is_none() && ty.holder.is_none() && ty.atomic.is_none() && ty.raw == 0 && !ty.vector && ty.suffixes.is_empty();
                if plain && !is_tuple(&ty.name) {
                    let fields = self.struct_fields()?;
                    // The name as it is written, with its module when one is: up to the `<`.
                    let written = self.src[ty.span.start..ty.span.end].split('<').next().unwrap_or("").trim_end().len();
                    return Ok(ExprKind::StructLit { name: ty.name, name_span: Span::new(ty.span.start, ty.span.start + written), types: ty.args, fields });
                }
            }
        }
        let args = if *self.peek() == Tok::LParen { self.args()? } else { Vec::new() };
        let items = if *self.peek() == Tok::LBrace && self.struct_literals { Some(self.items()?) } else { None };
        Ok(ExprKind::Collection { ty, args, items })
    }

    /// Whether a type with `<...>` is written here and then built: `List<int>()`,
    /// `List<int> { 1, 2 }`. As in C#, `a < b > (c)` is read this way too.
    fn at_collection(&self) -> bool {
        if *self.peek_at(self.after_type_name()) != Tok::Lt {
            return false;
        }
        let Some(n) = self.type_len(0) else { return false };
        *self.peek_at(n - 1) == Tok::Gt
            && (*self.peek_at(n) == Tok::LParen
                || (*self.peek_at(n) == Tok::LBrace && self.struct_literals)
                // `List<byte>.repeat(0, n)`: a function of the type, read as a method of the
                // collection written without parentheses (1648). `Option<int>.None`: a variant
                // of a generic union that carries nothing (choice 2844). No comparison is
                // written `a < b > .c`.
                || (*self.peek_at(n) == Tok::Dot && matches!(self.peek_at(n + 1), Tok::Ident(_))))
    }

    /// `private int x`: SG has no such word (choice 2254). A name without `public` is seen
    /// only in its module; a folder of its own keeps it from the files beside it too. `of_type`:
    /// what follows is a type or a member of one, which the hint names.
    fn no_private(&self, of_type: bool) -> Res<()> {
        let Tok::Ident(word) = self.peek() else { return Ok(()) };
        if word != "private" || !matches!(self.peek_at(1), Tok::Ident(_) | Tok::Struct | Tok::Enum | Tok::Readonly | Tok::Public) {
            return Ok(());
        }
        let what = if of_type { "the type" } else { "it" };
        // The word and the space after it are taken away (choice 2526).
        let word = Span { start: self.span().start, end: self.toks[(self.i + 1).min(self.toks.len() - 1)].span.start };
        Err(Diag::error(self.span(), "there is no `private`: a name without `public` stays inside its module")
            .hint(format!("leave the word out; to hide it from the files beside it too, put {what} in a folder of its own"))
            .fix(word, ""))
    }

    /// Where the name of a type written here ends: after `List`, or after `std.List`, the
    /// language's type written with its module (choice 2251).
    fn after_type_name(&self) -> usize {
        match (self.peek(), self.peek_at(1), self.peek_at(2)) {
            (Tok::Ident(module), Tok::Dot, Tok::Ident(_)) if module == crate::source::STD_MODULE => 3,
            _ => 1,
        }
    }

    /// Whether a type with `<...>` and then `{` is written here: `List<int> { 1, 2 }`.
    fn at_braced_collection(&self) -> bool {
        if *self.peek_at(self.after_type_name()) != Tok::Lt {
            return false;
        }
        let Some(n) = self.type_len(0) else { return false };
        *self.peek_at(n - 1) == Tok::Gt && *self.peek_at(n) == Tok::LBrace
    }

    /// Whether an array is built here: `int[3] { 1, 2, 3 }`, `byte[16](255)`, `int?[4]`. A
    /// name, a number in brackets and nothing after them (`byte[16]`) reads like an index; the
    /// checker tells the two apart, since only it knows whether the name is a type.
    fn at_array(&self) -> bool {
        let Some(n) = self.type_len(0) else { return false };
        if *self.peek_at(n - 1) != Tok::RBracket {
            return false;
        }
        let first = (0..n).find(|at| *self.peek_at(*at) == Tok::LBracket).expect("the type ends in `]`");
        let typed = (0..first).any(|at| matches!(self.peek_at(at), Tok::Lt | Tok::Star | Tok::Question));
        typed || *self.peek_at(n) == Tok::LParen || (*self.peek_at(n) == Tok::LBrace && self.struct_literals)
    }

    /// The items of an array of the type `ty`: `{ 1, 2, 3 }`, and for an array of arrays
    /// `{ {1, 2, 3}, {4, 5, 6} }`, each row in braces an array of the row's type, or a value of
    /// that type (2392); line ends do not matter.
    fn array_items(&mut self, ty: &TypeExpr) -> Res<Vec<Expr>> {
        let mut row = ty.clone();
        row.suffixes.pop();
        let rows = matches!(row.suffixes.last(), Some(Suffix::Array(_) | Suffix::Named(..)));
        self.bump();
        let values = self.bracketed(|p| {
            let mut values = Vec::new();
            p.skip_newlines();
            while *p.peek() != Tok::RBrace {
                let start = p.span();
                if *p.peek() == Tok::LBrace {
                    if !rows {
                        let span = start;
                        return Err(Diag::error(span, "an item of an array is one value, written without braces").hint("`int[3] { 1, 2, 3 }`, and an array of arrays `int[2][3] { {1, 2, 3}, {4, 5, 6} }`"));
                    }
                    let items = p.array_items(&row)?;
                    let span = Span::new(start.start, p.prev_end());
                    values.push(Expr { kind: ExprKind::Array { ty: row.clone(), args: Vec::new(), items: Some(items) }, span, ty: Ty::Void, moved: false });
                } else {
                    values.push(p.expr()?);
                }
                p.skip_newlines();
                if !p.eat(&Tok::Comma) {
                    break;
                }
                p.skip_newlines();
            }
            Ok(values)
        })?;
        self.expect(Tok::RBrace, "`}`")?;
        Ok(values)
    }

    /// `{ 1, 2 }` or `{ {"x", 10}, {"y", 20} }`; line ends do not matter.
    fn items(&mut self) -> Res<Vec<Item>> {
        self.bump();
        let items = self.bracketed(|p| {
            let mut items = Vec::new();
            p.skip_newlines();
            while *p.peek() != Tok::RBrace {
                let start = p.span();
                let braced = p.eat(&Tok::LBrace);
                let mut values = Vec::new();
                if braced {
                    while *p.peek() != Tok::RBrace {
                        values.push(p.expr()?);
                        if !p.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    p.expect(Tok::RBrace, "`}`")?;
                } else {
                    values.push(p.expr()?);
                }
                items.push(Item { values, braced, span: Span::new(start.start, p.prev_end()) });
                p.skip_newlines();
                if !p.eat(&Tok::Comma) {
                    break;
                }
                p.skip_newlines();
            }
            Ok(items)
        })?;
        self.expect(Tok::RBrace, "`}`")?;
        Ok(items)
    }

    fn interp_parts(&mut self, parts: Vec<Part>) -> Res<Vec<InterpPart>> {
        let mut result = Vec::new();
        for part in parts {
            match part {
                Part::Text(text) => result.push(InterpPart::Text(text)),
                Part::Code(range, spec) => {
                    let toks = lex(self.src, range, true)?;
                    let mut inner = Parser { in_text: true, depth: self.depth, ..Parser::new(self.src, self.map.clone(), toks) };
                    let expr = inner.expr()?;
                    if *inner.peek() != Tok::Eof {
                        let diag = inner.unexpected("`}`");
                        return Err(match *inner.peek() == Tok::Comma {
                            true => diag.note("a width after `,` is a number written in the text: `{n,8}`"),
                            false => diag,
                        });
                    }
                    result.push(InterpPart::Expr(expr, spec));
                }
            }
        }
        Ok(result)
    }
}

/// Where an expression may stand as the value of a `match` arm instead of a statement.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    Never,
    /// On the last line of an arm's block.
    LastLine,
    /// In an arm written without a block: `Circle(r) => 3 * r * r`.
    Always,
}

const COMPARISON: usize = 3;
/// The loosest level that is not a comparison: where a range bound starts.
const BITWISE: usize = 4;
const SHIFT: usize = 7;

/// `a.b.c` written with names only, as one text.
/// Whether an expression can stand alone as a statement: a call, a `match`, `try` and `await`
/// of one, and `unsafe` in front of any of them.
fn is_statement(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { .. } | ExprKind::Method { .. } | ExprKind::Match { .. } | ExprKind::Select { .. } | ExprKind::Try { .. } | ExprKind::Await(_) => true,
        // `show<int>(n)`: a call of a generic function with its types written, read as a
        // collection being built until the checker knows the name (choice 2823).
        ExprKind::Collection { ty, items: None, .. } => !crate::check::is_builtin_name(&ty.name) && ty.suffixes.is_empty(),
        ExprKind::Unsafe(inner) => is_statement(inner),
        _ => false,
    }
}

/// `Memory` in `Memory.sizeOf<int>()`, or `std.Memory`, as the language's type is written beside
/// a type of the program with its name (choice 2251). A type of the program has no function
/// written with `<...>`, so `Memory.sizeOf<int>()` is the language's either way.
fn is_memory(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Var(owner) => owner == "Memory",
        ExprKind::Field { recv, name, .. } => name == "Memory" && matches!(&recv.kind, ExprKind::Var(module) if module == crate::source::STD_MODULE),
        _ => false,
    }
}

/// The bits of a flag with nothing written, as an expression of the const the parser makes for it
/// (choice 2727): the bit after the highest bit of the flags `above` it, which a method no
/// program can write finds with the consts, and 1 for the first.
pub fn next_flag<'n>(above: impl Iterator<Item = &'n str>, span: Span) -> Expr {
    let made = |kind: ExprKind| Expr { ty: Ty::Void, moved: false, kind, span };
    let above = above.map(|name| made(ExprKind::Var(name.to_string()))).reduce(|left, right| made(ExprKind::Binary(BinOp::BitOr, Box::new(left), Box::new(right))));
    match above {
        Some(above) => made(ExprKind::Method { recv: Box::new(above), name: crate::check::NEXT_FLAG.to_string(), name_span: span, args: Vec::new(), callee: Callee::Plain }),
        None => made(ExprKind::Int(1, IntTy::Int)),
    }
}

pub fn dotted(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Var(name) => Some(name.clone()),
        ExprKind::Field { recv, name, .. } => Some(format!("{}.{name}", dotted(recv)?)),
        _ => None,
    }
}

/// A number fits some type if it lies between the least `long` and the largest `ulong`.
fn int_literal(value: i128, span: Span) -> Res<Expr> {
    if !(IntTy::Long.min()..=IntTy::Ulong.max()).contains(&value) {
        return Err(Diag::error(span, format!("{value} does not fit in any integer type")));
    }
    Ok(Expr { ty: Ty::Void, moved: false, kind: ExprKind::Int(value, IntTy::Int), span })
}

/// `Some` for an assignment operator; for compound assignment (`+=`) with the inner operator.
fn assign_op(tok: &Tok) -> Option<Option<BinOp>> {
    match tok {
        Tok::Assign => Some(None),
        Tok::PlusEq => Some(Some(BinOp::Add)),
        Tok::MinusEq => Some(Some(BinOp::Sub)),
        Tok::StarEq => Some(Some(BinOp::Mul)),
        Tok::SlashEq => Some(Some(BinOp::Div)),
        Tok::PercentEq => Some(Some(BinOp::Rem)),
        Tok::AmpEq => Some(Some(BinOp::BitAnd)),
        Tok::PipeEq => Some(Some(BinOp::BitOr)),
        Tok::CaretEq => Some(Some(BinOp::BitXor)),
        Tok::ShlEq => Some(Some(BinOp::Shl)),
        Tok::ShrEq => Some(Some(BinOp::Shr)),
        _ => None,
    }
}

/// An end of a range that `+ 1` can be written after as it is: a name, a field or a number.
fn written_plain(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Var(_) | ExprKind::Int(..) => true,
        ExprKind::Field { recv, .. } => written_plain(recv),
        _ => false,
    }
}

/// The end of a range one past `end`, an end `written_plain`: the next number for one written
/// in digits (`10` for `9`), and `n + 1` for anything else.
fn one_past(src: &str, end: &Expr) -> String {
    let written = &src[end.span.start..end.span.end];
    match &end.kind {
        ExprKind::Int(value, _) if written.bytes().all(|b| b.is_ascii_digit()) => (value + 1).to_string(),
        _ => format!("{written} + 1"),
    }
}

/// `./native.c` and `./c/helpers.c`: a C file in the module's folder or below it. It ends in
/// `.c`, and no part of it leaves the folder (`..`) or is empty.
/// The path of a file of `embed`: in the folder of the file it is written in or below it,
/// written with `/`, without `..`, `.` or an empty part, and not from the root or a drive (as
/// Go's `//go:embed` takes it). Where a link leads is looked at when the file is read.
fn embed_path(written: &str, span: Span) -> Res<()> {
    let parts_fine = written.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    let chars_fine = !written.chars().any(|c| c == '\\' || c == ':' || c.is_control());
    // `./motd.txt`: the file may well be there; the `./` is what is not written (#45).
    if let Some(rest) = written.strip_prefix("./").filter(|rest| embed_path(rest, span).is_ok()) {
        return Err(Diag::error(span, format!("the path of a file of `embed` is written without `./`: `{rest}`"))
            .note("it is read from the folder of the file it is written in")
            .hint_fix(span, format!("embed(\"{rest}\")")));
    }
    if !parts_fine || !chars_fine {
        return Err(Diag::error(span, format!("`{written}` is not a file beside this one"))
            .note("a file of `embed` lies in the folder of the file it is written in or below it, and its path is written from there with `/`, without `..`")
            .hint("`embed(\"logo.gif\")`, `embed(\"images/logo.gif\")`"));
    }
    Ok(())
}

fn c_file_path(written: &str, span: Span) -> Res<String> {
    let rest = &written[2..];
    let parts_fine = rest.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    let chars_fine = rest.chars().all(|c| c.is_ascii_alphanumeric() || "_-./+".contains(c));
    if !rest.ends_with(".c") || rest.len() <= 2 || !parts_fine || !chars_fine {
        return Err(Diag::error(span, format!("`{written}` is not a C file of this module"))
            .note("a C file beside the program lies in the module's folder or below it, ends in `.c`, and its path is letters, digits and `_ - . +`, without `..`")
            .hint("`extern \"./native.c\" { ... }`"));
    }
    Ok(written.to_string())
}

/// `atomic uint[2][3] { {0, 0, 0}, {0, 0, 0} }`: the rows written in braces are arrays of
/// atomic values too.
fn atomic_rows(expr: &mut Expr) {
    if let ExprKind::Array { ty, items, .. } = &mut expr.kind {
        ty.atomic = Some(0);
        for row in items.iter_mut().flatten() {
            atomic_rows(row);
        }
    }
}

/// What `var (q, _, (a, b)) = e` writes in its parentheses.
enum UnpackPlace {
    Name(String, Span),
    Skip(Span),
    Tuple(Vec<UnpackPlace>, Span),
}

impl UnpackPlace {
    fn span(&self) -> Span {
        match self {
            UnpackPlace::Name(_, span) | UnpackPlace::Skip(span) | UnpackPlace::Tuple(_, span) => *span,
        }
    }

    /// As written, with one space after each comma: the name of the variable of a tuple.
    fn written(&self) -> String {
        match self {
            UnpackPlace::Name(name, _) => name.clone(),
            UnpackPlace::Skip(_) => "_".to_string(),
            UnpackPlace::Tuple(items, _) => format!("({})", items.iter().map(UnpackPlace::written).collect::<Vec<_>>().join(", ")),
        }
    }
}
