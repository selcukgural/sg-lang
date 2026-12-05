//! The header of a library built from SG (`sg build --library` or `--shared`): the `export`
//! functions as C declares them, with the types they take and give, each under the name it has
//! in SG. A struct or an enum C holds by its address is declared without its fields; a struct
//! of plain data is written out, laid out as SG lays it out.

use std::fmt::Write;

use crate::ast::{short_name, Program};
use crate::types::{FloatTy, IntTy, Ty};

/// The header of the library `name` (its file is `name.h`); `links` are what a program that
/// links the static library adds after it.
pub fn header(prog: &Program, name: &str, links: &[String]) -> String {
    let guard = macro_name(name);
    let api = format!("{guard}_API");
    let funcs: Vec<&crate::ast::Func> = prog.funcs.iter().filter(|func| func.export).collect();

    // What the functions name: the types C holds by their address, and the plain structs,
    // each after those it holds.
    let mut found = Named::default();
    for func in &funcs {
        let (params, ret) = &prog.exported_named[&func.name];
        for ty in params.iter().chain([ret]) {
            named(ty, prog, &mut found);
        }
    }
    let Named { handles, plain, vectors, distinct, .. } = found;
    let (plain, mut ahead) = in_order(&plain, prog);
    // A pointer to a function as a field of a plain struct is named by its struct and field.
    let mut callbacks: Callbacks = Vec::new();
    let mut callback_text = String::new();
    for full in &plain {
        let decl = prog.structs.iter().find(|decl| decl.name == *full).expect("a plain struct is declared");
        for (field, ty) in decl.fields.iter().zip(fields(prog, full)) {
            let ty = crate::raw::array_parts(ty).0;
            if matches!(ty, Ty::CFunc(..)) && callback(&callbacks, ty).is_none() {
                let typedef = format!("{}_{}", short_name(full), field.name);
                let _ = writeln!(callback_text, "typedef {};", declare(ty, &typedef, &callbacks));
                callbacks.push((ty.clone(), typedef));
                // The plain structs it names are named before it.
                let mut named = Vec::new();
                structs_named(ty, prog, &mut named);
                for full in named {
                    if !ahead.contains(&full) {
                        ahead.push(full);
                    }
                }
            }
        }
    }

    // The name is the folder's or the file's, which may hold anything a file name may: in the
    // comment it is shown with what is not a letter, a digit, `_`, `.` or `-` as `_`, so that it
    // cannot end the comment, nor be read by a shell that is given the line (choice 2605).
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' }).collect();
    let mut text = String::new();
    let _ = writeln!(text, "/* {name}.h: the functions of the library {name}, written in SG, as C calls them.");
    let _ = writeln!(text, "   Written by `sg build`; it is written again with the library, so it is not changed by hand.");
    let static_links = if links.is_empty() { String::new() } else { format!(" {}", links.join(" ")) };
    let _ = writeln!(text, "   A program links the static library with `lib{name}.a{static_links} -lm -pthread`,");
    let _ = writeln!(text, "   and the shared one with `-l{name}`. On Windows it links `{name}.lib{static_links}`, with");
    let _ = writeln!(text, "   {guard}_STATIC defined, or `{name}.dll.lib`, and finds `{name}.dll` beside itself. */");
    let _ = writeln!(text, "#ifndef {guard}_H\n#define {guard}_H\n");
    text.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\n");
    let _ = writeln!(text, "/* On Windows a program that uses the DLL imports its functions; one that links the static");
    let _ = writeln!(text, "   library defines {guard}_STATIC first. */");
    let _ = writeln!(text, "#if defined(_WIN32) && !defined({guard}_STATIC)\n#define {api} __declspec(dllimport)\n#else\n#define {api}\n#endif\n");
    if !plain.is_empty() {
        text.push_str(crate::raw::C_ALIGNED);
        text.push('\n');
    }
    text.push_str("#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");
    if !distinct.is_empty() {
        text.push_str("/* Distinct types of SG: each the number it is made of, under its own name. */\n");
        for (full, base) in &distinct {
            let _ = writeln!(text, "typedef {};", declare(base, short_name(full), &Vec::new()));
        }
        text.push('\n');
    }
    if !handles.is_empty() {
        text.push_str("/* Values of SG that C holds by their address: made, lent and given back only through the\n   functions below. */\n");
        for full in &handles {
            let short = short_name(full);
            let _ = writeln!(text, "typedef struct {short} {short};");
        }
        text.push('\n');
    }
    if !vectors.is_empty() {
        text.push_str("/* Vectors of C, each aligned to its size; a vector of the machine's own type with the same\n   items and count (`uint8x16_t`, `__m128`) is taken for one. */\n");
        for (_, typedef) in &vectors {
            let _ = writeln!(text, "{typedef}");
        }
        text.push('\n');
    }
    if !plain.is_empty() {
        text.push_str("/* Plain data, laid out as SG lays it out. */\n");
        // A struct that a struct before it or a pointer to a function points at is named before
        // the first of them.
        for full in &ahead {
            let kind = if prog.plain[full].union { "union" } else { "struct" };
            let short = short_name(full);
            let _ = writeln!(text, "typedef {kind} {short} {short};");
        }
    }
    text.push_str(&callback_text);
    if !plain.is_empty() {
        for full in &plain {
            let decl = prog.structs.iter().find(|decl| decl.name == *full).expect("a plain struct is declared");
            let names: Vec<&str> = decl.fields.iter().map(|field| field.name.as_str()).collect();
            let c_type = |ty: &Ty| match callback(&callbacks, ty) {
                Some(typedef) => typedef.to_string(),
                None => declare(ty, "", &callbacks),
            };
            // Each field under the type written, a distinct type by its name (choice 2788).
            let plain = crate::raw::Plain { fields: fields(prog, full).to_vec(), ..prog.plain[full].clone() };
            text.push_str(&crate::raw::c_definition(short_name(full), &plain, &c_type, &|at| names[at].to_string()));
        }
        text.push('\n');
    }
    for func in &funcs {
        let (params, ret) = &prog.exported_named[&func.name];
        let list: Vec<String> = params.iter().zip(&func.params).map(|(ty, param)| declare(ty, &param_name(&param.name), &callbacks)).collect();
        let list = if list.is_empty() { "void".to_string() } else { list.join(", ") };
        let _ = writeln!(text, "{api} {};", declare(ret, &format!("{}({list})", short_name(&func.name)), &callbacks));
    }
    text.push_str("\n#ifdef __cplusplus\n}\n#endif\n\n");
    let _ = writeln!(text, "#endif");
    text
}

