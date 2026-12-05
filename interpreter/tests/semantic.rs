//! What holds the colours of the names true (`src/semantic.rs`, choice 2546) and the parts of a
//! file that fold (`src/folding.rs`, choice 2549).
//!
//! Over the programs of the repository: every name the index knows has a colour, but `this`; what
//! is sent is five numbers a name, in the order of the text, each on one line; and a text cut at
//! any line still folds, with every part inside the text.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sg::folding::{ranges, Fold, Folded};
use sg::index::{Index, Target};
use sg::semantic::{self, Kind, DECLARATION, DEFAULT_LIBRARY, READONLY, STATIC};
use sg::text::Shift;

/// The programs of the repository, as `tests/complete.rs` finds them.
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

#[test]
fn every_name_the_index_knows_is_coloured() {
    sg::fetch::fetch_nothing();
    let programs = programs();
    let next = AtomicUsize::new(0);
    let coloured = AtomicUsize::new(0);
    let left: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
    let wrong: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(program) = programs.get(at) else { break };
                let Ok(sources) = sg::load_over(program, true, &HashMap::new()) else { continue };
                let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
                let Some(index) = found.seen else { continue };
                for (file, read) in sources.files.iter().enumerate() {
                    let text = &sources.text[read.start..read.end];
                    let names = semantic::names(&index, file);
                    coloured.fetch_add(names.len(), Ordering::Relaxed);
                    for named in &index.files[file].refs {
                        if names.iter().any(|each| each.span == named.span) {
                            continue;
                        }
                        let what = match &named.target {
                            // A word of the language, which the grammar colours.
                            Target::Symbol(id) if index.symbols[*id].name == "this" => continue,
                            Target::Language(full) => format!("language {full}"),
                            Target::Symbol(id) => format!("{:?} {}", index.symbols[*id].kind, index.symbols[*id].full),
                            Target::Module(module) => format!("module {module}"),
                        };
                        *left.lock().unwrap().entry(what).or_default() += 1;
                    }
                    // Five numbers a name, in the order of the text, none of them empty.
                    let data = semantic::encoded(&names, &Shift::between(text, text), text);
                    if !data.len().is_multiple_of(5) || data.chunks(5).any(|token| token[2] == 0 || token[3] as usize >= semantic::TYPES.len() || token[4] >= 1 << semantic::MODIFIERS.len()) {
                        wrong.lock().unwrap().push(format!("{}: a token is not well made", read.path));
                    }
                    if data.chunks(5).skip(1).any(|token| token[0] == 0 && token[1] == 0) {
                        wrong.lock().unwrap().push(format!("{}: two tokens start at one place", read.path));
                    }
                }
            });
        }
    });
    let left = left.into_inner().unwrap();
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(left.is_empty(), "names the index knows that have no colour: {left:#?}");
    assert!(coloured.into_inner() > 100_000, "the programs of the repository were not read");
}

/// A program with a name of each kind, as the tests below read it.
const PROGRAM: &str = "// What a point is.
struct Point : IEquatable {
    int x
    int y

    Point create(int x, int y) {
        return Point { x = x, y = y }
    }

    int sum(read this) {
        return this.x + this.y
    }
}

enum Level {
    Low
    High
}

const int Most = 3
static int seen = 0
alias Points = List<Point>

int twice(int n) {
    return n * 2
}

void main() {
    var p = Point.create(1, 2)
    var level = Level.Low
    Points all = List<Point>()
    print(twice(p.sum()) + Most + seen)
    all.add(p)
    _ = File.exists(\"a\")
    print(level is High)
}
";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sg-semantic-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn each_kind_of_name_has_its_colour() {
    let dir = folder("kinds");
    std::fs::write(dir.join("main.sg"), PROGRAM).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    assert!(found.wrong.is_empty(), "{:?}", found.wrong.iter().map(|diag| diag.msg.clone()).collect::<Vec<_>>());
    let index = found.seen.unwrap();
    let file = sources.files.iter().position(|file| file.path.ends_with("main.sg")).unwrap();
    let names = semantic::names(&index, file);
    // The colour of the `nth` place `word` is written, counted from 0.
    let colour = |word: &str, nth: usize| {
        let at = PROGRAM.match_indices(word).filter(|(at, _)| !PROGRAM[..*at].ends_with(|c: char| c.is_alphanumeric()) && !PROGRAM[at + word.len()..].starts_with(|c: char| c.is_alphanumeric())).nth(nth).unwrap_or_else(|| panic!("`{word}` is not written {} times", nth + 1)).0;
        names.iter().find(|named| named.span.start == at && named.span.end == at + word.len()).map(|named| (named.kind, named.modifiers))
    };
    for (word, nth, kind, modifiers) in [
        ("Point", 0, Kind::Struct, DECLARATION),
        ("Point", 2, Kind::Struct, 0),
        ("x", 0, Kind::Property, DECLARATION),
        ("create", 0, Kind::Method, DECLARATION | STATIC),
        ("x", 1, Kind::Parameter, DECLARATION),
        ("sum", 0, Kind::Method, DECLARATION),
        ("Level", 0, Kind::Enum, DECLARATION),
        ("Low", 0, Kind::EnumMember, DECLARATION),
        ("Most", 0, Kind::Variable, DECLARATION | READONLY),
        ("seen", 0, Kind::Variable, DECLARATION | STATIC),
        ("Points", 0, Kind::Type, DECLARATION),
        ("twice", 0, Kind::Function, DECLARATION),
        ("n", 1, Kind::Parameter, 0),
        ("p", 0, Kind::Variable, DECLARATION),
        ("create", 1, Kind::Method, STATIC),
        ("Low", 1, Kind::EnumMember, 0),
        ("add", 0, Kind::Method, DEFAULT_LIBRARY),
        ("print", 0, Kind::Function, DEFAULT_LIBRARY),
        ("twice", 1, Kind::Function, 0),
        ("sum", 1, Kind::Method, 0),
        ("Most", 1, Kind::Variable, READONLY),
        ("seen", 1, Kind::Variable, STATIC),
        ("exists", 0, Kind::Method, STATIC | DEFAULT_LIBRARY),
        ("High", 1, Kind::EnumMember, 0),
    ] {
        assert_eq!(colour(word, nth), Some((kind, modifiers)), "`{word}` ({nth})");
    }
    // A type of the language and an interface a type says it is are not noted as names by the
    // check: they keep the colours of the grammar.
    for word in ["int", "File", "List", "IEquatable"] {
        assert_eq!(colour(word, 0), None, "`{word}`");
    }
}

