//! A distinct type, taken as the number it is.
//!
//! `distinct UserId = long` (choices 2705-2712) is a type of its own to the checker alone, which
//! keeps it apart from `long` and from every other distinct type. What runs a program, the
//! interpreter and the C back end, takes it as the alias of its base it is there: they read the
//! declarations through the aliases, and the types the checker wrote on the tree are changed
//! here, once a body is checked, every distinct type into its base. Nothing after the checker
//! meets a `Ty::Distinct`.

//!
//! One thing of it is kept: where arithmetic on a distinct type may panic, the hint of the panic.
//! The hint the base gives names its methods (`tryAdd`, `tryToByte()`), and a distinct type has
//! none, so the hint written here casts to the base first. `hints` gives them by place, and both
//! the interpreter and the C back end show the hint of a place in the stead of their own.

use crate::ast::*;
use crate::diag::Span;
use crate::types::{IntTy, Num, Ty};

/// An operand of arithmetic on a distinct type: where it is written, whether a cast takes it
/// without parentheses, and whether it is a number written in the program, which needs no cast.
struct Operand {
    span: Span,
    simple: bool,
    number: bool,
}

impl Operand {
    fn of(expr: &Expr) -> Operand {
        // `(Level)n * 30` casts `n` itself to the base, not the cast.
        if let ExprKind::Cast { ty: Ty::Distinct(..), expr: inner } = &expr.kind {
            return Operand::of(inner);
        }
        let number = match &expr.kind {
            ExprKind::Int(..) | ExprKind::Float(..) => true,
            ExprKind::Unary(UnOp::Neg, inner) => matches!(inner.kind, ExprKind::Int(..) | ExprKind::Float(..)),
            _ => false,
        };
        Operand { span: expr.span, simple: crate::check::is_simple(expr), number }
    }

    /// The operand as the base: `(byte)level`, `(byte)(a + b)`, and `1` as it is.
    fn cast(&self, base: &str, src: &str) -> String {
        let text = &src[self.span.start..self.span.end];
        match (self.number, self.simple || in_parentheses(text)) {
            (true, _) => text.to_string(),
            (false, true) => format!("({base}){text}"),
            (false, false) => format!("({base})({text})"),
        }
    }

    /// The operand as the base, as what a method is called on: `((byte)level)`.
    fn receiver(&self, base: &str, src: &str) -> String {
        let text = &src[self.span.start..self.span.end];
        match self.simple || in_parentheses(text) {
            true => format!("(({base}){text})"),
            false => format!("(({base})({text}))"),
        }
    }
}

/// Whether a text is one pair of parentheses around everything else, as `(a + b)` is and
/// `(a) + (b)` is not. A text with a quote in it is not looked into.
fn in_parentheses(text: &str) -> bool {
    if !text.starts_with('(') || !text.ends_with(')') || text.contains(['"', '\'']) {
        return false;
    }
    let mut depth = 0;
    for (at, found) in text.char_indices() {
        match found {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at == text.len() - 1;
        }
    }
    false
}

/// What may panic on a distinct type with a hint that names a method of the base.
enum Panics {
    /// `a + b`, `a -= b`, `a / b`.
    Binary(BinOp, Operand, Operand),
    /// `a << n`: the count may be of any integer type.
    Shift(Operand, u32),
    /// `-a`.
    Negate(Operand),
    /// `(byte)a`, from an integer and from a fractional number.
    Cast(Operand, IntTy, bool),
}

/// One place of a body where a distinct type may panic: the type, its base, and what is done.
struct Note {
    at: Span,
    own: String,
    base: &'static str,
    panics: Panics,
}

thread_local! {
    /// The notes of the bodies erased so far, for `hints`.
    static NOTES: std::cell::RefCell<Vec<Note>> = const { std::cell::RefCell::new(Vec::new()) };
    /// While the C back end takes each tuple type as the struct it makes of it (see `tuples`):
    /// the types of the items of each, and its name.
    static LOWER: std::cell::RefCell<Option<crate::tuples::Structs>> = const { std::cell::RefCell::new(None) };
}

fn lowering() -> bool {
    LOWER.with(|lower| lower.borrow().is_some())
}

/// Forgets the notes of a program checked before on this thread.
pub(crate) fn clear() {
    NOTES.with(|notes| notes.borrow_mut().clear());
}

fn note(at: Span, own: &Ty, panics: impl FnOnce(Num) -> Option<Panics>) {
    if lowering() {
        return;
    }
    let Ty::Distinct(name, num) = own.strip_borrow() else { return };
    if let Some(panics) = panics(*num) {
        NOTES.with(|notes| notes.borrow_mut().push(Note { at, own: name.clone(), base: num.name(), panics }));
    }
}

