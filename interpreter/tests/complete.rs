//! What holds the completion of the language server true (`src/complete.rs`, choice 2534): over
//! the programs of the repository, a name written in a program is among what is offered at its
//! place, with the name taken away as if it were being written: once with the rest of the line
//! still there, and once with the line cut where the name starts. A name that is not offered is a
//! place the completion does not know of, and none is allowed: a shape found missed is closed, and held by
//! `what_is_offered_in_the_shapes_once_missed`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sg::index::{Index, Origin, SymbolKind, Target};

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

/// How many names of each program are looked for: spread over what it writes, so that a large
/// program costs no more than a few small ones.
const PER_PROGRAM: usize = 8;

/// What kind of place a name is written in, for what is told of a miss.
fn kind_of(index: &Index, target: &Target, after_dot: bool) -> String {
    let what = match target {
        Target::Symbol(id) => format!("{:?}", index.symbols[*id].kind),
        Target::Module(_) => "Module".to_string(),
        Target::Language(_) => "Language".to_string(),
    };
    format!("{}{what}", if after_dot { "." } else { "" })
}

/// Whether a name of this kind, standing alone, is offered: a variant is written alone in a
/// pattern, a field in the braces of a value, and what is the language's own is looked for after
/// its type, not by its name.
fn offered_alone(index: &Index, target: &Target) -> bool {
    match target {
        Target::Symbol(id) => !matches!(index.symbols[*id].kind, SymbolKind::Variant | SymbolKind::Field | SymbolKind::Method),
        Target::Module(_) => true,
        // `print` and the other functions of the language are offered alone (choice 2544); a
        // member, or a variant of `Result` in a pattern, after a dot or in its place.
        Target::Language(full) => !full.contains('.'),
    }
}

#[test]
fn a_name_written_is_offered_where_it_is_written() {
    sg::fetch::fetch_nothing();
    let programs = programs();
    let next = AtomicUsize::new(0);
    let (asked, passed_over) = (AtomicUsize::new(0), AtomicUsize::new(0));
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
                let mut places: Vec<(usize, usize, usize, Target)> = Vec::new();
                for (file, known) in index.files.iter().enumerate() {
                    if !matches!(known.origin, Origin::Program | Origin::LocalPackage) {
                        continue;
                    }
                    // A name where it is declared is the program's to choose, also one the
                    // checker noted there.
                    let declared: std::collections::HashSet<(usize, usize)> = index.symbols.iter().filter(|symbol| symbol.file == file).map(|symbol| (symbol.name_span.start, symbol.name_span.end)).collect();
                    for each in known.refs.iter().filter(|each| !each.declares && !declared.contains(&(each.span.start, each.span.end))) {
                        places.push((file, each.span.start, each.span.end, each.target.clone()));
                    }
                }
                // `SG_COMPLETE_ALL` looks for every name, as a slower look for holes.
                let step = if std::env::var_os("SG_COMPLETE_ALL").is_some() { 1 } else { places.len().div_ceil(PER_PROGRAM).max(1) };
                for (file, start, end, target) in places.into_iter().step_by(step) {
                    let read = &sources.files[file];
                    let text = &sources.text[read.start..read.end];
                    let name = &text[start..end];
                    let after_dot = text[..start].trim_end_matches([' ', '\t']).ends_with('.');
                    if !after_dot && !offered_alone(&index, &target) {
                        passed_over.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    // A member of the language's own is offered from the row its page has for it
                    // (choice 2480): one with no row is counted apart, as a row the pages lack.
                    let unwritten = match &target {
                        Target::Language(full) => {
                            let (owner, member) = full.rsplit_once('.').unwrap_or(("", full));
                            sg::help::member(owner, member).is_empty()
                        }
                        _ => false,
                    };
                    let path = PathBuf::from(&read.path);
                    let line_end = text[end..].find('\n').map_or(text.len(), |at| end + at);
                    // After the `.` of a number, `3.equals`, nothing is offered until a letter is
                    // written (a fraction may be): it is asked for with the first one.
                    let after_number = after_dot && text[..start].trim_end_matches([' ', '\t']).strip_suffix('.').is_some_and(|front| front.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit())));
                    let at = start + if after_number { name.chars().next().map_or(0, char::len_utf8) } else { 0 };
                    // A type parameter written in front of its list, in the type its function gives
                    // (`T larger<T>(...)`), is offered once the list is written.
                    let list_follows = matches!(&target, Target::Symbol(id) if index.symbols[*id].kind == SymbolKind::TypeParameter && index.symbols[*id].name_span.start > start);
                    for (way, written) in [("whole line", text.to_string()), ("line cut", format!("{}{}", &text[..at], &text[line_end..]))] {
                        if list_follows && way == "line cut" {
                            passed_over.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        asked.fetch_add(1, Ordering::Relaxed);
                        let texts = HashMap::from([(path.clone(), written.clone())]);
                        // Read as the program was read above, with the modules beside it.
                        let found = sg::complete::offered(program, true, texts, &path, &path, at, &[]);
                        let offered = found.as_ref().is_some_and(|(_, items)| items.iter().any(|item| item.label == name));
                        if !offered && unwritten {
                            no_row.lock().unwrap().insert(match &target {
                                Target::Language(full) => full.clone(),
                                _ => unreachable!("a member of the language"),
                            });
                        } else if !offered {
                            let line = text[..start].matches('\n').count() + 1;
                            let shown: String = text[text[..start].rfind('\n').map_or(0, |at| at + 1)..line_end].trim().chars().take(90).collect();
                            let count = found.map_or("nothing".to_string(), |(_, items)| format!("{} items", items.len()));
                            missed.lock().unwrap().push(format!("{}\t{way}\t{count}\t{}:{line}\t`{name}`\t{shown}", kind_of(&index, &target, after_dot), read.path));
                        }
                    }
                }
            });
        }
    });
    let missed = missed.into_inner().unwrap();
    let no_row = no_row.into_inner().unwrap();
    eprintln!("{} places asked, {} names passed over, {} missed, {} members of the language with no row", asked.load(Ordering::Relaxed), passed_over.load(Ordering::Relaxed), missed.len(), no_row.len());
    if std::env::var_os("SG_COMPLETE_SHOW").is_some() {
        for each in &no_row {
            eprintln!("  no row: {each}");
        }
    }
    for each in missed.iter().take(if std::env::var_os("SG_COMPLETE_SHOW").is_some() { usize::MAX } else { 400 }) {
        eprintln!("  {each}");
    }
    assert!(missed.is_empty(), "{} names were not offered where they are written", missed.len());
    // A member of the language is offered from its row in the pages of the library: one with no row
    // is a gap of the pages (website/docs/library/).
    assert!(no_row.is_empty(), "members of the language with no row in the pages of the library: {no_row:?}");
}

