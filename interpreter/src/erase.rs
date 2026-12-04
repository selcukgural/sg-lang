//! A distinct type, taken as the number it is.
//!
//! `distinct UserId = long` (choices 2705-2712) is a type of its own to the checker alone, which
//! keeps it apart from `long` and from every other distinct type. What runs a program, the
//! interpreter and the C back end, takes it as the alias of its base it is there: they read the
//! declarations through the aliases, and the types the checker wrote on the tree are changed
//! here, once a body is checked, every distinct type into its base. Nothing after the checker
//! meets a `Ty::Distinct`.

use crate::ast::*;
use crate::diag::Span;
use crate::types::Ty;

fn ty(ty: &mut Ty) {
    if ty.has_distinct() {
        *ty = ty.erased();
    }
}

/// Every type written on the statements of a body.
pub(crate) fn block(block: &mut Block) {
    block.iter_mut().for_each(stmt);
}

fn stmt(stmt: &mut Stmt) {
    match &mut stmt.kind {
        StmtKind::Let { init, .. } => expr(init),
        StmtKind::Assign { target, value, .. } => {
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
        StmtKind::Expr(value) | StmtKind::Discard(value) => expr(value),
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
        ExprKind::Variant { args, .. } | ExprKind::Allocate { args, .. } => args.iter_mut().for_each(self::expr),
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
    if !prog.aliases.iter().any(|alias| alias.distinct) {
        return;
    }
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
}

/// Where a distinct type is still written on the tree, if anywhere: a place this file does not
/// reach yet, told as a mistake of `sg` before the interpreter or the C back end meets it.
pub(crate) fn left(prog: &Program) -> Option<Span> {
    if !prog.aliases.iter().any(|alias| alias.distinct) {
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