/// The pointers to functions that fields of plain structs hold, each with the name of its
/// `typedef`.
type Callbacks = Vec<(Ty, String)>;

fn callback<'c>(callbacks: &'c Callbacks, ty: &Ty) -> Option<&'c str> {
    callbacks.iter().find(|(known, _)| known == ty).map(|(_, name)| name.as_str())
}

/// The plain structs a pointer to a function names, in its parameters or what it gives.
fn structs_named(ty: &Ty, prog: &Program, out: &mut Vec<String>) {
    match ty {
        Ty::Struct(name) if prog.plain.contains_key(name) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        Ty::Ptr(inner) | Ty::Nullable(inner) | Ty::Read(inner) | Ty::Ref(inner) | Ty::Raw(inner) | Ty::Array(inner, _) | Ty::Atomic(inner) => structs_named(inner, prog, out),
        Ty::CFunc(params, ret) => {
            for inner in params.iter().chain([&**ret]) {
                structs_named(inner, prog, out);
            }
        }
        _ => {}
    }
}

/// The name of the macros of a library: `calc-lib` gives `CALC_LIB`.
pub fn macro_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// A parameter named as a word of C is written with `_` after it; so is one named as a word
/// the headers of Windows make one (`far`, `near`, `pascal`: macros of nothing), which C read
/// there would lose (choice 2796).
fn param_name(name: &str) -> String {
    const WORDS: &[&str] = &[
        "bool", "true", "false", "inline", "restrict", "signed", "unsigned", "typedef", "union", "volatile", "register", "auto", "extern", "goto", "sizeof", "static", "default", "case", "char",
        "short", "long", "const", "far", "near", "pascal",
    ];
    if WORDS.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

/// What the exported functions name.
#[derive(Default)]
struct Named {
    /// The types C holds by their address.
    handles: Vec<String>,
    /// The plain structs, each after those it holds.
    plain: Vec<String>,
    /// The plain structs whose fields are being looked at.
    visiting: Vec<String>,
    /// The vectors, by their C name with what it is declared as (choice 2416).
    vectors: Vec<(String, String)>,
    /// The distinct types, each with the number type it is (choice 2788).
    distinct: Vec<(String, Ty)>,
}

/// Finds the types C holds by their address and the plain structs that `ty` names.
fn named(ty: &Ty, prog: &Program, found: &mut Named) {
    match ty {
        Ty::Ptr(inner) | Ty::Nullable(inner) | Ty::Read(inner) | Ty::Ref(inner) => match &**inner {
            Ty::Struct(name) | Ty::Enum(name) if !prog.plain.contains_key(name) => {
                if !found.handles.contains(name) {
                    found.handles.push(name.clone());
                }
            }
            other => named(other, prog, found),
        },
        Ty::Raw(inner) | Ty::Array(inner, _) | Ty::Atomic(inner) => named(inner, prog, found),
        Ty::CFunc(params, ret) => {
            for inner in params.iter().chain([&**ret]) {
                named(inner, prog, found);
            }
        }
        Ty::Distinct(name, num) => {
            if !found.distinct.iter().any(|(known, _)| known == name) {
                found.distinct.push((name.clone(), num.ty()));
            }
        }
        // A vector of C, aligned to its size as SG has it; of a distinct type, of its base, as
        // the C of the program has it.
        Ty::Vector(..) if ty.has_distinct() => named(&ty.erased(), prog, found),
        Ty::Vector(item, _) => {
            let name = vector_name(ty);
            if !found.vectors.iter().any(|(known, _)| *known == name) {
                let bytes = crate::raw::layout_for(ty, &prog.plain, crate::raw::HOST).0;
                found.vectors.push((name.clone(), format!("typedef {} {name} __attribute__((vector_size({bytes}), aligned({bytes})));", declare(item, "", &Vec::new()))));
            }
        }
        // A struct reached again through a pointer in the fields it is made of is looked at
        // once; `in_order` puts it after the structs it holds by value.
        Ty::Struct(name) if prog.plain.contains_key(name) => {
            if found.plain.contains(name) || found.visiting.contains(name) {
                return;
            }
            found.visiting.push(name.clone());
            for field in fields(prog, name) {
                named(field, prog, found);
            }
            found.visiting.pop();
            found.plain.push(name.clone());
        }
        // An opaque type of C, behind a `raw T`.
        Ty::Struct(name) if !found.handles.contains(name) => found.handles.push(name.clone()),
        _ => {}
    }
}

/// The types of the fields of a plain struct as they are written, a distinct type by its name.
fn fields<'p>(prog: &'p Program, name: &str) -> &'p [Ty] {
    prog.plain_named.get(name).map_or(&prog.plain[name].fields, |named| named)
}