/// What is offered where a declaration being written is wrong for the checker as long as the
/// name is missing: the value of a `const` and of a `const assert`, at the top and
/// in a block, and the default value of a parameter, which the checker reads before any body; and
/// a word alone on its line in a union with a body further in below, the type a method gives.
#[test]
fn what_is_offered_in_a_const_and_a_default_value() {
    sg::fetch::fetch_nothing();
    let text = "flags enum Access : uint {\n    Read\n    Write\n    Exec\n}\n\nconst int BlockSize = 64\nconst int[4] Primes = { 2, 3, 5, 7 }\nconst int Twice = BlockSize * 2\nconst assert(Primes.length() == 4)\n\nunion Shape {\n    Circle(int radius)\n    Empty\n\n    Shape square(int side) {\n        return Shape.Circle(side)\n    }\n}\n\nvoid show(int width = BlockSize, Access access = Access.Read | Access.Exec) {\n    print($\"{width} {access}\")\n}\n\nvoid main() {\n    const int Rows = 2\n    const int Cells = Rows * BlockSize\n    const assert(Cells > 0)\n    show()\n    print(Twice + Cells)\n}\n";
    let path = std::env::temp_dir().join(format!("sg-complete-const-{}.sg", std::process::id()));
    std::fs::write(&path, text).unwrap();
    // `before` is the text in front of the name; the name is cut from there to the end of the
    // line, as it is being written, and also taken away alone.
    let offered = |before: &str, name: &str, cut: bool| -> Vec<String> {
        let at = text.find(before).unwrap_or_else(|| panic!("`{before}` is in the program")) + before.len();
        assert!(text[at..].starts_with(name), "`{name}` follows `{before}`");
        let line_end = text[at..].find('\n').map_or(text.len(), |end| at + end);
        let written = match cut {
            true => format!("{}{}", &text[..at], &text[line_end..]),
            false => format!("{}{}", &text[..at], &text[at + name.len()..]),
        };
        let found = sg::complete::offered(&path, false, HashMap::from([(path.clone(), written)]), &path, &path, at, &[]);
        found.map(|(_, items)| items.into_iter().map(|item| item.label).collect()).unwrap_or_default()
    };
    for cut in [false, true] {
        // After a dot in the default of a parameter: the variants of the set of flags.
        let after_dot = offered("Access.Read | Access.", "Exec", cut);
        assert!(["Read", "Write", "Exec"].iter().all(|name| after_dot.contains(&name.to_string())), "the flags after the dot: {after_dot:?}");
        assert!(offered("void show(int width = ", "BlockSize", cut).contains(&"BlockSize".to_string()), "a const in a default");
        assert!(offered("const int Twice = ", "BlockSize", cut).contains(&"BlockSize".to_string()), "a const in a const");
        assert!(offered("const assert(Primes.", "length", cut).contains(&"length".to_string()), "a method of an array in a `const assert`");
        // A const of a block sees the consts of the block written before it, and no variable.
        let in_block = offered("const int Cells = ", "Rows", cut);
        assert!(in_block.contains(&"Rows".to_string()) && in_block.contains(&"BlockSize".to_string()), "the consts of the block: {in_block:?}");
        assert!(offered("    const assert(", "Cells", cut).contains(&"Cells".to_string()), "a const of a block in a `const assert` of the block");
        assert!(offered("\n\n    ", "Shape square", cut).contains(&"Shape".to_string()), "the type a method of a union gives");
    }
    // A variant being written, with no body below it, is a name being declared: nothing is offered.
    assert!(offered("Circle(int radius)\n    ", "Empty", true).is_empty(), "a variant being named");
    std::fs::remove_file(&path).unwrap();
}

