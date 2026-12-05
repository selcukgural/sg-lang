//! A copy of a generic function, struct or union for one list of types.
//!
//! `T larger<T>(T a, T b) where T : IComparable` is written once and compiled once for each list
//! of types it is called with (choices 2812, 2827). The checker reads the function as written
//! one time, with `T` a type of which only its `where` is known; then, for each list of types a
//! call names or its arguments give, it makes a copy of the function as the parser left it and
//! reads the copy as any other function. Here the copy is made: its name is `larger<int>`, and
//! every `T` written in it, in its signature and in its body, becomes `#g3`, the place of the
//! type in the list the checker keeps (`Program::type_args`). No name can be written so, and
//! both the checker and the C back end read it back from the list, whatever is written around
//! it (`T?`, `List<T>`, `shared T`). The interpreter and the C back end meet only the copies.

use crate::ast::*;

/// The copy of `template` named `name`, with each of its type parameters written as its place
/// in the list of the types of all copies: the first of them is at `first`.
pub(crate) fn copy(template: &Func, name: String, types: &[crate::types::Ty], first: usize) -> Func {
    let mut made = template.clone();
    let names: Vec<String> = template.generics.iter().map(|param| param.name.clone()).collect();
    each_type(&mut made, &mut Visit { ty: &mut |ty| placed(ty, &names, first), expr: &mut |_| {} });
    made.made_of = Some((template.name.clone(), types.to_vec()));
    made.name = name;
    made.generics = Vec::new();
    made
}

/// A type written with the name of a type parameter becomes its place in the list of types.
fn placed(ty: &mut TypeExpr, names: &[String], first: usize) {
    if let (Some(place), true) = (names.iter().position(|param| *param == ty.name), ty.args.is_empty()) {
        ty.name = format!("{TYPE_ARG}{}", first + place);
    }
}

/// The copy of the generic struct `template` named `name`, `Stack<int>`: its fields, with each
/// type parameter of the struct written as its place in the list of the types of all copies, as
/// in a copy of a generic function. Its methods are copied one by one, each when it is called
/// (`copy_method`): a method nothing calls is not compiled for these types.
pub(crate) fn copy_struct(template: &StructDecl, name: String, types: &[crate::types::Ty], first: usize) -> StructDecl {
    let names: Vec<String> = template.generics.iter().map(|param| param.name.clone()).collect();
    let fields = template.fields.iter().map(|field| copy_field(field, &names, first)).collect();
    StructDecl {
        public: template.public,
        name,
        name_span: template.name_span,
        sources: template.sources.clone(),
        generics: Vec::new(),
        made_of: Some((template.name.clone(), types.to_vec())),
        interfaces: template.interfaces.clone(),
        fields,
        methods: Vec::new(),
        generic_methods: Vec::new(),
        opaque: false,
        layout: LayoutDecl::default(),
    }
}

/// A field of a generic struct, or of a variant of a generic union, in a copy: each type
/// parameter written in its type and in its default value as its place in the list of types.
fn copy_field(field: &FieldDecl, names: &[String], first: usize) -> FieldDecl {
    let mut ty = field.ty.clone();
    type_expr(&mut ty, &mut Visit { ty: &mut |ty| placed(ty, names, first), expr: &mut |_| {} });
    let default = field.default.clone().map(|mut default| {
        if let FieldDefault::Expr(value) = &mut default {
            in_expr(value, names, first);
        }
        default
    });
    FieldDecl { public: field.public, readonly: field.readonly, ty, name: field.name.clone(), span: field.span, bits: field.bits, align: field.align, default }
}

/// The copy of the generic union `template` named `name`, `Option<int>`: its variants, with
/// each type parameter of the union written as its place in the list of the types of all
/// copies, as in a copy of a generic struct. Its methods are copied one by one, as theirs are.
pub(crate) fn copy_union(template: &EnumDecl, name: String, types: &[crate::types::Ty], first: usize) -> EnumDecl {
    let names: Vec<String> = template.generics.iter().map(|param| param.name.clone()).collect();
    let variants = template
        .variants
        .iter()
        .map(|variant| VariantDecl { name: variant.name.clone(), span: variant.span, fields: variant.fields.iter().map(|field| copy_field(field, &names, first)).collect(), number: variant.number.clone() })
        .collect();
    EnumDecl {
        public: template.public,
        name,
        name_span: template.name_span,
        sources: template.sources.clone(),
        generics: Vec::new(),
        made_of: Some((template.name.clone(), types.to_vec())),
        interfaces: template.interfaces.clone(),
        numbers: None,
        flags: None,
        variants,
        methods: Vec::new(),
        generic_methods: Vec::new(),
    }
}

