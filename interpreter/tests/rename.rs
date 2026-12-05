//! What holds a rename of the language server true (`src/rename.rs`, choice 2482): over the
//! programs of the repository, a name the program declares, renamed to a name no one has, leaves
//! a program that checks and whose every name means what it meant. A rename that does not is a
//! place the index does not know of, and fails.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sg::index::{Index, Origin};
use sg::rename;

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

/// How many names of each program are renamed: spread over what it declares, so that a large
/// program costs no more than a few small ones.
const PER_PROGRAM: usize = 12;

/// The name a symbol is renamed to: its own with letters after it that no program has. A type
/// parameter `I` gets a name kept for interfaces so, which the rename refuses as the compiler
/// would.
fn new_name(index: &Index, id: usize) -> String {
    format!("{}Qz9", index.symbols[id].name)
}

/// Renames one symbol of a checked program and tells what went wrong, if anything did.
fn renamed(program: &Path, sources: &sg::source::Sources, index: &Index, id: usize) -> Result<(), String> {
    let to = new_name(index, id);
    let edits = rename::edits(index, &[(id, to)])?;
    let mut texts: HashMap<PathBuf, String> = HashMap::new();
    for (file, list) in &edits {
        let read = &sources.files[*file];
        texts.insert(PathBuf::from(&read.path), rename::applied(&sources.text[read.start..read.end], list));
    }
    let read = sg::load_over(program, true, &texts)?;
    let found = sg::examine(&read, |prog, decls| Index::build(prog, decls, &read, &[]));
    if let Some(first) = found.wrong.first() {
        return Err(format!("does not check: {}", first.shown_msg()));
    }
    rename::same_meaning((sources, index), &edits, (&read, &found.seen.ok_or("no index")?))
}

#[test]
fn a_rename_leaves_every_name_meaning_what_it_meant() {
    sg::fetch::fetch_nothing();
    let programs = programs();
    let next = AtomicUsize::new(0);
    let (renames, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let wrong: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some(program) = programs.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                let Ok(sources) = sg::load_over(program, true, &HashMap::new()) else { continue };
                let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
                let Some(index) = found.seen.filter(|_| found.wrong.is_empty()) else { continue };
                let own: Vec<usize> = (0..index.symbols.len()).filter(|id| matches!(index.symbols[*id].origin, Origin::Program | Origin::LocalPackage)).collect();
                // `SG_RENAME_ALL` renames every name, as a slower look for holes.
                let step = if std::env::var_os("SG_RENAME_ALL").is_some() { 1 } else { own.len().div_ceil(PER_PROGRAM).max(1) };
                for id in own.into_iter().step_by(step) {
                    if rename::refused_as(&index, id, &new_name(&index, id)).is_some() {
                        refused.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    renames.fetch_add(1, Ordering::Relaxed);
                    if let Err(why) = renamed(program, &sources, &index, id) {
                        let symbol = &index.symbols[id];
                        wrong.lock().unwrap().push(format!("{}: {:?} `{}` ({}): {why}", program.display(), symbol.kind, symbol.name, sources.files[symbol.file].path));
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    let (renames, refused) = (renames.into_inner(), refused.into_inner());
    eprintln!("{} programs, {renames} renames, {refused} names not renamed by rule, {} wrong", programs.len(), wrong.len());
    assert!(renames > 1000, "too few renames: {renames}");
    assert!(wrong.is_empty(), "{} of {renames} renames went wrong:\n{}", wrong.len(), wrong.join("\n"));
}