#[test]
fn a_name_a_change_touches_is_not_coloured() {
    let dir = folder("changed");
    std::fs::write(dir.join("main.sg"), PROGRAM).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    assert!(found.wrong.is_empty());
    let index = found.seen.unwrap();
    let file = sources.files.iter().position(|file| file.path.ends_with("main.sg")).unwrap();
    let names = semantic::names(&index, file);
    let before = semantic::encoded(&names, &Shift::between(PROGRAM, PROGRAM), PROGRAM);
    // A line written above everything moves every name a line down; one letter added to
    // `twice` where it is called leaves that name out, and only it.
    let moved = format!("// a line\n{PROGRAM}");
    let after = semantic::encoded(&names, &Shift::between(PROGRAM, &moved), &moved);
    assert_eq!(after.len(), before.len());
    assert_eq!(after[0], before[0] + 1);
    assert_eq!(after[1..], before[1..]);
    let call = PROGRAM.rfind("twice(").unwrap();
    let typed = format!("{}twicex{}", &PROGRAM[..call], &PROGRAM[call + 5..]);
    let after = semantic::encoded(&names, &Shift::between(PROGRAM, &typed), &typed);
    assert_eq!(after.len(), before.len() - 5);
}

#[test]
fn counts_columns_in_utf16() {
    let text = "void main() {\n    var b = 1\n    print($\"😀{b}\")\n}\n";
    let dir = folder("utf16");
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    assert!(found.wrong.is_empty(), "{:?}", found.wrong.iter().map(|diag| diag.msg.clone()).collect::<Vec<_>>());
    let index = found.seen.unwrap();
    let file = sources.files.iter().position(|file| file.path.ends_with("main.sg")).unwrap();
    let data = semantic::encoded(&semantic::names(&index, file), &Shift::between(text, text), text);
    // `main`, `b`, `print`, and `b` after the face, which is two units: column 15, not the 17th
    // byte of its line.
    assert_eq!(data.len(), 20, "{data:?}");
    assert_eq!(&data[15..18], &[0, 11, 1]);
}

/// The folds of a text, as `(first, last, kind)`.
fn folds(text: &str) -> Vec<(u64, u64, Fold)> {
    ranges(text).into_iter().map(|Folded { first, last, kind }| (first, last, kind)).collect()
}

#[test]
fn folds_bodies_comments_uses_and_raw_texts() {
    let text = "use std.io\nuse std.text\n\n// The first line.\n// The second line.\nvoid main() {\n    var block = \"\"\"\n        a\n        b\n        \"\"\"\n    if true {\n        print(block)\n    } else {\n        print(\"no\") // not a line of a comment\n    }\n    var xs = [\n        1,\n    ]\n}\n";
    assert_eq!(
        folds(text),
        vec![
            (0, 1, Fold::Imports),
            (3, 4, Fold::Comment),
            (5, 17, Fold::Region),
            (6, 8, Fold::Region),
            (10, 11, Fold::Region),
            (12, 13, Fold::Region),
            (15, 16, Fold::Region),
        ]
    );
}

#[test]
fn folds_a_text_with_a_mistake() {
    // A `{` never closed folds nothing; what is closed inside it folds.
    let text = "void main() {\n    if true {\n        print(1)\n    }\n    var s = \"no end\n";
    assert_eq!(folds(text), vec![(1, 2, Fold::Region)]);
    // A `)` that closes a `{` is passed over.
    let text = "void main() {\n    f(\n    )\n}\n)\n";
    assert_eq!(folds(text), vec![(0, 2, Fold::Region)]);
}

#[test]
fn folds_every_file_cut_at_every_line() {
    // Each program of the repository, cut after each of its first lines: every part lies in
    // the text, ends after it starts, and nothing stops.
    let mut read = 0;
    for program in programs().into_iter().filter(|path| path.is_file()).step_by(7) {
        let Ok(text) = std::fs::read_to_string(&program) else { continue };
        let lines: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        for &cut in lines.iter().take(200) {
            let piece = &text[..cut];
            let count = piece.matches('\n').count() as u64 + 1;
            for folded in ranges(piece) {
                assert!(folded.first < folded.last && folded.last < count, "{}: {folded:?} in {count} lines", program.display());
            }
        }
        read += 1;
    }
    assert!(read > 50, "the programs of the repository were not read");
}