/// `a + b` and `a += b` on a distinct integer, where it is written.
fn note_binary(at: Span, op: BinOp, left: &Expr, right: &Expr) {
    // A number written in the program has the type of the other side.
    let own = if matches!(left.ty.strip_borrow(), Ty::Distinct(..)) { &left.ty } else { &right.ty };
    note(at, own, |num| {
        let Num::Int(base) = num else { return None };
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => Some(Panics::Binary(op, Operand::of(left), Operand::of(right))),
            BinOp::Shl | BinOp::Shr if matches!(left.ty.strip_borrow(), Ty::Distinct(..)) => Some(Panics::Shift(Operand::of(left), base.bits())),
            _ => None,
        }
    });
}

/// The hint of each place where arithmetic on a distinct type may panic, by where the place is
/// written, of the bodies erased since `clear`. Worded here: compiled code writes a hint as it is.
pub(crate) fn hints(src: &str) -> std::collections::BTreeMap<(usize, usize), String> {
    let notes = NOTES.with(|notes| std::mem::take(&mut *notes.borrow_mut()));
    let hint = |note: &Note| {
        let base = note.base;
        let said = match &note.panics {
            Panics::Binary(op, left, right) => {
                let (checked, wrapping) = match op {
                    BinOp::Add => ("tryAdd", Some("wrappingAdd")),
                    BinOp::Sub => ("trySubtract", Some("wrappingSubtract")),
                    BinOp::Mul => ("tryMultiply", Some("wrappingMultiply")),
                    _ => ("tryDivide", None),
                };
                let call = format!("`{}.{checked}({})` gives `null` instead", left.receiver(base, src), right.cast(base, src));
                match wrapping {
                    Some(wrapping) => format!("{call}, and `{wrapping}` wraps around"),
                    None => call,
                }
            }
            // Nothing here is a method the type lacks until the last part, which casts.
            Panics::Shift(left, bits) => {
                return crate::diag::worded(&format!("`& {}` on the count keeps it in range; `{}.rotateLeft(...)` and `rotateRight` turn the bits instead", bits - 1, left.receiver(base, src)));
            }
            Panics::Negate(inner) => format!("`{}.tryNegate()` gives `null` instead, and `wrappingNegate` wraps around", inner.receiver(base, src)),
            Panics::Cast(inner, to, false) => {
                format!("`{1}.tryTo{0}()` gives `null` when the value does not fit, and `wrappingTo{0}()` cuts it to size", to.title(), inner.receiver(base, src))
            }
            Panics::Cast(inner, to, true) => {
                format!("`{1}.tryTo{0}()` gives `null` when the value does not fit, and `saturatingTo{0}()` the nearest end", to.title(), inner.receiver(base, src))
            }
        };
        crate::diag::worded(&format!("`{}` has none of the methods of `{base}`: {said}", note.own))
    };
    notes.iter().map(|note| ((note.at.start, note.at.end), hint(note))).collect()
}

fn ty(ty: &mut Ty) {
    if ty.has_distinct() {
        *ty = ty.erased();
    }
    LOWER.with(|lower| {
        if let Some(structs) = &*lower.borrow() {
            if crate::tuples::holds_tuple(ty) {
                *ty = crate::tuples::lowered(ty, structs);
            }
        }
    });
}

/// Every type written on the statements of a body.
pub(crate) fn block(block: &mut Block) {
    block.iter_mut().for_each(stmt);
}

fn stmt(stmt: &mut Stmt) {
    match &mut stmt.kind {
        StmtKind::Let { init, .. } => expr(init),
        StmtKind::Assign { target, value, op, .. } => {
            if let Some(op) = op {
                note_binary(stmt.span, *op, target, value);
            }
            expr(target);
            expr(value);
        }
        StmtKind::If { cond, then, els, .. } => {
            expr(cond);
            block(then);
            els.iter_mut().for_each(block);
        }
        StmtKind::While { cond, body, .. } => {
            expr(cond);
            block(body);
        }
        StmtKind::For { from, to, body, .. } => {
            expr(from);
            expr(to);
            block(body);
        }
        StmtKind::ForEach { iter, body, .. } => {
            expr(iter);
            block(body);
        }
        StmtKind::As { value, body, .. } => {
            expr(value);
            block(body);
        }
        StmtKind::Lock { items, when, body, token, cancelled, .. } => {
            token.iter_mut().for_each(|token| expr(token));
            items.iter_mut().for_each(|item| expr(&mut item.value));
            when.iter_mut().for_each(|when| expr(when));
            block(body);
            cancelled.iter_mut().for_each(block);
        }
        StmtKind::Unsafe(body) => block(body),
        StmtKind::Return(value) => value.iter_mut().for_each(expr),
        StmtKind::Break(_) | StmtKind::Continue(_) | StmtKind::Const { .. } | StmtKind::Static { .. } => {}
        StmtKind::Expr(value) | StmtKind::Discard(value) | StmtKind::Yield(value) => expr(value),
    }
}

