//! What holds the signature help of the language server true (`src/signature.rs`, choice 2532):
//! over the programs of the repository, at a call written in a program, right after its `(` and
//! right after the last of its own commas, what is shown is what the call calls, and the parameter
//! being written is the one the commas count: once with the rest of the line still there, and once
//! with the line cut at the cursor. A call where it is not is a place the signature help does not
//! know of: no more than `KNOWN` of them are allowed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sg::diag::Span;
use sg::index::{Index, Origin, SymbolKind, Target};
use sg::lexer::{self, Tok};

/// The programs of the repository: each `ok_` case of the tests, each folder with a `main.sg`
/// and each file that is a program of its own among the examples, the trials and the packages.
fn programs() -> Vec<PathBuf> {
    let interpreter = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found: Vec<PathBuf> = std::fs::read_dir(interpreter.join("tests").join("cases")).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "sg") && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("ok_"))).collect();
    let mut folders = vec![interpreter.join("examples"), interpreter.join("..").join("trials"), interpreter.join("..").join("packages")];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        if entries.iter().any(|path| path.file_name().is_some_and(|name| name == "main.sg")) {
            found.push(folder.clone());
        } else {
            found.extend(entries.iter().filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "sg")).cloned());
        }
        folders.extend(entries.into_iter().filter(|path| path.is_dir() && path.file_name().is_some_and(|name| name != "target" && name != "rust" && name != "c" && name != "zig")));
    }
    found.sort();
    found
}

/// How many calls of each program are asked about: spread over what it writes, so that a large
/// program costs no more than a few small ones.
const PER_PROGRAM: usize = 6;

/// The places known to be missed, of shapes the signature help does not read yet: the value of a
/// `const` and a `const assert` (read by the evaluator of consts, not the checker), a line of a
/// value, of arguments or of an expression written over several lines cut before the next line,
/// a range in the parentheses of a `for` cut there, a variant in a pattern after `is` cut there,
/// as an arm is, and a call whose argument is a text of three quotes. Each one closed lowers it.
const KNOWN: usize = 16;

/// Where the cursor is put in the call whose `(` starts at `paren`: right after the `(`, and
/// right after the last comma of the call itself, with the number of commas before each.
fn places_in_call(text: &str, paren: usize) -> Vec<(usize, usize)> {
    let (tokens, _) = lexer::lex_all(text, Span::new(0, text.len()), None);
    let Some(first) = tokens.iter().position(|token| token.span.start == paren && token.tok == Tok::LParen) else { return Vec::new() };
    let mut places = vec![(paren + 1, 0)];
    let mut depth = 0;
    let mut commas = 0;
    for token in &tokens[first..] {
        match token.tok {
            Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
            Tok::RParen | Tok::RBracket | Tok::RBrace => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Tok::Comma if depth == 1 => {
                commas += 1;
                if places.len() == 1 {
                    places.push((token.span.end, commas));
                } else {
                    places[1] = (token.span.end, commas);
                }
            }
            _ => {}
        }
    }
    places
}