/// What is offered after `test` (choice 2807): the declarations of the file an example may be
/// of, and after a type and a dot its methods; after `test "`, nothing, as in a text.
#[test]
fn what_is_offered_for_an_example() {
    sg::fetch::fetch_nothing();
    let text = "struct Point {\n    int x\n\n    int sum(read this) {\n        return this.x\n    }\n}\n\nenum Color {\n    Red\n}\n\nconst int Limit = 3\n\n// Half of the value.\nint half(int value) {\n    return value / 2\n}\n\ntest half {\n    assert(half(Limit) == 1)\n}\n\ntest Point.sum {\n    assert(Point { x = 2 }.sum() == 2)\n}\n\ntest \"named\" {\n    assert(true)\n}\n\nvoid main() {\n    print(half(4))\n}\n";
    let path = std::env::temp_dir().join(format!("sg-complete-example-{}.sg", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let offered = |before: &str, name: &str| -> Vec<(String, String)> {
        let at = text.find(before).unwrap_or_else(|| panic!("`{before}` is in the program")) + before.len();
        let written = format!("{}{}", &text[..at], &text[at + name.len()..]);
        let found = sg::complete::offered(&path, true, HashMap::from([(path.clone(), written)]), &path, &path, at, &[]);
        let mut items: Vec<(String, String)> = found.map(|(_, items)| items.into_iter().map(|item| (item.label, item.doc)).collect()).unwrap_or_default();
        items.sort();
        items
    };
    let labels = |items: Vec<(String, String)>| items.into_iter().map(|(label, _)| label).collect::<Vec<_>>();
    assert_eq!(labels(offered("test ", "half")), ["Color", "Limit", "Point", "half", "main"]);
    // What is offered elsewhere shows the example under the comment.
    let called = offered("    print(", "half");
    let half = called.iter().find(|(label, _)| label == "half").unwrap();
    assert_eq!(half.1, "Half of the value\\.\n\nExample:\n\n```sg\nassert(half(Limit) == 1)\n```");
    assert_eq!(labels(offered("test Point.", "sum")), ["sum"]);
    assert!(offered("test \"", "named").is_empty());
    std::fs::remove_file(&path).unwrap();
}

/// What is offered in the shapes the completion once missed (choice 2793): the count of an array
/// named by a const of a block, a type in the one field of a struct that names a source, the
/// parameter after `from`, a name in a pattern of an `or` after the first, a `when` and an arm of a
/// `select` cut before their `=>`, an item of a value over several lines cut before its comma, a
/// dot after a `{...}` of an interpolated text in the head of an `if`, the `clone` of a box, a
/// function of an alias of a number, the `compare` the language makes for an enum, a raw text with
/// values, a loop with a label, a range in brackets, a `match` inside a call, a value that goes
/// on below after an operator, the token and the place of a `lock`, a type inside `<>` in a
/// variant, the type a method of a union gives, the head of an `if` over two lines, an item of a
/// `HashMap`, the `fromBytes` of a struct of structs of numbers, and the `toString` of a `bool` and the
/// `position` of a `TextError`, which had no row in the pages of the library.
#[test]
fn what_is_offered_in_the_shapes_once_missed() {
    sg::fetch::fetch_nothing();
    let text = "alias Count = int\n\nstruct Label {\n    string text\n}\n\nstruct Point : ICopyable {\n    int x\n}\n\nstruct Cursor<from source> {\n    read Label label\n}\n\nread Label labelOf(read Cursor c) from c.source {\n    return c.label\n}\n\nenum Level : sbyte, ICopyable, IComparable {\n    High = 1\n    Low = -1\n}\n\nunion Shape {\n    Rect(int width, int height)\n    Square(int side, int same)\n    Many(List<Shape> parts)\n\n    Shape unit() {\n        return Shape.Rect(1, 1)\n    }\n}\n\nstruct Queue {\n    List<int> items\n    bool done\n}\n\nstruct Bits {\n    byte low\n    ushort high\n}\n\nstruct Header {\n    Bits bits\n    uint size\n}\n\nint? take(shared locked Queue queue, CancellationToken token) {\n    int? item = null\n    lock (read token) queue as q when q.items.length() > 0 || q.done {\n        if q.items.length() > 0 {\n            item = q.items.removeLast()\n        }\n    } cancelled {\n        print(\"gave up\")\n    }\n    return item\n}\n\nstruct Pair {\n    string left\n    string right\n}\n\nint area(Shape s) {\n    return match s {\n        Rect(w, h) or Square(w, h) when w > 0 => w * h\n        Many(parts) => (int)parts.length()\n        _ => 0\n    }\n}\n\nvoid main() {\n    const int Cells = 3\n    int[Cells] grid = int[Cells](1)\n    var label = Label { text = \"a\".clone() }\n    var cursor = Cursor { label = read label }\n    var p = Pair {\n        left = label.text.clone(),\n        right = \"R\".clone(),\n    }\n    var path = \"a/b\".clone()\n    if path.startsWith(read $\"{p.left}/\".toString()) || path.endsWith(\"b\") {\n        print(path)\n    }\n    var boxed = new Point { x = 1 }\n    var copy = boxed.clone()\n    print(copy.x + (Count.parse(\"2\") ?? 0) + Level.High.compare(read Level.Low))\n    print($\"\"\"{path} done\"\"\")\n    rows: for cell in grid {\n        for again in grid {\n            if again > cell {\n                continue rows\n            }\n        }\n        print(cell)\n    }\n    for i in (0..grid.length()).reversed() {\n        print(i)\n    }\n    print(match labelOf(read cursor).text.length() {\n        0 => \"empty\"\n        _ => \"full\"\n    })\n    var mixed = area(Shape.Rect(grid[0], 1)) ^\n        grid[1]\n    print(mixed)\n    if grid[0] == 1 && grid[1] == 1 &&\n        grid[2] == 1 {\n        print(\"ones\")\n    }\n    var names = HashMap<int, string> { {grid[0], \"one\"} }\n    print(names.length())\n    var packed = byte[8](0)\n    var header = Header.fromBytes(read packed)\n    print(header.size)\n    print((grid[0] == 1).toString())\n    match string.fromUtf8(packed[..1]) {\n        Ok(text) => print(text.length())\n        Error(cause) => print(cause.position)\n    }\n    var numbers = Channel<int>(1)\n    var tx = numbers.sender()\n    _ = tx.send(grid[0])\n    select {\n        numbers.receive() as n => print(n)\n        ended => print(\"ended\")\n    }\n    print(area(Shape.Rect(2, 3)) + cursor.label.text.length())\n}\n";
    let path = std::env::temp_dir().join(format!("sg-complete-shapes-{}.sg", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let offered = |before: &str, name: &str, cut: bool| -> bool {
        let at = text.find(before).unwrap_or_else(|| panic!("`{before}` is in the program")) + before.len();
        assert!(text[at..].starts_with(name), "`{name}` follows `{before}`");
        let line_end = text[at..].find('\n').map_or(text.len(), |end| at + end);
        let written = match cut {
            true => format!("{}{}", &text[..at], &text[line_end..]),
            false => format!("{}{}", &text[..at], &text[at + name.len()..]),
        };
        let found = sg::complete::offered(&path, false, HashMap::from([(path.clone(), written)]), &path, &path, at, &[]);
        found.is_some_and(|(_, items)| items.iter().any(|item| item.label == name))
    };
    let places = [
        ("    int[", "Cells"),
        ("= int[", "Cells"),
        ("    read ", "Label"),
        (") from ", "c"),
        ("or Square(", "w"),
        ("Square(w, h) when ", "w"),
        ("        left = ", "label"),
        ("|| path.", "endsWith"),
        ("boxed.", "clone"),
        ("(Count.", "parse"),
        ("Level.High.", "compare"),
        ("print($\"\"\"{", "path"),
        ("rows: for cell in ", "grid"),
        ("(0..", "grid"),
        ("print(match labelOf(read ", "cursor"),
        ("area(Shape.Rect(", "grid"),
        ("    select {\n        ", "numbers"),
        ("        numbers.", "receive"),
        ("    lock (read ", "token"),
        ("(read token) ", "queue"),
        ("    Many(List<", "Shape"),
        ("parts)\n\n    ", "Shape"),
        ("    if grid[0] == 1 && ", "grid"),
        ("== 1 &&\n        ", "grid"),
        ("HashMap<int, string> { {", "grid"),
        ("Header.", "fromBytes"),
        ("== 1).", "toString"),
        ("print(cause.", "position"),
    ];
    for cut in [false, true] {
        for (before, name) in places {
            assert!(offered(before, name, cut), "`{name}` after `{before}`, {}", if cut { "the line cut" } else { "the whole line" });
        }
    }
    std::fs::remove_file(&path).unwrap();
}

/// What is offered in a program that is one file of a folder costs the same whatever else the
/// folder holds (choice 2645): the check behind a request has a hole where the name is written,
/// and for the mistake of that hole it read every other file of the folder, to say which of them
/// declares the name, a hint no request shows. With 2,000 files beside, the request takes no more
/// than a few times what it takes alone (0.4 ms alone and 74 ms among them, before).
#[test]
fn what_is_offered_costs_the_same_among_many_files() {
    sg::fetch::fetch_nothing();
    let text = "int twice(int value) {\n    return value * 2\n}\n\nvoid main() {\n    print(twice(21))\n}\n";
    let at = text.rfind("twice").unwrap();
    let asked = |name: &str, beside: usize| {
        let dir = std::env::temp_dir().join(format!("sg-complete-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.sg");
        std::fs::write(&path, text).unwrap();
        for each in 0..beside {
            std::fs::write(dir.join(format!("other{each}.sg")), format!("int other{each}() {{\n    return {each}\n}}\n")).unwrap();
        }
        // The shortest of a few, so that a busy machine is not what is measured.
        let mut shortest = std::time::Duration::MAX;
        for _ in 0..7 {
            let started = std::time::Instant::now();
            let found = sg::complete::offered(&path, false, HashMap::from([(path.clone(), text.to_string())]), &path, &path, at, &[]);
            shortest = shortest.min(started.elapsed());
            assert!(found.is_some_and(|(_, items)| items.iter().any(|item| item.label == "twice")), "`twice` is offered in {name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        shortest
    };
    let (alone, among) = (asked("alone", 0), asked("among", 2000));
    // The folder is still listed once, for a folder named as a type, and Windows lists 2,000
    // names in several milliseconds where the others take a fraction of one (14.7 ms on a
    // runner of Windows on Arm, against 1.0 alone): the room beside is for the listing, far
    // under what reading the files took.
    let listing = std::time::Duration::from_millis(if cfg!(windows) { 50 } else { 5 });
    assert!(among < alone * 5 + listing, "alone {alone:?}, among 2,000 files {among:?}");
}
