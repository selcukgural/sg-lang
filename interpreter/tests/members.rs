//! What holds the members the language server shows over a call of the language's own true
//! (choice 2480): every row `website/plain/build.mjs` takes from the tables of the library into
//! `src/help/members.tsv` names a member the checker knows, on a type it is written under; and a
//! call of one is shown with its row.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use sg::index::{Index, Target};

/// How a value of each type of the pages is written: as the type of a parameter, or after `=` as
/// the value of a variable. A row passes when one of them takes it.
fn values(owner: &str) -> &'static [&'static str] {
    match owner {
        "string" => &["ref string", "= $\"a{1}\""],
        "char" => &["char"],
        "number" => &["int", "double", "byte", "float"],
        "List" => &["ref List<int>", "ref List<byte>", "ref List<string>"],
        "HashMap" => &["ref HashMap<int, int>"],
        "HashSet" => &["ref HashSet<int>"],
        "T[N]" => &["ref int[4]"],
        "T[]" => &["ref int[]"],
        "StreamReader" => &["ref StreamReader"],
        "StreamWriter" => &["ref StreamWriter"],
        "Task" => &["Task<int>"],
        "TaskGroup" => &["read TaskGroup"],
        "Channel" => &["read Channel<int>"],
        "Sender" => &["read Sender<int>"],
        "atomic" => &["read shared atomic int"],
        "CancellationSource" => &["read CancellationSource"],
        "CancellationToken" => &["read CancellationToken"],
        "IoError" => &["read IoError"],
        "NumberError" => &["read NumberError"],
        "TextError" => &["read TextError"],
        "bool" => &["bool"],
        "Result" => &["read Result<int, int>"],
        "T?" => &["ref int?"],
        "T" => &["ref int"],
        // The head of a generic function, written whole: its `where` asks for what the rows need.
        "type parameter" => &["<T>(read T v) where T : IClonable, IEquatable, IComparable"],
        "shared" => &["ref shared List<int>"],
        "struct" => &["ref ProbeStruct"],
        "enum" => &["ref ProbeEnum", "ref ProbeFlags"],
        "TcpListener" => &["read TcpListener"],
        "TcpStream" => &["ref TcpStream"],
        "UnixListener" => &["read UnixListener"],
        "UnixStream" => &["ref UnixStream"],
        _ => &[],
    }
}

/// A struct, an enum and a `flags enum` of the program, for what the language makes for every
/// one (choice 2543).
const PROBE_TYPES: &str = "struct ProbeStruct : IClonable, IEquatable {\n    int x\n}\n\nenum ProbeEnum : int, IClonable, IEquatable, IComparable {\n    A = 1\n}\n\nflags enum ProbeFlags : uint {\n    A\n}\n";