#[test]
fn a_call_written_shows_what_it_calls() {
    sg::fetch::fetch_nothing();
    let programs = programs();
    let next = AtomicUsize::new(0);
    let (asked, passed_over, arms) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let missed: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let no_row: Mutex<std::collections::BTreeSet<String>> = Mutex::new(Default::default());
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some(program) = programs.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                let Ok(sources) = sg::load_over(program, true, &HashMap::new()) else { continue };
                let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
                let Some(index) = found.seen.filter(|_| found.wrong.is_empty()) else { continue };
                let mut calls: Vec<(usize, usize, usize, Target)> = Vec::new();
                for (file, known) in index.files.iter().enumerate() {
                    if !matches!(known.origin, Origin::Program | Origin::LocalPackage) {
                        continue;
                    }
                    let read = &sources.files[file];
                    let text = &sources.text[read.start..read.end];
                    let declared: std::collections::HashSet<(usize, usize)> = index.symbols.iter().filter(|symbol| symbol.file == file).map(|symbol| (symbol.name_span.start, symbol.name_span.end)).collect();
                    for each in known.refs.iter().filter(|each| !each.declares && !declared.contains(&(each.span.start, each.span.end)) && text[each.span.end..].starts_with('(')) {
                        calls.push((file, each.span.start, each.span.end, each.target.clone()));
                    }
                }
                // `SG_SIGNATURE_ALL` asks about every call, as a slower look for holes.
                let step = if std::env::var_os("SG_SIGNATURE_ALL").is_some() { 1 } else { calls.len().div_ceil(PER_PROGRAM).max(1) };
                for (file, start, end, target) in calls.into_iter().step_by(step) {
                    let read = &sources.files[file];
                    let text = &sources.text[read.start..read.end];
                    let name = &text[start..end];
                    // What is looked for: the line that declares it, or a row of its page.
                    let expected = match &target {
                        Target::Symbol(id) if matches!(index.symbols[*id].kind, SymbolKind::Function | SymbolKind::Method | SymbolKind::Variant) => Some(index.symbols[*id].shown.replace("std.", "")),
                        // `print` and the others of the language are rows of no type (choice 2544).
                        Target::Language(full) => {
                            let (owner, member) = full.rsplit_once('.').unwrap_or(("", full));
                            if sg::help::member(owner, member).is_empty() {
                                no_row.lock().unwrap().insert(full.clone());
                                continue;
                            }
                            None
                        }
                        // A value of a function.
                        _ => {
                            passed_over.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    };
                    let path = PathBuf::from(&read.path);
                    for (at, commas) in places_in_call(text, end) {
                        let line_end = text[at..].find('\n').map_or(text.len(), |found| at + found);
                        for (way, written) in [("whole line", text.to_string()), ("line cut", format!("{}{}", &text[..at], &text[line_end..]))] {
                            asked.fetch_add(1, Ordering::Relaxed);
                            let texts = HashMap::from([(path.clone(), written.clone())]);
                            // Read as the index was, with every module and its tests.
                            let found = sg::signature::at_cursor(program, true, texts, &path, &path, at, &[]);
                            let right = found.as_ref().is_some_and(|help| {
                                help.active_parameter == commas
                                    && match &expected {
                                        Some(label) => help.signatures.iter().any(|each| &each.label == label),
                                        None => !help.signatures.is_empty(),
                                    }
                            });
                            // An arm of a `match` cut before its `=>`: a variant in a pattern, as
                            // completion does not read it either (`tests/complete.rs`).
                            if !right && way == "line cut" && text[at..line_end].contains("=>") {
                                arms.fetch_add(1, Ordering::Relaxed);
                            } else if !right {
                                let line = text[..at].matches('\n').count() + 1;
                                let shown: String = text[text[..start].rfind('\n').map_or(0, |found| found + 1)..line_end].trim().chars().take(90).collect();
                                let got = found.map_or("nothing".to_string(), |help| format!("{:?} at {}", help.signatures.iter().map(|each| each.label.as_str()).collect::<Vec<_>>(), help.active_parameter));
                                missed.lock().unwrap().push(format!("{way}\t{}:{line}\t`{name}` comma {commas}\t{got}\t{shown}", read.path));
                            }
                        }
                    }
                }
            });
        }
    });
    let missed = missed.into_inner().unwrap();
    let no_row = no_row.into_inner().unwrap();
    eprintln!("{} places asked, {} calls passed over, {} in arms cut before `=>`, {} missed, {} members of the language with no row", asked.load(Ordering::Relaxed), passed_over.load(Ordering::Relaxed), arms.load(Ordering::Relaxed), missed.len(), no_row.len());
    if std::env::var_os("SG_SIGNATURE_SHOW").is_some() {
        for each in &no_row {
            eprintln!("  no row: {each}");
        }
    }
    for each in missed.iter().take(if std::env::var_os("SG_SIGNATURE_SHOW").is_some() { usize::MAX } else { 400 }) {
        eprintln!("  {each}");
    }
    assert!(missed.len() <= KNOWN, "{} calls did not show what they call, {KNOWN} known", missed.len());
}