fn callee(callee: &mut Callee) {
    match callee {
        Callee::Clone(of) => ty(of),
        Callee::Variadic(types) | Callee::CValue(types) | Callee::CFieldValue(_, types) => types.iter_mut().for_each(ty),
        _ => {}
    }
}

/// The types written on an expression and on everything inside it.
pub(crate) fn expr(expr: &mut Expr) {
    match &expr.kind {
        ExprKind::Binary(op, left, right) => note_binary(expr.span, *op, left, right),
        ExprKind::Unary(UnOp::Neg, inner) => note(expr.span, &inner.ty, |num| matches!(num, Num::Int(_)).then(|| Panics::Negate(Operand::of(inner)))),
        ExprKind::Cast { ty: Ty::Int(to) | Ty::Distinct(_, Num::Int(to)), expr: inner } => {
            note(expr.span, &inner.ty, |num| Some(Panics::Cast(Operand::of(inner), *to, matches!(num, Num::Float(_)))));
        }
        _ => {}
    }
    ty(&mut expr.ty);
    match &mut expr.kind {
        ExprKind::Int(..)
        | ExprKind::Float(..)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Null
        | ExprKind::Var(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::Embed(_)
        | ExprKind::FuncRef(_)
        | ExprKind::CVar(_)
        | ExprKind::End => {}
        ExprKind::SizeOf { of, .. } => ty(of),
        ExprKind::Constant { ty: of, .. } => ty(of),
        ExprKind::Interp(parts) => {
            for part in parts {
                if let InterpPart::Expr(value, _) = part {
                    self::expr(value);
                }
            }
        }
        ExprKind::Cast { ty: to, expr: inner } => {
            ty(to);
            self::expr(inner);
        }
        ExprKind::Widen(to, inner) => {
            ty(to);
            self::expr(inner);
        }
        ExprKind::Field { recv: inner, .. }
        | ExprKind::Unary(_, inner)
        | ExprKind::New(inner)
        | ExprKind::Atomic(inner)
        | ExprKind::NewShared { value: inner, .. }
        | ExprKind::Open { inner, .. }
        | ExprKind::Within(inner)
        | ExprKind::Share(inner)
        | ExprKind::WeakOf(inner)
        | ExprKind::IsNull { expr: inner, .. }
        | ExprKind::Try { expr: inner, .. }
        | ExprKind::Await(inner)
        | ExprKind::Unsafe(inner)
        | ExprKind::RawCast { expr: inner, .. }
        | ExprKind::Unbox(inner)
        | ExprKind::AsSlice(inner)
        | ExprKind::AsInterface { inner, .. }
        | ExprKind::Load(inner)
        | ExprKind::Borrow { expr: inner, .. }
        | ExprKind::IsVariant { expr: inner, .. } => self::expr(inner),
        ExprKind::Binary(_, left, right) | ExprKind::Coalesce { left, right, .. } | ExprKind::Index { recv: left, index: right, .. } => {
            self::expr(left);
            self::expr(right);
        }
        ExprKind::Cond { cond, then, els } => {
            self::expr(cond);
            self::expr(then);
            self::expr(els);
        }
        ExprKind::Call { args, callee: called, .. } => {
            callee(called);
            args.iter_mut().for_each(self::expr);
        }
        ExprKind::Variant { args, .. } | ExprKind::Allocate { args, .. } | ExprKind::Tuple(args) => args.iter_mut().for_each(self::expr),
        ExprKind::Method { recv, args, callee: called, .. } => {
            callee(called);
            self::expr(recv);
            args.iter_mut().for_each(self::expr);
        }
        ExprKind::Collection { args, items, .. } => {
            args.iter_mut().for_each(self::expr);
            for item in items.iter_mut().flatten() {
                item.values.iter_mut().for_each(self::expr);
            }
        }
        ExprKind::Array { args, items, .. } => {
            args.iter_mut().for_each(self::expr);
            items.iter_mut().flatten().for_each(self::expr);
        }
        ExprKind::Slice { recv, from, to } => {
            self::expr(recv);
            from.iter_mut().chain(to.iter_mut()).for_each(|end| self::expr(end));
        }
        ExprKind::StructLit { fields, .. } => fields.iter_mut().for_each(|field| self::expr(&mut field.value)),
        ExprKind::With { base, fields } => {
            self::expr(base);
            fields.iter_mut().for_each(|field| self::expr(&mut field.value));
        }
        ExprKind::Return(value) => value.iter_mut().for_each(|value| self::expr(value)),
        ExprKind::Match { subject, arms, .. } => {
            self::expr(subject);
            for arm in arms {
                arm.guard.iter_mut().for_each(self::expr);
                arm.value.iter_mut().for_each(self::expr);
                block(&mut arm.body);
            }
        }
        ExprKind::Select { arms, token, .. } => {
            token.iter_mut().for_each(|token| self::expr(token));
            for arm in arms {
                arm.op.call_mut().into_iter().for_each(self::expr);
                arm.value.iter_mut().for_each(self::expr);
                block(&mut arm.body);
            }
        }
    }
    // An item read by its name (`r.quotient`) is the field at its place.
    if let ExprKind::Field { recv, name, index, .. } = &mut expr.kind {
        let mut owner = recv.ty.strip_borrow();
        while let Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Nullable(inner) = owner {
            owner = inner.strip_borrow();
        }
        if matches!(owner, Ty::Struct(of) if of.starts_with(crate::tuples::PREFIX)) {
            *name = index.to_string();
        }
    }
    // `(a, b)` is a value of the struct its type is now.
    if let (ExprKind::Tuple(_), Ty::Struct(name)) = (&expr.kind, &expr.ty) {
        let name = name.clone();
        let ExprKind::Tuple(items) = std::mem::replace(&mut expr.kind, ExprKind::Null) else { unreachable!("tested above") };
        let fields = items.into_iter().enumerate().map(|(index, value)| FieldInit { name: index.to_string(), span: value.span, value, index }).collect();
        expr.kind = ExprKind::StructLit { name, name_span: expr.span, types: Vec::new(), fields };
    }
}

fn default(default: &mut Option<FieldDefault>) {
    if let Some(FieldDefault::Expr(value)) = default {
        expr(value);
    }
}

fn func(func: &mut Func) {
    func.params.iter_mut().for_each(|param| default(&mut param.default));
    block(&mut func.body);
}

/// The whole program, when it declares a distinct type: every body and every value written
/// outside one, and what the checker noted of the functions and variables of C and of the consts.
pub(crate) fn program(prog: &mut Program) {
    if !prog.aliases.iter().any(|alias| alias.distinct) && !prog.labeled {
        return;
    }
    walk(prog);
}

/// Every tuple type on the tree as the struct of C made of it (see `tuples`), and every `(a,
/// b)` as a value of that struct.
pub(crate) fn lower(prog: &mut Program, structs: crate::tuples::Structs) {
    LOWER.with(|lower| *lower.borrow_mut() = Some(structs));
    walk(prog);
    LOWER.with(|lower| *lower.borrow_mut() = None);
}

fn walk(prog: &mut Program) {
    prog.funcs.iter_mut().for_each(func);
    for decl in &mut prog.structs {
        decl.fields.iter_mut().for_each(|field| default(&mut field.default));
        decl.methods.iter_mut().for_each(func);
    }
    for decl in &mut prog.enums {
        for variant in &mut decl.variants {
            variant.fields.iter_mut().for_each(|field| default(&mut field.default));
        }
        decl.methods.iter_mut().for_each(func);
    }
    prog.tests.iter_mut().for_each(|test| block(&mut test.body));
    prog.consts.iter_mut().for_each(|decl| expr(&mut decl.init));
    for (params, ret) in prog.foreign.values_mut().chain(prog.exported.values_mut()) {
        params.iter_mut().for_each(ty);
        ty(ret);
    }
    prog.cvar_types.values_mut().for_each(ty);
    prog.const_values.values_mut().for_each(|(of, _)| ty(of));
    prog.type_args.iter_mut().for_each(ty);
}

/// Where a distinct type is still written on the tree, if anywhere: a place this file does not
/// reach yet, told as a mistake of `sg` before the interpreter or the C back end meets it.
pub(crate) fn left(prog: &Program) -> Option<Span> {
    if !prog.aliases.iter().any(|alias| alias.distinct) && !prog.labeled {
        return None;
    }
    let mut found = None;
    let mut each = |expr: &Expr| {
        let kept = match &expr.kind {
            ExprKind::Cast { ty, .. } | ExprKind::Widen(ty, _) | ExprKind::Constant { ty, .. } | ExprKind::SizeOf { of: ty, .. } => ty.has_distinct(),
            ExprKind::Call { callee: Callee::Clone(ty), .. } | ExprKind::Method { callee: Callee::Clone(ty), .. } => ty.has_distinct(),
            _ => false,
        };
        if found.is_none() && (kept || expr.ty.has_distinct()) {
            found = Some(expr.span);
        }
    };
    let funcs = prog.funcs.iter().chain(prog.structs.iter().flat_map(|decl| &decl.methods)).chain(prog.enums.iter().flat_map(|decl| &decl.methods));
    for stmt in funcs.map(|func| &func.body).chain(prog.tests.iter().map(|test| &test.body)).flatten() {
        crate::waits::walk_stmt(stmt, &mut each, &mut |_| {});
    }
    for decl in &prog.consts {
        crate::waits::walk_expr(&decl.init, &mut each, &mut |_| {});
    }
    found
}
