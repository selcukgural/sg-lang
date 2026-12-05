//! What the value of a static found when the program first uses it reads on the way: the
//! statics its initializer names, and those named in every function it calls, and in every
//! function those call. A static that needs itself, around any number of others, is a compile
//! error (see `check::statics_found`).

use crate::ast::*;
use crate::diag::Span;
use crate::unwritten::{Fields, Finder};
use std::collections::{HashMap, HashSet, VecDeque};

/// The statics the initializer `init` reads, through the calls to the bodies `bodies` holds
/// (each by the name a call reaches it by: `name`, `Owner.name`), each with where it is read.
pub fn statics_read(init: &Expr, bodies: &HashMap<String, &Func>, fields: &Fields) -> Vec<(String, Span)> {
    let names: HashSet<String> = bodies.keys().cloned().collect();
    let mut finder = Finder::new(fields, &names);
    let mut statics = Vec::new();
    let mut calls = VecDeque::new();
    crate::waits::walk_expr(init, &mut |expr| look(expr, &mut statics, &mut calls, &mut finder), &mut |_| {});
    let mut reached = HashSet::new();
    while let Some(name) = calls.pop_front() {
        if !reached.insert(name.clone()) {
            continue;
        }
        let Some(func) = bodies.get(&name) else { continue };
        finder.begin();
        crate::waits::walk_block(&func.body, &mut |expr| look(expr, &mut statics, &mut calls, &mut finder), &mut |_| {});
    }
    statics
}

fn look(expr: &Expr, statics: &mut Vec<(String, Span)>, calls: &mut VecDeque<String>, finder: &mut Finder) {
    match &expr.kind {
        ExprKind::Call { name, callee: Callee::Plain, .. } => calls.push_back(name.clone()),
        ExprKind::Call { callee: Callee::Static { owner, name }, .. } | ExprKind::Method { callee: Callee::Static { owner, name }, .. } => calls.push_back(format!("{owner}.{name}")),
        ExprKind::Method { name, callee: Callee::Method { owner, .. }, .. } => calls.push_back(format!("{owner}.{name}")),
        // A call through an interface may run the method of any type that has it.
        ExprKind::Method { callee: Callee::Interface { .. }, .. } => calls.extend(interface_targets(expr).map(|(target, _)| target)),
        ExprKind::Static(full) => statics.push((full.clone(), expr.span)),
        _ => {}
    }
    // The methods the language calls without a call written: `==` calls `equals`.
    calls.extend(finder.calls(expr).into_iter().map(|call| call.name));
}
