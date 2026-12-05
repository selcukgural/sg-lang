//! A declaration found wrong is told, and the editor checks the program again without it
//! (choices 2523 and 2524): what it shows of the names comes from that check. Held here over
//! each declaration of the `ok_` programs broken in turn, and over the programs of `tests/cases`
//! that fail.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use sg::index::{Index, SymbolKind};

fn cases(prefix: &str) -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("cases");
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "sg") && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(prefix))).collect();
    found.sort();
    found
}

/// Runs `work` over `items` on as many threads as the machine has, each with a stack as large as
/// the one `sg` reads a program on, and gives what each found wrong.
fn in_parallel<T: Sync>(items: &[T], work: impl Fn(&T) -> Vec<String> + Sync) -> Vec<String> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            std::thread::Builder::new()
                .stack_size(1 << 30)
                .spawn_scoped(scope, || loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(at) else { break };
                    let wrong = work(item);
                    found.lock().unwrap().extend(wrong);
                })
                .unwrap();
        }
    });
    found.into_inner().unwrap()
}

/// What the editor finds in a program written as `text` at `path`: what it tells, and the index.
fn examined(path: &Path, text: &str) -> Option<(Vec<sg::diag::Diag>, Option<Index>)> {
    let open = HashMap::from([(path.to_path_buf(), text.to_string())]);
    let sources = sg::load_over(path, true, &open).ok()?;
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    Some((found.wrong, found.seen))
}

/// The declarations of the program's own file, by kind and full name, with where each is written.
/// A const or a static of a block has the place of its name in its full name, which an edit
/// above it moves: it is left out of the name.
fn declared(index: &Index) -> BTreeMap<(String, String), sg::diag::Span> {
    let kept = |kind: &SymbolKind| !matches!(kind, SymbolKind::Parameter | SymbolKind::Local);
    let full = |full: &str| full.split('#').next().unwrap_or(full).to_string();
    index.symbols.iter().filter(|symbol| symbol.file == 0 && kept(&symbol.kind)).map(|symbol| ((format!("{:?}", symbol.kind), full(&symbol.full)), symbol.range)).collect()
}

/// The lines a span is written on, whole: a field of a variant is its name alone.
fn line_around(text: &str, span: sg::diag::Span) -> &str {
    let start = text[..span.start].rfind('\n').map_or(0, |end| end + 1);
    let end = text[span.end..].find('\n').map_or(text.len(), |at| span.end + at);
    &text[start..end]
}

