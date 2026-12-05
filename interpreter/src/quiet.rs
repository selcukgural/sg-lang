//! Where compiled code need not give what the program printed to C before a call of C (choice
//! 2406). The output of `print` waits in a block (`sg_out_put`), and before each call of C the
//! block goes into C's `stdout` (`sg_out_give`), so that it comes before what C writes there.
//! That give is a load and a branch, but it stands between the values of a loop and the C
//! compiler: a loop that calls a small function of C for each block of 16 bytes ran at a third
//! of its speed with it.
//!
//! A function is quiet when nothing it does, or calls, puts anything into the block: no `print`,
//! no write to a stream (which may be the output), no `await` (another task may print on the
//! thread meanwhile), no call through a function value or start of a task, and no call of a
//! function that is not quiet. A call of C does not make it loud: what C calls back of SG gives
//! the block before it returns. A quiet function is entered with the block given, so its calls
//! of C do not give it:
//!
//! - a function that is not quiet gives the block before it calls a quiet one that reaches C;
//! - a quiet one reached otherwise (an `export` function, one whose address is taken, a method
//!   the runtime calls on its own, the function that gives a static its value) gives it once
//!   where it starts, when it reaches C;
//! - in a function that is not quiet, a loop that is quiet is given the block once before it.
//!
//! When a method the runtime calls on its own (`format`, `equals`, `compare`, `hash`, `dispose`,
//! `clone`) is not quiet, no call it is made from is seen, so no function is quiet and every
//! call of C gives the block, as before. What another thread prints is not waited for: it may
//! come after what C writes, as it may when it prints after the give.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::waits::walk_block;

/// The functions and methods (`Owner.name`) that are quiet, those of them that reach C, and
/// those entered otherwise than by a call written in the program.
#[derive(Default)]
pub struct Quiet {
    /// False when a method the runtime calls on its own is not quiet: then nothing is.
    on: bool,
    /// Every function and method of SG looked at; a name of C or of the runtime is not here.
    looked_at: HashSet<String>,
    quiet: HashSet<String>,
    reaches_c: HashSet<String>,
    entered_otherwise: HashSet<String>,
}

impl Quiet {
    pub fn find(prog: &Program) -> Quiet {
        let mut bodies: HashMap<String, &Func> = HashMap::new();
        for func in prog.funcs.iter().filter(|func| func.foreign.is_none()) {
            bodies.insert(func.name.clone(), func);
        }
        let typed = prog.structs.iter().map(|decl| (&decl.name, &decl.methods)).chain(prog.enums.iter().map(|decl| (&decl.name, &decl.methods)));
        for (owner, methods) in typed {
            for method in methods {
                bodies.insert(format!("{owner}.{}", method.name), method);
            }
        }

        // What each body does by itself, and what it calls.
        struct Seen {
            loud: bool,
            calls_c: bool,
            calls: Vec<String>,
        }
        let mut seen: HashMap<&str, Seen> = HashMap::new();
        let mut addressed: HashSet<String> = HashSet::new();
        for (name, func) in &bodies {
            // A `yield` runs the body of a loop, which the function does not know: as a call
            // through a function value does.
            let mut body = Seen { loud: func.is_async || func.yields, calls_c: false, calls: Vec::new() };
            walk_block(
                &func.body,
                &mut |expr| {
                    body.loud |= loud_itself(expr);
                    body.calls_c |= calls_c(expr);
                    if let ExprKind::FuncRef(target) = &expr.kind {
                        addressed.insert(target.clone());
                    }
                    // A method in the table of a type for an interface is reached as one whose
                    // address is taken: no call of it is seen.
                    addressed.extend(prog.table_targets(expr));
                    if let Some((callee, _)) = crate::freestanding::calls(expr) {
                        body.calls.push(callee);
                    }
                },
                &mut |_| {},
            );
            seen.insert(name.as_str(), body);
        }
        for test in &prog.tests {
            walk_block(
                &test.body,
                &mut |expr| {
                    if let ExprKind::FuncRef(target) = &expr.kind {
                        addressed.insert(target.clone());
                    }
                    addressed.extend(prog.table_targets(expr));
                },
                &mut |_| {},
            );
        }

        // Loud spreads to every caller, until nothing changes.
        let mut loud: HashSet<&str> = seen.iter().filter(|(_, body)| body.loud).map(|(name, _)| *name).collect();
        loop {
            let more: Vec<&str> = seen.iter().filter(|(name, body)| !loud.contains(*name) && body.calls.iter().any(|callee| loud.contains(callee.as_str()))).map(|(name, _)| *name).collect();
            if more.is_empty() {
                break;
            }
            loud.extend(more);
        }
        let runtime_loud = loud.iter().any(|name| name.rsplit_once('.').is_some_and(|(_, method)| bodies.get(*name).is_some_and(|func| func.this.is_some()) && (crate::emit_c::RUNTIME_METHODS.contains(&method) || method == "clone")));
        if runtime_loud {
            return Quiet::default();
        }
        let quiet: HashSet<String> = seen.keys().filter(|name| !loud.contains(*name)).map(|name| name.to_string()).collect();

        // Reaching C spreads to every quiet caller the same way.
        let mut reaches_c: HashSet<String> = seen.iter().filter(|(name, body)| quiet.contains(**name) && body.calls_c).map(|(name, _)| name.to_string()).collect();
        loop {
            let more: Vec<String> = seen.iter().filter(|(name, body)| quiet.contains(**name) && !reaches_c.contains(**name) && body.calls.iter().any(|callee| reaches_c.contains(callee))).map(|(name, _)| name.to_string()).collect();
            if more.is_empty() {
                break;
            }
            reaches_c.extend(more);
        }

        let entered_otherwise = bodies
            .iter()
            .filter(|(name, func)| {
                let runtime = func.this.is_some() && (crate::emit_c::RUNTIME_METHODS.contains(&func.name.as_str()) || func.name == "clone");
                func.export || addressed.contains(*name) || runtime || name.ends_with("#init")
            })
            .map(|(name, _)| name.clone())
            .collect();
        Quiet { on: true, looked_at: bodies.into_keys().collect(), quiet, reaches_c, entered_otherwise }
    }

