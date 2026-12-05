//! What compiled code leaves out because nothing calls it: the functions and methods no call
//! reaches from where the program starts. A program that uses one function of a package, or of
//! the language's own module, is given that function and what it calls, not the whole package;
//! the C is smaller and compiles sooner, and what only an unused function needs of the runtime
//! (threads, the watcher of folders, the network) is not in the program at all.
//!
//! The program starts at `main`, at each `export` function (which C calls) and, in the program
//! of tests, at each `test` block; without an operating system also at the functions its runtime
//! calls (`FREESTANDING_HOOKS`). A call by name, a function whose address is taken and the
//! function that gives a static its value (see `freestanding::calls`) reach a function. The
//! methods the runtime calls on its own (`RUNTIME_METHODS`, and `clone`, which a copy made by
//! the language calls for a field) are kept for every type that has them. A value made one of
//! an interface (`ref circle` where a `ref IShape` goes) reaches the methods of its type that
//! the interface declares: the table made there holds their addresses.

use std::collections::{BTreeSet, HashMap};

use crate::ast::*;
use crate::waits::{walk_block, walk_here};

/// The methods compiled code calls without a call written in the program: those the runtime
/// calls, and `clone`, which a copy of an `IClonable` value made by the language calls for a field
/// whose type has its own.
fn called_by_runtime(name: &str) -> bool {
    crate::emit_c::RUNTIME_METHODS.contains(&name) || name == "clone"
}

/// The functions the runtime of a program without an operating system calls: `onPanic` with the
/// message of a panic, and `allocate` and `release` for the memory of its values.
const FREESTANDING_HOOKS: [&str; 3] = ["onPanic", "allocate", "release"];

/// The functions and methods (`Owner.name`) of the program that compiled code leaves out:
/// those `left_out` already names, and those nothing reaches. `tests`: the program runs the
/// `test` blocks in place of `main`.
pub fn left_out(prog: &Program, tests: bool) -> BTreeSet<String> {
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

    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut work: Vec<String> = Vec::new();
    let reach = |name: String, reached: &mut BTreeSet<String>, work: &mut Vec<String>| {
        if bodies.contains_key(&name) && !prog.left_out.contains(&name) && reached.insert(name.clone()) {
            work.push(name);
        }
    };
    for func in &prog.funcs {
        if func.name == "main" || func.export || (prog.freestanding && FREESTANDING_HOOKS.contains(&func.name.as_str())) {
            reach(func.name.clone(), &mut reached, &mut work);
        }
    }
    for (name, func) in &bodies {
        if func.this.is_some() && called_by_runtime(&func.name) {
            reach(name.clone(), &mut reached, &mut work);
        }
    }
    let mut found: Vec<String> = Vec::new();
    if tests {
        for test in &prog.tests {
            calls_in(prog, &test.body, prog.freestanding, &mut found);
        }
    }
    for name in found.drain(..) {
        reach(name, &mut reached, &mut work);
    }
    while let Some(name) = work.pop() {
        calls_in(prog, &bodies[&name].body, prog.freestanding, &mut found);
        for callee in found.drain(..) {
            reach(callee, &mut reached, &mut work);
        }
    }

    let mut out = prog.left_out.clone();
    out.extend(bodies.into_keys().filter(|name| !reached.contains(name)));
    out
}

/// The functions a body calls, as `freestanding::calls` names them. Of an `if` on the
/// operating system only the branch compiled code writes is walked: that of this system, or
/// with no operating system both, which keeps more than is written but never less.
fn calls_in(prog: &Program, body: &Block, freestanding: bool, found: &mut Vec<String>) {
    let mut each = |expr: &Expr| {
        if let Some((name, _)) = crate::freestanding::calls(expr) {
            found.push(name);
        }
        // A value made one of an interface: the table of its type holds each method the
        // interface declares, and a call through the interface runs it.
        found.extend(prog.table_targets(expr));
    };
    match freestanding {
        true => walk_block(body, &mut each, &mut |_| {}),
        false => {
            for stmt in body {
                walk_here(stmt, &mut each);
            }
        }
    }
}