/// Each function and method of each `ok_` program, and each field of its structs, made wrong in
/// turn: a parameter of a type no one declares is written first in the head, or a field of it
/// before the field. The editor tells that one mistake, and still knows every other declaration
/// of the file. `SG_DECLARED_ALL=1` breaks every one; else one in seven.
#[test]
fn a_wrong_declaration_leaves_the_others_known() {
    sg::fetch::fetch_nothing();
    let all = std::env::var("SG_DECLARED_ALL").is_ok_and(|value| value == "1");
    let programs = cases("ok_");
    let broken = std::sync::atomic::AtomicUsize::new(0);
    let wrong = in_parallel(&programs, |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let Some((told, Some(index))) = examined(path, &text) else { return Vec::new() };
        if !told.is_empty() {
            return Vec::new();
        }
        let before = declared(&index);
        let mut wrong = Vec::new();
        let mut turn = 0;
        for symbol in index.symbols.iter().filter(|symbol| symbol.file == 0) {
            let at = symbol.name_span;
            let edited = match symbol.kind {
                // After `this`, which comes first.
                SymbolKind::Function | SymbolKind::Method if text[at.end..].starts_with('(') => {
                    let head = at.end + 1;
                    let first = text[head..].find([',', ')']).map_or(head, |end| head + end);
                    match text[head..first].split_whitespace().last() {
                        Some("this") => format!("{}, Missing wrong{}", &text[..first], &text[first..]),
                        _ => {
                            let closes = text[head..].starts_with(')');
                            format!("{}Missing wrong{}{}", &text[..head], if closes { "" } else { ", " }, &text[head..])
                        }
                    }
                }
                SymbolKind::Field => {
                    let line = text[..symbol.range.start].rfind('\n').map_or(0, |end| end + 1);
                    let indent = &text[line..symbol.range.start];
                    if !indent.trim().is_empty() {
                        continue;
                    }
                    format!("{}Missing wrong\n{}", &text[..symbol.range.start], &text[line..])
                }
                _ => continue,
            };
            turn += 1;
            if !all && turn % 7 != 0 {
                continue;
            }
            broken.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("{}: {} `{}`", path.file_name().unwrap().to_string_lossy(), format!("{:?}", symbol.kind).to_lowercase(), symbol.full);
            let Some((told, seen)) = examined(path, &edited) else {
                wrong.push(format!("{name}: does not load"));
                continue;
            };
            if told.len() != 1 || !told[0].msg.contains("Missing") {
                wrong.push(format!("{name}: told {:?}", told.iter().map(|diag| &diag.msg).collect::<Vec<_>>()));
                continue;
            }
            let Some(index) = seen else {
                wrong.push(format!("{name}: no index"));
                continue;
            };
            let after = declared(&index);
            // A function made wrong is left out with what it declares; a field made wrong is
            // a field of its own, left out alone.
            let inside = |at: usize| matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) && symbol.range.start <= at && at < symbol.range.end;
            // A method the language calls by its name goes with what its type says it is (a
            // `format` with `IFormattable`): a field or a variant that holds that type in another
            // type that says the same goes too.
            let owner = symbol.full.split('.').next().unwrap_or("");
            let holds = |kind: &str, range: &sg::diag::Span| symbol.kind == SymbolKind::Method && ["Field", "Variant"].contains(&kind) && line_around(&text, *range).split(|c: char| !c.is_alphanumeric()).any(|word| word == owner);
            // And a method of the same type that the language calls by its name goes with the
            // interface of the program the type names, when that one is over the interface of
            // the language that asks for the method (choice 2921): `Window : IHandle` is no
            // `IHandle` without its `area`, so it is not `IDisposable`, and its `dispose` goes.
            let called = ["format", "equals", "hash", "compare", "clone", "dispose", "close"];
            let asked = |key: &(String, String)| symbol.kind == SymbolKind::Method && key.0 == "Method" && text.contains("interface ") && key.1.rsplit_once('.').is_some_and(|(of, method)| of == owner && called.contains(&method));
            let missing: Vec<&(String, String)> = before.iter().filter(|(key, range)| !after.contains_key(*key) && !inside(range.start) && !holds(&key.0, range) && !asked(key)).map(|(key, _)| key).collect();
            if !missing.is_empty() {
                wrong.push(format!("{name}: no longer known: {missing:?}"));
            }
        }
        wrong
    });
    let broken = broken.into_inner();
    assert!(broken > 100, "only {broken} declarations were made wrong");
    assert!(wrong.is_empty(), "{} of {broken}:\n{}", wrong.len(), wrong.join("\n"));
}

/// The programs of `tests/cases` that fail: the editor has an index for each but those whose
/// mistake is found before the checker reads a declaration, in the files beside the program
/// (`embed`, a C file) and in the libraries an `extern` block names.
#[test]
fn a_program_that_fails_is_known_beside_its_mistake() {
    sg::fetch::fetch_nothing();
    let programs = cases("error_");
    let mut unknown = in_parallel(&programs, |path| {
        let text = std::fs::read_to_string(path).unwrap();
        match examined(path, &text) {
            Some((told, None)) if !told.is_empty() => vec![path.file_name().unwrap().to_string_lossy().into_owned()],
            _ => Vec::new(),
        }
    });
    unknown.sort();
    assert!(programs.len() > 1500, "{}", programs.len());
    assert_eq!(unknown, ["error_c_file_missing.sg", "error_const_embed_missing.sg", "error_embed_name_any_letter.sg", "error_extern_library_name.sg", "error_extern_name_twice.sg"]);
}
