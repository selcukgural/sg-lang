//! What holds the types the server shows in the text true (`src/inlay.rs`, choice 2547).
//!
//! Over the programs of the repository that check: each `var name = ...` the server shows a type
//! for is written again with that type in place of `var` (`int count = ...`), every one of a
//! program at once, and the program must still check. A type that was not the variable's, or
//! that a program cannot write, would not. A variable that borrows (`var ‹read string› first`)
//! is declared only with `var`, and is counted apart.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sg::diag::Kind;
use sg::index::{Index, Origin};

/// The programs of the repository, as `tests/semantic.rs` finds them.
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

/// The errors of a program read with the texts given in place of its files.
fn errors(program: &Path, texts: &HashMap<PathBuf, String>) -> Option<Vec<String>> {
    let sources = sg::load_over(program, true, texts).ok()?;
    let found = sg::examine(&sources, |_, _| ());
    Some(found.wrong.iter().filter(|diag| diag.kind == Kind::Error).map(|diag| diag.render_in(&sources)).collect())
}

#[test]
fn every_type_shown_may_be_written_in_place_of_var() {
    sg::fetch::fetch_nothing();
    let programs = programs();
    let next = AtomicUsize::new(0);
    let (shown, written, after_for, borrows) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let labels: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
    let wrong: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(program) = programs.get(at) else { break };
                let Ok(sources) = sg::load_over(program, true, &HashMap::new()) else { continue };
                let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
                let Some(index) = found.seen.filter(|_| found.wrong.iter().all(|diag| diag.kind != Kind::Error)) else { continue };
                // Each file of the program with its `var`s written as their types.
                let mut texts: HashMap<PathBuf, String> = HashMap::new();
                for (file, read) in sources.files.iter().enumerate() {
                    if index.files[file].origin != Origin::Program {
                        continue;
                    }
                    let text = &sources.text[read.start..read.end];
                    let hints = sg::inlay::types(&index, file, text);
                    shown.fetch_add(hints.len(), Ordering::Relaxed);
                    let mut typed = text.to_string();
                    let mut changed = false;
                    for hint in hints.iter().rev() {
                        let before = text[..hint.name.start].trim_end();
                        *labels.lock().unwrap().entry(hint.label.clone()).or_default() += 1;
                        if before.ends_with("for") {
                            after_for.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        // A `var` of a pattern (`Some(var rest)`, `var other =>`) has no type
                        // written in its place, nor one that borrows: `var` declares it.
                        let after = text[hint.name.end..].trim_start();
                        if !after.starts_with('=') || after.starts_with("==") || after.starts_with("=>") {
                            continue;
                        }
                        if hint.label.starts_with("read ") || hint.label.starts_with("ref ") {
                            borrows.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let word = before.len() - "var".len();
                        typed.replace_range(word..hint.name.start, &format!("{} ", hint.label));
                        written.fetch_add(1, Ordering::Relaxed);
                        changed = true;
                    }
                    if changed {
                        texts.insert(PathBuf::from(&read.path), typed);
                    }
                }
                if texts.is_empty() {
                    continue;
                }
                match errors(program, &texts) {
                    Some(errors) if errors.is_empty() => {}
                    Some(errors) => wrong.lock().unwrap().push(format!("{}:\n{}", program.display(), errors.iter().take(3).cloned().collect::<Vec<_>>().join("\n"))),
                    None => wrong.lock().unwrap().push(format!("{}: could not be read again", program.display())),
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    let (shown, written, after_for, borrows) = (shown.into_inner(), written.into_inner(), after_for.into_inner(), borrows.into_inner());
    if std::env::var_os("SG_INLAY_SHOW").is_some() {
        let mut labels: Vec<(String, usize)> = labels.into_inner().unwrap().into_iter().collect();
        labels.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        eprintln!("{shown} types shown, {written} written in place of `var`, {borrows} borrows, {after_for} after `for`; the most shown: {:?}", &labels[..labels.len().min(40)]);
    }
    assert!(wrong.is_empty(), "{} programs do not check with the types shown written:\n{}", wrong.len(), wrong.join("\n\n"));
    assert!(written > 5_000 && after_for > 500 && borrows > 100, "the programs of the repository were not read: {shown} {written} {after_for} {borrows}");
}
