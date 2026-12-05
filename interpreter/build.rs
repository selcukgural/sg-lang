//! The interpreter on Windows carries the manifest compiled programs carry (`src/sg.manifest`,
//! see `cc::MANIFEST`): the functions of C it calls through `extern` take and give text as UTF-8,
//! as they do in compiled code, and a path may be longer than 260 characters.
//!
//! `sg help` (choice 2082) carries the pages in `src/help/`, which `website/plain/build.mjs` writes:
//! this lists them for `src/help.rs`, so that a new page needs no line of Rust. It writes `members.tsv`
//! there too, the members of the language's own types the language server shows (choice 2480).
//!
//! It writes `std_names.rs` from the sources of the language's own module (`src/std/`): every
//! name they declare at the top that starts with a capital, which no package and no folder of a
//! program may take (choice 2636).
//!
//! It writes `c_system_names.bin` from `src/c_system_names.txt`, the names of the system no
//! `export` function may take (choice 2794), each with the bytes it shares with the one before
//! it given as a count (choice 2800): 1.1 MB of names in half of it.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=src/sg.manifest");
    println!("cargo:rerun-if-changed=src/help");
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows && msvc {
        let manifest = Path::new(&root).join("src").join("sg.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFESTUAC:NO");
    }
    let help = Path::new(&root).join("src").join("help");
    let mut pages: Vec<(String, String)> = std::fs::read_dir(&help)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "txt"))
        .map(|path| (path.file_stem().unwrap().to_str().unwrap().to_string(), path.to_str().unwrap().to_string()))
        .collect();
    pages.sort();
    let mut code = String::from("/// The text of each word's page, by the name of its file.\npub(crate) static PAGES: &[(&str, &str)] = &[\n");
    for (name, path) in &pages {
        code.push_str(&format!("    ({name:?}, include_str!({path:?})),\n"));
    }
    code.push_str("];\n");
    let names = help.join("names.tsv");
    code.push_str(&format!("/// A line for every name of the index.\npub(crate) static NAMES: &str = include_str!({:?});\n", names.to_str().unwrap()));
    let members = help.join("members.tsv");
    code.push_str(&format!("/// A line for every member of the language's own types, for the language server.\npub(crate) static MEMBERS: &str = include_str!({:?});\n", members.to_str().unwrap()));
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("help.rs"), code).unwrap();
    std_names(&root);
    system_names(&root);
}

/// `src/c_system_names.txt`, a name a line in the order of their bytes, written as a byte for
/// how many bytes the name shares with the one before it, then the rest of it and a line end.
/// `emit_c::c_name_taken` reads it back.
fn system_names(root: &str) {
    println!("cargo:rerun-if-changed=src/c_system_names.txt");
    let text = std::fs::read_to_string(Path::new(root).join("src").join("c_system_names.txt")).unwrap();
    let mut out = Vec::with_capacity(text.len() / 2);
    let mut before = "";
    for name in text.lines() {
        assert!(before < name, "src/c_system_names.txt is in the order of the bytes, each name once: `{name}` after `{before}`");
        assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'), "`{name}` in src/c_system_names.txt is not a name of C");
        let shared = before.bytes().zip(name.bytes()).take(255).take_while(|(a, b)| a == b).count();
        out.push(shared as u8);
        out.extend_from_slice(&name.as_bytes()[shared..]);
        out.push(b'\n');
        before = name;
    }
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("c_system_names.bin"), out).unwrap();
}

/// The names the files of `src/std/` declare at the top that start with a capital: a line with
/// nothing before it declares a type (`struct`, `union`, `enum`, `interface`, `alias`: the word after),
/// a `const` or a `static` (the word before `=`), or a function (the word before `(`). The test
/// `std_names_are_those_declared` reads the same files with the parser.
fn std_names(root: &str) {
    println!("cargo:rerun-if-changed=src/std");
    let std = Path::new(root).join("src").join("std");
    let mut files: Vec<_> = std::fs::read_dir(&std).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|e| e == "sg")).collect();
    files.sort();
    let mut names = std::collections::BTreeSet::new();
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for path in files {
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            if !line.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let line = line.strip_prefix("public ").unwrap_or(line);
            let first = line.split(' ').next().unwrap_or("");
            let name = match first {
                "struct" | "union" | "enum" | "interface" | "alias" => line[first.len()..].trim_start().split(|c: char| !is_word(c)).next(),
                "const" | "static" => line.split('=').next().and_then(|head| head.trim_end().rsplit(|c: char| !is_word(c)).next()),
                _ => line.split('(').next().and_then(|head| head.trim_end().rsplit(|c: char| !is_word(c)).next()),
            };
            if let Some(name) = name.filter(|name| name.starts_with(|c: char| c.is_ascii_uppercase())) {
                names.insert(name.to_string());
            }
        }
    }
    let mut code = String::from("/// The names the language's own module declares at the top that start with a capital.\npub(crate) static STD_NAMES: &[&str] = &[\n");
    for name in &names {
        code.push_str(&format!("    {name:?},\n"));
    }
    code.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("std_names.rs"), code).unwrap();
}