/// How the type is written in front of the dot of a call on the type.
fn written(owner: &str) -> &'static [&'static str] {
    match owner {
        "number" => &["int", "double"],
        "List" => &["List<int>"],
        "string" => &["string"],
        "char" => &["char"],
        "File" => &["File"],
        "Task" => &["Task"],
        "Atomic" => &["Atomic"],
        "TaskGroup" => &["TaskGroup"],
        "Channel" => &["Channel"],
        "CancellationSource" => &["CancellationSource"],
        "CancellationToken" => &["CancellationToken"],
        "IoError" => &["IoError"],
        "struct" => &["ProbeStruct"],
        "enum" => &["ProbeEnum", "ProbeFlags"],
        "TcpListener" => &["TcpListener"],
        "TcpStream" => &["TcpStream"],
        "UnixListener" => &["UnixListener"],
        "UnixStream" => &["UnixStream"],
        "Memory" => &["Memory"],
        "C" => &["C"],
        "CString" => &["CString"],
        "OperatingSystem" => &["OperatingSystem"],
        _ => &[],
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("members").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every row is a member the checker knows: a call of it with no arguments may be refused for
/// what it is given, but not for its name.
#[test]
fn every_row_is_a_member_the_checker_knows() {
    let rows: Vec<sg::help::Member> = sg::help::members().collect();
    assert!(rows.len() > 200, "{} rows", rows.len());
    // The rows of one line of a table, by the line: the line is right when one of them is.
    let mut lines: BTreeMap<(&str, &str, &str), Vec<usize>> = BTreeMap::new();
    for (at, row) in rows.iter().enumerate() {
        lines.entry((row.address, row.signature, row.name)).or_default().push(at);
    }
    // A function of its own for each way a row is written: a body shows its first mistake.
    let mut text = format!("void main() {{\n}}\n\n{PROBE_TYPES}");
    let mut probes: Vec<(usize, usize, usize)> = Vec::new();
    let mut unknown = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        // Each the body of a function, whose name is given when it is written.
        let ways: Vec<String> = match row.is_static {
            // A variant is tested by a pattern, with a `_` for each value it holds.
            _ if row.is_variant => {
                let held = row.signature.split('`').find_map(|code| code.strip_prefix(row.name)?.strip_prefix('(')?.strip_suffix(')')).or_else(|| row.signature.strip_prefix(row.name)?.strip_prefix('(')?.strip_suffix(')'));
                let pattern = match held {
                    Some(fields) if !fields.trim().is_empty() => format!("{}({})", row.name, vec!["_"; fields.split(',').count()].join(", ")),
                    _ => row.name.to_string(),
                };
                values(row.owner).iter().map(|ty| format!("({ty} v) {{\n    _ = v is {pattern}\n}}\n")).collect()
            }
            // A function of the language's own, of no type (choice 2544).
            _ if row.owner.is_empty() => vec![format!("() {{\n    {}()\n}}\n", row.name)],
            true => written(row.owner).iter().map(|ty| format!("() {{\n    {ty}.{}()\n}}\n", row.name)).collect(),
            // A field, `position` of a `TextError`: a row of its name alone, read.
            false if !row.signature.contains('(') && row.signature == row.name => values(row.owner).iter().map(|ty| format!("({ty} v) {{\n    _ = v.{}\n}}\n", row.name)).collect(),
            false => values(row.owner)
                .iter()
                .map(|ty| match ty.strip_prefix("= ") {
                    Some(value) => format!("() {{\n    var v = {value}\n    v.{}()\n}}\n", row.name),
                    None if ty.starts_with('<') => format!("{ty} {{\n    v.{}()\n}}\n", row.name),
                    None => format!("({ty} v) {{\n    v.{}()\n}}\n", row.name),
                })
                .collect(),
        };
        if ways.is_empty() {
            unknown.push(format!("{} {}", row.owner, row.name));
        }
        for way in ways {
            let start = text.len();
            text.push_str(&format!("void probe{}{way}", probes.len()));
            probes.push((at, start, text.len()));
        }
    }
    assert!(unknown.is_empty(), "rows of a type the test cannot write a value of: {unknown:?}");
    // A member no type has is refused, so the probes can fail.
    text.push_str("void unknownProbe(ref List<int> v) {\n    v.noSuchMember()\n}\n");
    let dir = folder("probe");
    std::fs::write(dir.join("main.sg"), &text).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let wrong = sg::examine(&sources, |_, _| ()).wrong;
    assert!(wrong.iter().any(|diag| diag.msg.contains("has no method `noSuchMember`")), "{:?}", wrong.iter().map(|diag| diag.msg.clone()).collect::<Vec<_>>());
    let base = sources.files.iter().find(|file| file.path.ends_with("main.sg")).unwrap().start;
    // A probe whose body has a mistake about the name of the member.
    let refused = |probe: &(usize, usize, usize)| {
        let name = rows[probe.0].name;
        wrong.iter().any(|diag| {
            let at = diag.span.start.saturating_sub(base);
            at >= probe.1 && at < probe.2 && (diag.msg.contains(&format!("has no method `{name}`")) || diag.msg.contains(&format!("has no function `{name}`")) || diag.msg.contains(&format!("has no variant `{name}`")) || diag.msg.contains(&format!("named `{name}`")) || diag.msg.contains("has no field") || diag.msg.contains("is not a"))
        })
    };
    let mut failed = Vec::new();
    for ((address, signature, name), ats) in &lines {
        let taken = probes.iter().filter(|probe| ats.contains(&probe.0)).any(|probe| !refused(probe));
        if !taken {
            let owners: Vec<&str> = ats.iter().map(|at| rows[*at].owner).collect();
            let shown: Vec<String> = probes.iter().filter(|probe| ats.contains(&probe.0)).filter_map(|probe| wrong.iter().find(|diag| (probe.1..probe.2).contains(&diag.span.start.saturating_sub(base))).map(|diag| diag.msg.clone())).collect();
            failed.push(format!("{name} on {owners:?} ({signature}; {address}): {shown:?}"));
        }
    }
    assert!(failed.is_empty(), "{} rows name no member the checker knows:\n{}", failed.len(), failed.join("\n"));
}

/// A call of a member of the language's own is known to the index as the language's, under the
/// type its row is written under.
#[test]
fn a_call_of_the_language_is_shown_with_its_row() {
    let text = "static List<int> kept = List<int>()\n\nvoid main() {\n    print(kept.length())\n    var items = List<int>()\n    items.add(1)\n    var text = \"abc\"\n    print(text.length())\n    var counts = HashMap<string, int>()\n    counts.add(\"a\", 1)\n    var parsed = int.parse(\"12\")\n    print(parsed is Ok(value) ? value : 0)\n    var more = List<int>.withCapacity(4)\n    more.add(2)\n}\n";
    let dir = folder("calls");
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    assert!(found.wrong.is_empty(), "{:?}", found.wrong.iter().map(|diag| diag.msg.clone()).collect::<Vec<_>>());
    let index = found.seen.unwrap();
    let file = sources.files.iter().position(|file| file.path.ends_with("main.sg")).unwrap();
    let target = |word: &str| {
        let at = text.find(word).unwrap_or_else(|| panic!("`{word}` is not written")) + word.find('.').map_or(0, |dot| dot + 1);
        index.ref_at(file, at).map(|named| named.target.clone())
    };
    for (word, full) in [("kept.length", "List.length"), ("items.add", "List.add"), ("text.length", "string.length"), ("counts.add", "HashMap.add"), ("int.parse", "number.parse"), ("List<int>.withCapacity", "List.withCapacity")] {
        assert_eq!(target(word), Some(Target::Language(full.to_string())), "{word}");
        let (owner, name) = full.split_once('.').unwrap();
        assert!(!sg::help::member(owner, name).is_empty(), "no row for {full}");
    }
}

/// A call the language does for a type, a member it makes, a variant of `Result` and a function
/// of the language are each known under the row their page writes (choices 2537, 2543, 2544).
#[test]
fn what_the_language_does_or_makes_is_shown_with_its_row() {
    let text = "struct Label : IClonable, IEquatable {\n    int size\n}\n\nenum Level : int, ICopyable, IComparable {\n    Low = 1\n}\n\nflags enum Access : byte {\n    Read\n}\n\nResult<int, int> half(int n) {\n    return Ok(n / 2)\n}\n\nvoid main() {\n    print(File.exists(\"a.txt\"))\n    var c = 'x'\n    _ = c.category()\n    var label = Label { size = 1 }\n    var copy = label.clone()\n    print(copy.equals(read label))\n    print(Level.fromValue(1) is null)\n    var access = Access.none()\n    print(access.has(Access.Read) || access.isEmpty())\n    int? kept = 3\n    var taken = kept.take()\n    var number = 1\n    var old = number.replace(2)\n    var counter = new shared atomic 0\n    _ = counter.fetchAdd(1)\n    match half(4) {\n        Ok(value) => print(value)\n        Error(cause) => panic($\"{cause}\")\n    }\n    print($\"{taken ?? 0} {old}\")\n}\n";
    let dir = folder("made");
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let sources = sg::load_over(&dir.join("main.sg"), true, &HashMap::new()).unwrap();
    let found = sg::examine(&sources, |prog, decls| Index::build(prog, decls, &sources, &[]));
    assert!(found.wrong.is_empty(), "{:?}", found.wrong.iter().map(|diag| diag.msg.clone()).collect::<Vec<_>>());
    let index = found.seen.unwrap();
    let file = sources.files.iter().position(|file| file.path.ends_with("main.sg")).unwrap();
    // The place of the name: after the dot of `word`, or `word` itself.
    let target = |word: &str| {
        let at = text.find(word).unwrap_or_else(|| panic!("`{word}` is not written")) + word.find('.').map_or(0, |dot| dot + 1);
        index.ref_at(file, at).map(|named| named.target.clone())
    };
    for (word, full) in [
        ("File.exists", "File.exists"),
        ("c.category", "char.category"),
        ("label.clone", "struct.clone"),
        ("copy.equals", "struct.equals"),
        ("Level.fromValue", "enum.fromValue"),
        ("Access.none", "enum.none"),
        ("access.has", "enum.has"),
        ("access.isEmpty", "enum.isEmpty"),
        ("kept.take", "T?.take"),
        ("number.replace", "T.replace"),
        ("counter.fetchAdd", "atomic.fetchAdd"),
        ("Ok(n", "Result.Ok"),
        ("Ok(value", "Result.Ok"),
        ("Error(cause", "Result.Error"),
        ("print(File", "print"),
        ("panic(", "panic"),
    ] {
        assert_eq!(target(word), Some(Target::Language(full.to_string())), "{word}");
        let (owner, name) = full.rsplit_once('.').unwrap_or(("", full));
        assert!(!sg::help::member(owner, name).is_empty(), "no row for {full}");
    }
}

/// `src/help/members.tsv` was made from the pages as they are: the signature of every row is still
/// written on its page (`npm run build` in `website/plain` makes the file again).
#[test]
fn every_row_is_on_its_page() {
    let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../website/docs/library");
    let mut pages: HashMap<String, String> = HashMap::new();
    let mut stale = Vec::new();
    for row in sg::help::members() {
        let page = row.address.trim_start_matches("https://sg-lang.org/library/").split('#').next().unwrap().to_string();
        let text = pages.entry(page.clone()).or_insert_with(|| std::fs::read_to_string(library.join(format!("{page}.md"))).unwrap_or_default().replace('`', "").replace("\\|", "|"));
        if !text.contains(row.signature) {
            stale.push(format!("{page}: {} {}: {}", row.owner, row.name, row.signature));
        }
    }
    assert!(stale.is_empty(), "src/help/members.tsv is older than the pages; run `npm run build` in website/plain:\n{}", stale.join("\n"));
}
