//! The names of C's library and of the system that an `export` function may not take (choice
//! 2794): `src/c_system_names.txt` lists every name the headers the runtime includes declare
//! or define, on each system SG builds for (choice 2798), so that a function of SG named `sleep`
//! or `link` is refused by the checker instead of breaking the C. Here the runtime is run through
//! the C compiler's preprocessor on the system the test runs on, the names its headers give are
//! read, and each must be in the list.
//!
//! The same reading writes the list: with `SG_WRITE_SYSTEM_NAMES=1` the names found are added to
//! it, so a new system or a new header is a run of this test there. A name that starts with `_`
//! is not listed: no `export` function may take one (choice 2799).

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The words of C, which the checker refuses by themselves.
const C_WORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if",
    "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union",
    "unsigned", "void", "volatile", "while", "asm", "typeof", "bool", "true", "false",
];

#[test]
fn the_names_of_the_system_are_listed() {
    let Ok(cc) = sg::cc::compiler() else {
        eprintln!("no C compiler found: the names of the system are not read");
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("system-names");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    // The whole runtime as one file of C: its headers are those a program includes. The parts of
    // a program without the system (`freestanding*.c`) include none, and stand in for some of
    // what the headers declare.
    let mut parts: Vec<_> = std::fs::read_dir(root.join("src").join("runtime"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "c") && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("freestanding")))
        .collect();
    parts.sort();
    let mut runtime = String::from("#if defined(__linux__) && !defined(_GNU_SOURCE)\n#define _GNU_SOURCE\n#endif\n");
    for part in &parts {
        runtime.push_str(&std::fs::read_to_string(part).unwrap());
        runtime.push('\n');
    }
    let all = work.join("all.c");
    std::fs::write(&all, &runtime).unwrap();

    let run = |extra: &[&str]| {
        let out = Command::new(&cc).args(sg::cc::compile_flags(false, false)).arg("-E").args(extra).arg(&all).output().unwrap();
        assert!(out.status.success(), "{cc} -E {extra:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let found = names(&run(&[]), &run(&["-dM"]), &runtime);

    let list_path = root.join("src").join("c_system_names.txt");
    let listed = std::fs::read_to_string(&list_path).unwrap_or_default();
    let listed: BTreeSet<&str> = listed.lines().collect();
    let missing: Vec<&str> = found.iter().map(String::as_str).filter(|name| !listed.contains(name)).collect();
    if std::env::var("SG_WRITE_SYSTEM_NAMES").is_ok_and(|value| value == "1") {
        let all: BTreeSet<&str> = listed.iter().copied().chain(missing.iter().copied()).collect();
        let text: String = all.iter().map(|name| format!("{name}\n")).collect();
        std::fs::write(&list_path, text).unwrap();
        eprintln!("{} names added to {}", missing.len(), list_path.display());
        return;
    }
    assert!(
        missing.is_empty(),
        "{} names of the headers of this system are not in src/c_system_names.txt; run this test with SG_WRITE_SYSTEM_NAMES=1 here, or add them:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

/// The names the headers give, read from the preprocessed runtime `expanded` and the macros
/// `macros` (`-dM`): what each declares at the top of a file (a function, a variable, a type of
/// `typedef`), the constants of each `enum`, and each macro; not what the runtime itself
/// (`runtime`) declares or defines, nor a word of C, nor a name that starts with `_`.
fn names(expanded: &str, macros: &str, runtime: &str) -> BTreeSet<String> {
    // The lines that come from the headers: a line marker names the file the lines after it
    // come from (`# 12 "/usr/include/stdio.h"`, `#line 12 "..."`).
    let mut text = String::new();
    let mut own = false;
    for line in expanded.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim_start();
            let rest = rest.strip_prefix("line").unwrap_or(rest).trim_start();
            if rest.starts_with(|c: char| c.is_ascii_digit()) {
                if let Some(file) = rest.split('"').nth(1) {
                    own = file.ends_with("all.c");
                }
            }
            continue;
        }
        if !own {
            text.push_str(line);
        }
        text.push('\n');
    }

    let tokens = tokens(&text);
    let mut found = BTreeSet::new();
    let (mut brace, mut paren) = (0i32, 0i32);
    let mut enums: Vec<i32> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let prev = if at > 0 { tokens[at - 1] } else { "" };
        let next = tokens.get(at + 1).copied().unwrap_or("");
        match token {
            &"{" => {
                brace += 1;
                if prev == "enum" || (at >= 2 && tokens[at - 2] == "enum") {
                    enums.push(brace);
                }
            }
            &"}" => {
                if enums.last() == Some(&brace) {
                    enums.pop();
                }
                brace -= 1;
            }
            &"(" => paren += 1,
            &")" => paren -= 1,
            name if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
                let constant = enums.last() == Some(&brace) && matches!(prev, "{" | ",") && matches!(next, "=" | "," | "}");
                let declared = brace == 0 && paren == 0 && matches!(next, "(" | ";" | "," | "=" | "[") && !matches!(prev, "." | "->" | "struct" | "union" | "enum");
                if constant || declared {
                    found.insert(name.to_string());
                }
            }
            _ => {}
        }
    }
    // The macros, but those of the runtime itself; a name the runtime defines that a header
    // declares too is the header's.
    let defined: BTreeSet<&str> = runtime.lines().filter_map(define_name).collect();
    found.extend(macros.lines().filter_map(define_name).filter(|name| !defined.contains(name)).map(String::from));
    found.retain(|name| !name.starts_with('_') && !C_WORDS.contains(&name.as_str()));
    found
}

/// The name a line `#define NAME ...` defines.
fn define_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("define")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// The tokens of preprocessed C: names, numbers, texts and characters whole, any other
/// character alone.
fn tokens(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        let start = at;
        if c.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        // A number whole too: the `x1f` of `0x1f` is not a name.
        if c.is_ascii_alphanumeric() || c == b'_' {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
        } else if c == b'"' || c == b'\'' {
            at += 1;
            while at < bytes.len() && bytes[at] != c && bytes[at] != b'\n' {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at = (at + 1).min(bytes.len());
        } else {
            // A character of UTF-8 whole, so that the token is text.
            at += 1;
            while at < bytes.len() && (bytes[at] & 0xC0) == 0x80 {
                at += 1;
            }
        }
        tokens.push(&text[start..at]);
    }
    tokens
}