/// The copy of the method `name` among `methods`, those of the generic struct or union
/// `template` whose type parameters are `generics`, for the copy of the type whose types are at
/// `first` in the list of the types of all copies.
pub(crate) fn copy_method(template: &str, generics: &[TypeParam], methods: &[Func], name: &str, types: &[crate::types::Ty], first: usize) -> Option<Func> {
    let names: Vec<String> = generics.iter().map(|param| param.name.clone()).collect();
    let mut made = methods.iter().find(|method| method.name == name)?.clone();
    each_type(&mut made, &mut Visit { ty: &mut |ty| placed(ty, &names, first), expr: &mut |_| {} });
    made.made_of = Some((template.to_string(), types.to_vec()));
    made.owner_generics = Vec::new();
    Some(made)
}

/// Every type written in an expression, the name of a type parameter as its place in the list
/// of types: the default value of a field of a generic struct, read for one list of types.
pub(crate) fn in_expr(value: &mut Expr, names: &[String], first: usize) {
    expr(value, &mut Visit { ty: &mut |ty| placed(ty, names, first), expr: &mut |_| {} });
}

/// What is done with each type written and with each expression, as a body is walked.
pub(crate) struct Visit<'v> {
    pub ty: &'v mut dyn FnMut(&mut TypeExpr),
    /// Called with an expression before what is inside it is walked.
    pub expr: &'v mut dyn FnMut(&mut Expr),
}

/// Every expression of a body, one that holds others before them.
pub(crate) fn each_expr(body: &mut Block, on: &mut dyn FnMut(&mut Expr)) {
    block(body, &mut Visit { ty: &mut |_| {}, expr: on });
}

/// Every type written in a function, in its signature and in its body, a type inside another
/// (`List<T>`) after it.
fn each_type(func: &mut Func, on: &mut Visit) {
    type_expr(&mut func.ret, on);
    func.this_ty.iter_mut().for_each(|ty| type_expr(ty, on));
    for param in &mut func.params {
        type_expr(&mut param.ty, on);
        if let Some(FieldDefault::Expr(value)) = &mut param.default {
            expr(value, on);
        }
    }
    block(&mut func.body, on);
}

fn type_expr(ty: &mut TypeExpr, on: &mut Visit) {
    (on.ty)(ty);
    ty.args.iter_mut().for_each(|arg| type_expr(arg, on));
}

fn block(block: &mut Block, on: &mut Visit) {
    block.iter_mut().for_each(|stmt| self::stmt(stmt, on));
}

fn stmt(stmt: &mut Stmt, on: &mut Visit) {
    match &mut stmt.kind {
        StmtKind::Let { ty, init, .. } => {
            ty.iter_mut().for_each(|ty| type_expr(ty, on));
            expr(init, on);
        }
        StmtKind::Assign { target, value, .. } => {
            expr(target, on);
            expr(value, on);
        }
        StmtKind::If { cond, then, els, .. } => {
            expr(cond, on);
            block(then, on);
            els.iter_mut().for_each(|els| block(els, on));
        }
        StmtKind::While { cond, body, .. } => {
            expr(cond, on);
            block(body, on);
        }
        StmtKind::For { from, to, body, .. } => {
            expr(from, on);
            expr(to, on);
            block(body, on);
        }
        StmtKind::ForEach { iter, body, .. } => {
            expr(iter, on);
            block(body, on);
        }
        StmtKind::As { value, body, .. } => {
            expr(value, on);
            block(body, on);
        }
        StmtKind::Lock { items, when, body, token, cancelled, .. } => {
            token.iter_mut().for_each(|token| expr(token, on));
            items.iter_mut().for_each(|item| expr(&mut item.value, on));
            when.iter_mut().for_each(|when| expr(when, on));
            block(body, on);
            cancelled.iter_mut().for_each(|cancelled| block(cancelled, on));
        }
        StmtKind::Unsafe(body) => block(body, on),
        StmtKind::Return(value) => value.iter_mut().for_each(|value| expr(value, on)),
        StmtKind::Break(_) | StmtKind::Continue(_) | StmtKind::Const { .. } | StmtKind::Static { .. } => {}
        StmtKind::Expr(value) | StmtKind::Discard(value) | StmtKind::Yield(value) => expr(value, on),
    }
}