    /// Whether the function or method (`Owner.name`) puts nothing into the block of the output.
    pub fn is_quiet(&self, name: &str) -> bool {
        self.quiet.contains(name)
    }

    /// Whether a quiet function gives the block where it starts: it reaches C and is entered
    /// otherwise than by a call written in the program.
    pub fn gives_at_start(&self, name: &str) -> bool {
        self.reaches_c.contains(name) && self.entered_otherwise.contains(name)
    }

    /// Whether a call of this function, from where the block may hold output, is given the
    /// block first: it is quiet, reaches C, and does not give it itself.
    pub fn given_before_call(&self, name: &str) -> bool {
        self.reaches_c.contains(name) && !self.entered_otherwise.contains(name)
    }

    /// Whether a loop puts nothing into the block, and calls C or a quiet function that
    /// reaches C: given the block once before it, its calls of C do not give it.
    pub fn quiet_loop(&self, stmt: &Stmt) -> bool {
        let (mut loud, mut reaches) = (false, false);
        crate::waits::walk_stmt(
            stmt,
            &mut |expr| {
                loud |= loud_itself(expr);
                reaches |= calls_c(expr);
                if let Some((callee, _)) = crate::freestanding::calls(expr) {
                    // A function of C or of the runtime has no body here, and is neither.
                    if self.reaches_c.contains(&callee) {
                        reaches = true;
                    } else if self.looked_at.contains(&callee) && !self.quiet.contains(&callee) {
                        loud = true;
                    }
                }
            },
            &mut |_| {},
        );
        self.on && !loud && reaches
    }
}

/// What puts output into the block by itself, or may: `print`, a write to a stream, an
/// `await`, a call through a function value and the start of a task.
fn loud_itself(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Await(_) => true,
        ExprKind::Call { name, callee: Callee::Plain, .. } if name == "print" => true,
        ExprKind::Call { callee, .. } | ExprKind::Method { callee, .. } => {
            // A call through an interface is one through a function value: what it runs is
            // not known here.
            matches!(callee, Callee::Stream(_) | Callee::StreamAsync(_) | Callee::Value | Callee::FieldValue(_) | Callee::TaskRun | Callee::Interface { .. })
        }
        _ => false,
    }
}

/// Whether the expression calls C: a function of C, or one through a `CFunc`.
fn calls_c(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, .. } | ExprKind::Method { callee, .. } => matches!(callee, Callee::Extern | Callee::Variadic(_) | Callee::CValue(_) | Callee::CFieldValue(..)),
        _ => false,
    }
}
