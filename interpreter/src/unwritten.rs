//! The methods of a type the language calls where no call of them is written: `==` calls
//! `equals`, `<` and `sort` call `compare`, `$"{x}"` and `print` call `format`, a `HashMap`
//! calls `hash`, `.clone()` calls `clone`, and a value that ends calls `dispose`. What the
//! language does for a value it does for the values inside it too: `==` on a struct without
//! its own `equals` compares its fields, and the end of a list ends its items.
//!
//! The rules that follow the calls of a program (what waits and what holds the thread, in
//! `waits`; what the value of a static reads, in `static_reads`) follow these as well, from the
//! one walk here. Where the language might call one is taken as a call: a function of the
//! language given a value may compare it, write it or end it, and a value made or moved may end
//! where it is.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::diag::Span;
use crate::types::Ty;

/// The methods the language calls without a call written.
pub const UNWRITTEN: &[&str] = &["format", "equals", "hash", "compare", "clone", "dispose"];

/// The types each struct and enum holds in its fields, an enum in those of every variant: what
/// `==`, `format` and the end of a value reach inside it. Filled in by the checker.
pub type Fields = HashMap<String, Vec<Ty>>;

/// What makes a call that is not written, as a message says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Site {
    /// An operator that compares: `==`, `<`.
    Operator(&'static str),
    /// A text with values in it: `$"{x}"`.
    Text,
    /// A function or a method of the language given the value: `print`, `contains`, `sort`.
    Call(String),
    /// An item of a `HashMap` looked up: `counts[key]`.
    Lookup,
    /// A value made, moved or written over, which may end here.
    Ends,
}

impl Site {
    /// What the site is, at the start of a message: "`==` calls", "this text calls".
    pub fn calls(&self) -> String {
        match self {
            Site::Operator(symbol) => format!("`{symbol}` calls"),
            Site::Text => "this text calls".to_string(),
            Site::Call(name) => format!("`{name}` may call"),
            Site::Lookup => "looking up a key calls".to_string(),
            Site::Ends => "a value may end here, and its end calls".to_string(),
        }
    }
}

/// One method the language calls without a call written: the body it reaches (`Key.equals`),
/// where, and what makes the call.
pub struct Unwritten {
    pub name: String,
    pub span: Span,
    pub site: Site,
}

/// Finds the calls that are not written, expression by expression, in the order `walk_expr`
/// gives them: an expression before those inside it.
pub struct Finder<'a> {
    fields: &'a Fields,
    /// The bodies a call may reach, by the name a call reaches them by: `Key.equals`.
    bodies: &'a HashSet<String>,
    /// The places read where they are, which do not end there: what `.name` follows, what is
    /// borrowed, what is compared or written into a text. By where they are written.
    in_place: HashSet<(usize, usize)>,
    /// The methods of `UNWRITTEN` each struct and enum has a body for, by its name.
    owned: HashMap<&'a str, Vec<&'static str>>,
    /// For each struct and enum, those methods of every one it reaches through its fields,
    /// itself among them: the body's name and the method.
    reached: HashMap<String, Vec<(String, &'static str)>>,
}

impl<'a> Finder<'a> {
    pub fn new(fields: &'a Fields, bodies: &'a HashSet<String>) -> Self {
        let mut owned: HashMap<&'a str, Vec<&'static str>> = HashMap::new();
        for name in bodies {
            let Some((owner, method)) = name.rsplit_once('.') else { continue };
            if let Some(method) = UNWRITTEN.iter().find(|each| **each == method) {
                owned.entry(owner).or_default().push(method);
            }
        }
        Finder { fields, bodies, in_place: HashSet::new(), owned, reached: HashMap::new() }
    }

    /// Starts on another body: where its places are written says nothing of those before.
    pub fn begin(&mut self) {
        self.in_place.clear();
    }

