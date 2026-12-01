//! The edits a mistake carries: a fix, which is certain to be what its hint says (choices 1371
//! and 2526), and a guess at a name that is not known (choice 2525). Held here over every program
//! of `tests/cases` that fails: each edit is made, and the program checked again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sg::diag::{Diag, Fix};

fn cases() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("cases");
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "sg") && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("error_"))).collect();
    found.sort();
    found
}

/// Runs `work` over `items` on as many threads as the machine has, each with a stack as large as
/// the one `sg` reads a program on, and gives what each found.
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

/// What the editor tells of a program written as `text` at `path`, with where the file starts
/// in the text of the whole program.
fn told(path: &Path, text: &str) -> Option<(Vec<Diag>, usize)> {
    let open = HashMap::from([(path.to_path_buf(), text.to_string())]);
    let sources = sg::load_over(path, true, &open).ok()?;
    let file = sources.files.iter().find(|file| Path::new(&file.path) == path)?;
    let start = file.start;
    Some((sg::examine(&sources, |_, _| ()).wrong, start))
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.split('.').all(|part| part.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// Each fix and each guess of each program that fails is made, and the program is checked again:
/// the mistake it was made for is not told again at its place. A guess is written over a name.
/// Prints how many mistakes carry each.
#[test]
fn each_edit_takes_its_mistake_away() {
    sg::fetch::fetch_nothing();
    let programs = cases();
    let counts = std::sync::Mutex::new((0usize, 0usize, 0usize));
    let wrong = in_parallel(&programs, |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let Some((found, start)) = told(path, &text) else { return Vec::new() };
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut wrong = Vec::new();
        for diag in &found {
            counts.lock().unwrap().0 += 1;
            let edits = [(&diag.fix, "fix"), (&diag.guess, "guess")];
            for (edit, kind) in edits.iter().filter_map(|(edit, kind)| edit.as_deref().map(|edit| (edit, *kind))) {
                let Fix { span, text: written } = edit;
                if span.start < start || span.end > start + text.len() {
                    continue;
                }
                let mut counted = counts.lock().unwrap();
                if kind == "fix" { counted.1 += 1 } else { counted.2 += 1 }
                drop(counted);
                let (from, to) = (span.start - start, span.end - start);
                if kind == "guess" && (!is_name(&text[from..to]) || !is_name(written) || text[from..to] == *written) {
                    wrong.push(format!("{name}: a guess writes `{written}` over `{}`", &text[from..to]));
                    continue;
                }
                let edited = format!("{}{written}{}", &text[..from], &text[to..]);
                let Some((again, _)) = told(path, &edited) else {
                    wrong.push(format!("{name}: the {kind} `{written}` leaves a program that does not load"));
                    continue;
                };
                if let Some(same) = again.iter().find(|other| other.span.start == diag.span.start && other.msg == diag.msg) {
                    wrong.push(format!("{name}: after the {kind} `{written}`, still: {}", same.msg));
                }
            }
        }
        wrong
    });
    let (mistakes, fixes, guesses) = counts.into_inner().unwrap();
    println!("{} programs, {mistakes} mistakes: {fixes} with a fix, {guesses} with a guess", programs.len());
    assert!(guesses >= 22 && fixes >= 170, "{guesses} guesses, {fixes} fixes");
    assert!(wrong.is_empty(), "{} edits:\n{}", wrong.len(), wrong.join("\n"));
}