/// The plain structs that `ty` names, each with whether it is held by value (in place or in
/// an array) or pointed at.
fn plain_in<'t>(ty: &'t Ty, prog: &Program, by_value: bool, out: &mut Vec<(&'t str, bool)>) {
    match ty {
        Ty::Struct(name) if prog.plain.contains_key(name) => out.push((name, by_value)),
        Ty::Array(inner, _) | Ty::Atomic(inner) => plain_in(inner, prog, by_value, out),
        Ty::Raw(inner) => plain_in(inner, prog, false, out),
        Ty::CFunc(params, ret) => {
            for inner in params.iter().chain([&**ret]) {
                plain_in(inner, prog, false, out);
            }
        }
        _ => {}
    }
}

/// The plain structs in the order C needs them: each after the structs it holds by value
/// (which never hold it back), and otherwise as they were found. Gives too the structs that
/// one written before them points at, which are named with a `typedef` first.
fn in_order(found: &[String], prog: &Program) -> (Vec<String>, Vec<String>) {
    fn visit(name: &str, prog: &Program, order: &mut Vec<String>) {
        if order.iter().any(|done| done == name) {
            return;
        }
        let mut inside = Vec::new();
        for field in &prog.plain[name].fields {
            plain_in(field, prog, true, &mut inside);
        }
        for (held, by_value) in inside {
            if by_value {
                visit(held, prog, order);
            }
        }
        order.push(name.to_string());
    }
    let mut order = Vec::new();
    for name in found {
        visit(name, prog, &mut order);
    }
    let mut ahead: Vec<String> = Vec::new();
    for (at, name) in order.iter().enumerate() {
        let mut inside = Vec::new();
        for field in &prog.plain[name].fields {
            plain_in(field, prog, true, &mut inside);
        }
        for (pointed, _) in inside.into_iter().filter(|(_, by_value)| !by_value) {
            let later = order.iter().position(|other| other == pointed).is_some_and(|other| other >= at);
            if later && !ahead.iter().any(|known| known == pointed) {
                ahead.push(pointed.to_string());
            }
        }
    }
    (order, ahead)
}