fn expr(expr: &mut Expr, on: &mut Visit) {
    (on.expr)(expr);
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
        | ExprKind::Constant { .. }
        | ExprKind::End => {}
        ExprKind::Interp(parts) => {
            for part in parts {
                if let InterpPart::Expr(value, _) = part {
                    self::expr(value, on);
                }
            }
        }
        ExprKind::SizeOf { item, .. } => type_expr(item, on),
        ExprKind::RawCast { ty, expr: inner } => {
            type_expr(ty, on);
            self::expr(inner, on);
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
        | ExprKind::Unbox(inner)
        | ExprKind::AsSlice(inner)
        | ExprKind::AsInterface { inner, .. }
        | ExprKind::Load(inner)
        | ExprKind::Cast { expr: inner, .. }
        | ExprKind::Widen(_, inner)
        | ExprKind::Borrow { expr: inner, .. }
        | ExprKind::IsVariant { expr: inner, .. } => self::expr(inner, on),
        ExprKind::Binary(_, left, right) | ExprKind::Coalesce { left, right, .. } | ExprKind::Index { recv: left, index: right, .. } => {
            self::expr(left, on);
            self::expr(right, on);
        }
        ExprKind::Cond { cond, then, els } => {
            self::expr(cond, on);
            self::expr(then, on);
            self::expr(els, on);
        }
        ExprKind::Call { args, callee, .. } => {
            if let Callee::Typed(types) = callee {
                types.iter_mut().for_each(|ty| type_expr(ty, on));
            }
            args.iter_mut().for_each(|arg| self::expr(arg, on));
        }
        ExprKind::Variant { args, .. } | ExprKind::Tuple(args) => args.iter_mut().for_each(|arg| self::expr(arg, on)),
        ExprKind::Allocate { item, args } => {
            type_expr(item, on);
            args.iter_mut().for_each(|arg| self::expr(arg, on));
        }
        ExprKind::Method { recv, args, .. } => {
            self::expr(recv, on);
            args.iter_mut().for_each(|arg| self::expr(arg, on));
        }
        ExprKind::Collection { ty, args, items } => {
            type_expr(ty, on);
            args.iter_mut().for_each(|arg| self::expr(arg, on));
            for item in items.iter_mut().flatten() {
                item.values.iter_mut().for_each(|value| self::expr(value, on));
            }
        }
        ExprKind::Array { ty, args, items } => {
            type_expr(ty, on);
            args.iter_mut().for_each(|arg| self::expr(arg, on));
            items.iter_mut().flatten().for_each(|item| self::expr(item, on));
        }
        ExprKind::Slice { recv, from, to } => {
            self::expr(recv, on);
            from.iter_mut().chain(to.iter_mut()).for_each(|end| self::expr(end, on));
        }
        ExprKind::StructLit { types, fields, .. } => {
            types.iter_mut().for_each(|ty| type_expr(ty, on));
            fields.iter_mut().for_each(|field| self::expr(&mut field.value, on));
        }
        ExprKind::With { base, fields } => {
            self::expr(base, on);
            fields.iter_mut().for_each(|field| self::expr(&mut field.value, on));
        }
        ExprKind::Return(value) => value.iter_mut().for_each(|value| self::expr(value, on)),
        ExprKind::Match { subject, arms, .. } => {
            self::expr(subject, on);
            for arm in arms {
                arm.guard.iter_mut().for_each(|guard| self::expr(guard, on));
                arm.value.iter_mut().for_each(|value| self::expr(value, on));
                block(&mut arm.body, on);
            }
        }
        ExprKind::Select { arms, token, .. } => {
            token.iter_mut().for_each(|token| self::expr(token, on));
            for arm in arms {
                arm.op.call_mut().into_iter().for_each(|call| self::expr(call, on));
                arm.value.iter_mut().for_each(|value| self::expr(value, on));
                block(&mut arm.body, on);
            }
        }
    }
}