    /// The calls one expression makes without writing them, each body once.
    pub fn calls(&mut self, expr: &Expr) -> Vec<Unwritten> {
        let mut found: Vec<Unwritten> = Vec::new();
        let mut add = |finder: &mut Self, ty: &Ty, methods: &[&str], span: Span, site: Site| {
            let mut named = Vec::new();
            named_in(ty, &mut named);
            for owner in named {
                for (name, method) in finder.reach(&owner) {
                    if methods.contains(method) && !found.iter().any(|each| each.name == *name) {
                        found.push(Unwritten { name: name.clone(), span, site: site.clone() });
                    }
                }
            }
        };
        // What the expression reads where it is: none of it ends here.
        match &expr.kind {
            ExprKind::Method { recv, callee, .. } if !matches!(callee, Callee::Method { this: This::Value, .. }) => self.keep(recv),
            ExprKind::Field { recv, .. } | ExprKind::Index { recv, .. } | ExprKind::Slice { recv, .. } | ExprKind::Borrow { expr: recv, .. } | ExprKind::AsSlice(recv) | ExprKind::IsNull { expr: recv, .. } | ExprKind::IsVariant { expr: recv, .. } => self.keep(recv),
            ExprKind::Match { subject, borrowed: true, .. } => self.keep(subject),
            ExprKind::Binary(op, left, right) if op.is_comparison() => {
                self.keep(left);
                self.keep(right);
            }
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(value, _) = part {
                        self.keep(value);
                    }
                }
            }
            _ => {}
        }
        match &expr.kind {
            // `==` on a struct calls its `equals`, `<` its `compare`; a `HashMap` compared
            // looks its keys up.
            ExprKind::Binary(op, left, _) if op.is_comparison() => add(self, &left.ty, &["equals", "compare", "hash"], expr.span, Site::Operator(op.symbol())),
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(value, _) = part {
                        add(self, &value.ty, &["format"], value.span, Site::Text);
                    }
                }
            }
            ExprKind::Index { recv, kind: IndexKind::Map, .. } => add(self, &recv.ty, &["equals", "hash"], expr.span, Site::Lookup),
            // A `HashSet` or a `HashMap` written with its items hashes them.
            ExprKind::Collection { items: Some(_), .. } if matches!(expr.ty, Ty::Set(_) | Ty::Map(..)) => add(self, &expr.ty, &["equals", "hash"], expr.span, Site::Lookup),
            // A function of the language may do with what it is given whatever the language does
            // with a value: compare it, write it, copy it, end it.
            ExprKind::Call { name, name_span, args, callee } if self.language(name, callee) => {
                for arg in args {
                    add(self, &arg.ty, UNWRITTEN, *name_span, Site::Call(name.clone()));
                }
            }
            ExprKind::Method { recv, name, name_span, args, callee } if self.language(name, callee) => {
                for value in std::iter::once(&**recv).chain(args) {
                    add(self, &value.ty, UNWRITTEN, *name_span, Site::Call(name.clone()));
                }
            }
            _ => {}
        }
        // A value that is made here or moved here may end here, and is ended when it is written
        // over. What is borrowed is not ended by who borrows it.
        if !expr.ty.is_borrow() && !self.in_place.contains(&(expr.span.start, expr.span.end)) {
            add(self, &expr.ty, &["dispose"], expr.span, Site::Ends);
        }
        found
    }

    /// Whether a call runs a function of the language, not a body of the program or of the
    /// language's own module, a function value or a function of C.
    fn language(&self, name: &str, callee: &Callee) -> bool {
        match callee {
            Callee::Plain => !self.bodies.contains(name),
            Callee::Static { owner, name } => !self.bodies.contains(&format!("{owner}.{name}")),
            Callee::Method { owner, .. } => !self.bodies.contains(&format!("{owner}.{name}")),
            Callee::Value | Callee::FieldValue(_) | Callee::Interface { .. } | Callee::Extern | Callee::Variadic(_) | Callee::CValue(_) | Callee::CFieldValue(..) => false,
            _ => true,
        }
    }

    /// Records that a place is read where it is, with what wraps it at the same place.
    fn keep(&mut self, place: &Expr) {
        self.in_place.insert((place.span.start, place.span.end));
    }

    /// The methods of `UNWRITTEN` that a value of the struct or enum `name` reaches, its own
    /// and those of the values its fields hold, found once.
    fn reach(&mut self, name: &str) -> &[(String, &'static str)] {
        if !self.reached.contains_key(name) {
            let mut types: Vec<String> = vec![name.to_string()];
            let mut at = 0;
            while at < types.len() {
                let mut inner = Vec::new();
                for ty in self.fields.get(&types[at]).into_iter().flatten() {
                    named_in(ty, &mut inner);
                }
                for each in inner {
                    if !types.contains(&each) {
                        types.push(each);
                    }
                }
                at += 1;
            }
            let methods: Vec<(String, &'static str)> =
                types.iter().flat_map(|owner| self.owned.get(owner.as_str()).into_iter().flatten().map(move |method| (format!("{owner}.{method}"), *method))).collect();
            self.reached.insert(name.to_string(), methods);
        }
        &self.reached[name]
    }
}

/// The structs and enums a type names, those inside it too. A raw pointer and a function hold
/// no value the language calls a method of.
pub fn named_in(ty: &Ty, found: &mut Vec<String>) {
    match ty {
        // An interface of the program's own stands for every type that has it: `Fields` has
        // them under its name.
        Ty::Struct(name) | Ty::Enum(name) | Ty::Interface(name) => {
            if !found.contains(name) {
                found.push(name.clone());
            }
        }
        Ty::Ptr(inner)
        | Ty::Nullable(inner)
        | Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Array(inner, _)
        | Ty::Vector(inner, _)
        | Ty::Slice(inner)
        | Ty::Shared(inner, _)
        | Ty::Weak(inner, _)
        | Ty::Locked(inner)
        | Ty::Task(inner)
        | Ty::Channel(inner)
        | Ty::Sender(inner)
        | Ty::Atomic(inner)
        | Ty::Read(inner)
        | Ty::Ref(inner) => named_in(inner, found),
        Ty::Result(a, b) | Ty::Map(a, b) | Ty::Entry(a, b) => {
            named_in(a, found);
            named_in(b, found);
        }
        _ => {}
    }
}