/// How C declares `inner` of type `ty`: `int32_t n`, `Calculator *c`, `void (*visit)(void *)`.
/// `inner` empty gives the type alone.
fn declare(ty: &Ty, inner: &str, callbacks: &Callbacks) -> String {
    let base = |name: &str| if inner.is_empty() { name.to_string() } else { format!("{name} {inner}") };
    match ty {
        Ty::Int(int) => base(int_type(*int)),
        Ty::Float(FloatTy::Float) => base("float"),
        Ty::Float(FloatTy::Double) => base("double"),
        Ty::Bool => base("bool"),
        Ty::Void => base("void"),
        Ty::Atomic(inner_ty) => declare(inner_ty, inner, callbacks),
        Ty::Struct(name) | Ty::Enum(name) | Ty::Distinct(name, _) => base(short_name(name)),
        Ty::Vector(..) => base(&vector_name(&ty.erased())),
        Ty::Raw(target) | Ty::Ptr(target) | Ty::Ref(target) => declare(target, &format!("*{inner}"), callbacks),
        Ty::Nullable(target) => declare(target, inner, callbacks),
        Ty::Read(target) if **target == Ty::CString => base("const char *").replace("* ", "*"),
        Ty::Read(target) => format!("const {}", declare(target, &format!("*{inner}"), callbacks)),
        // `int (*rows)[4]`: a pointer to an array is in parentheses before its count.
        Ty::Array(item, length) if inner.starts_with('*') => declare(item, &format!("({inner})[{length}]"), callbacks),
        Ty::Array(item, length) => declare(item, &format!("{inner}[{length}]"), callbacks),
        Ty::CFunc(params, ret) => match callback(callbacks, ty) {
            Some(typedef) => base(typedef),
            None => {
                let list: Vec<String> = params.iter().map(|param| declare(param, "", callbacks)).collect();
                let list = if list.is_empty() { "void".to_string() } else { list.join(", ") };
                declare(ret, &format!("(*{inner})({list})"), callbacks)
            }
        },
        other => unreachable!("the checker gives C no `{other}`"),
    }
}

/// The C name of a vector: `sg_V16_byte` for a `vector byte[16]`, as compiled code has it.
fn vector_name(ty: &Ty) -> String {
    match ty {
        Ty::Vector(item, length) => format!("sg_V{length}_{item}"),
        _ => unreachable!("a vector"),
    }
}

/// The C type of an integer, as compiled code has it.
fn int_type(ty: IntTy) -> &'static str {
    match ty {
        IntTy::Sbyte => "int8_t",
        IntTy::Byte => "uint8_t",
        IntTy::Short => "int16_t",
        IntTy::Ushort => "uint16_t",
        IntTy::Int => "int32_t",
        IntTy::Uint => "uint32_t",
        IntTy::Long | IntTy::Nint => "int64_t",
        IntTy::Ulong | IntTy::Nuint => "uint64_t",
        IntTy::CLong => "long",
        IntTy::CULong => "unsigned long",
    }
}
