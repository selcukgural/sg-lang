//! A compiled program in the system's debugger (choices 1943 to 1948): a debug build carries what
//! a debugger reads, and the C names the lines of SG, so that a breakpoint is set on a line of a
//! `.sg` file, the frames of the stack name the program's own files and lines, and the source is
//! shown from where it lies however the debugger was started. lldb on macOS, gdb on Linux; on
//! Windows, where the CI has no debugger that runs without a window, the `.pdb` beside the
//! program is read for the files of SG it names.
//!
//! The formatters of `src/debug` (`sg_lldb.py`, `sg_gdb.py`) are loaded into the same debuggers,
//! and the values of a program are read as they show them: a text as its text, a list as its
//! items, a map as its keys and values. `sg.natvis` is not run: no debugger here reads it.
//!
//! The program lies in a folder whose name has a space and letters that are not ASCII, and the
//! debugger runs in another folder, so that only the absolute path the C gives finds its source.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const MAIN: &str = "use shapes

int sum(read List<int> xs) {
    var total = 0
    for x in xs {
        total += x
    }
    return total
}

void main(List<string> args) {
    var xs = List<int>()
    xs.add(3)
    xs.add(4)
    print(sum(read xs))
    print(shapes.area((int)args.length() + 2, 5))
}
";

const AREA: &str = "public int area(int width, int height) {
    var product = width * height
    return product
}
";

/// The line of `total += x` in `MAIN`, of the call of `sum`, of `var product` in `AREA` and of the
/// `print` of the area. The
/// width comes from the command line, so that an optimised build cannot work `area` out before
/// it runs.
#[cfg(not(windows))]
const ADD_LINE: usize = 6;
#[cfg(not(windows))]
const CALL_LINE: usize = 15;
#[cfg(not(windows))]
const AREA_LINE: usize = 2;
#[cfg(not(windows))]
const PRINT_LINE: usize = 16;

/// The longest a build or a debugger may take: far more than either does.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

fn finished(command: &mut Command) -> Output {
    use std::io::Read;
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap_or_else(|error| panic!("cannot start {:?}: {error}", command.get_program()));
    let take = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = take(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = take(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{:?} {:?} did not end within {} s", command.get_program(), command.get_args().collect::<Vec<_>>(), LIMIT.as_secs());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    Output { status, stdout: out.join().unwrap(), stderr: err.join().unwrap() }
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The program and its module written into a folder of their own, under a name with a space
/// and letters that are not ASCII. The folder is in the system's temporary folder, not in the
/// repository's `target/`: on macOS a program the debugger starts waits for the user's leave to
/// open a file under `~/Documents` or `~/Desktop`, where a repository often lies, and would wait
/// for ever.
fn written(name: &str) -> PathBuf {
    let dir = written_as(name, MAIN);
    std::fs::create_dir_all(dir.join("shapes")).unwrap();
    std::fs::write(dir.join("shapes").join("area.sg"), AREA).unwrap();
    dir
}

/// A program of one file, written as `written` writes its own.
fn written_as(name: &str, main: &str) -> PathBuf {
    let top = std::env::temp_dir().join("sg-debugger-tests").join(name);
    let _ = std::fs::remove_dir_all(&top);
    let dir = top.join("çalışma klasörü");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.sg"), main).unwrap();
    dir
}

/// `sg build main.sg` in `dir` with these words; the program it made.
fn built(dir: &Path, stem: &str, words: &[&str]) -> PathBuf {
    let out = finished(Command::new(env!("CARGO_BIN_EXE_sg")).args(["build", "main.sg", "-o", stem]).args(words).current_dir(dir));
    assert!(out.status.success(), "sg build failed:\n{}", text(&out));
    PathBuf::from(sg::cc::program_file(&dir.join(stem).to_string_lossy()))
}

/// The debugger of this system, run in the folder above the program's with these commands, each
/// after a breakpoint is met; what it wrote.
#[cfg(not(windows))]
fn debugged(program: &Path, breaks: &[String], commands: &[&str]) -> String {
    session(program, false, true, breaks, commands)
}

/// The same, with the formatters of `src/debug` loaded first when `formatted`: the file of
/// this system's debugger is copied into the folder the debugger runs in, which has no space in
/// its path, and loaded from there by its name. gdb writes letters that are not ASCII as they
/// are only where the terminal is said to take them (`utf8`); lldb always does.
#[cfg(not(windows))]
fn session(program: &Path, formatted: bool, utf8: bool, breaks: &[String], commands: &[&str]) -> String {
    started(program, formatted, utf8, &[], breaks, commands)
}

/// The same, with the commands of `before` given once the formatters are loaded and before
/// the program is started: the words the program is run with, a setting of the formatters.
#[cfg(not(windows))]
fn started(program: &Path, formatted: bool, utf8: bool, before: &[String], breaks: &[String], commands: &[&str]) -> String {
    let above = program.parent().and_then(Path::parent).unwrap();
    let file = if cfg!(target_os = "macos") { "sg_lldb.py" } else { "sg_gdb.py" };
    if formatted {
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("debug").join(file), above.join(file)).unwrap();
    }
    let mut command;
    if cfg!(target_os = "macos") {
        command = Command::new("lldb");
        command.arg("--batch").arg("--no-lldbinit");
        if formatted {
            command.arg("-o").arg(format!("command script import {file}"));
        }
        for each in before {
            command.arg("-o").arg(each);
        }
        for at in breaks {
            command.arg("-o").arg(format!("breakpoint set --file {at}"));
        }
        command.arg("-o").arg("run");
        for each in commands {
            command.arg("-o").arg(each);
        }
        command.arg("-o").arg("kill").arg("--").arg(program);
    } else {
        command = Command::new("gdb");
        if formatted {
            command.env("LC_ALL", if utf8 { "C.UTF-8" } else { "C" });
            command.arg("-iex").arg(format!("source {file}"));
        }
        command.args(["-batch", "-nx", "-ex", "set pagination off", "-ex", "set breakpoint pending on"]);
        for each in before {
            command.arg("-ex").arg(each);
        }
        for at in breaks {
            command.arg("-ex").arg(format!("break {at}"));
        }
        command.arg("-ex").arg("run");
        for each in commands {
            command.arg("-ex").arg(each);
        }
        command.arg("-ex").arg("kill").arg(program);
    }
    let out = finished(command.current_dir(above));
    text(&out)
}

/// lldb names a breakpoint's place by the file and the line; gdb by the same with a colon.
#[cfg(not(windows))]
fn place(file: &str, line: usize) -> String {
    if cfg!(target_os = "macos") {
        format!("{file} --line {line}")
    } else {
        format!("{file}:{line}")
    }
}

/// The commands that show the stack, the variables of the frame and the source of the frame.
#[cfg(not(windows))]
fn stack() -> &'static str {
    if cfg!(target_os = "macos") { "thread backtrace" } else { "bt" }
}

/// The first breakpoint is let go, so that the loop does not stop on it again.
#[cfg(not(windows))]
fn forget_first() -> &'static str {
    if cfg!(target_os = "macos") { "breakpoint delete --force 1" } else { "delete 1" }
}

#[cfg(not(windows))]
fn locals() -> &'static str {
    if cfg!(target_os = "macos") { "frame variable" } else { "info locals" }
}

#[test]
#[cfg(not(windows))]
fn a_debug_build_stops_on_lines_of_sg() {
    let dir = written("lines");
    let program = built(&dir, "prog", &[]);
    let said = debugged(&program, &[place("main.sg", ADD_LINE), place("area.sg", AREA_LINE)], &[stack(), locals(), forget_first(), "continue", stack(), locals()]);
    // The first stop: in `sum`, called from `main`, both named by the lines of `main.sg`.
    assert!(said.contains(&format!("main.sg:{ADD_LINE}")), "no stop at main.sg:{ADD_LINE}:\n{said}");
    assert!(said.contains(&format!("main.sg:{CALL_LINE}")), "the frame of main is not at main.sg:{CALL_LINE}:\n{said}");
    assert!(said.contains("f_sum") && said.contains("f_main"), "the frames do not name sum and main:\n{said}");
    assert!(said.contains("v_total"), "the variable total is not shown:\n{said}");
    // The source is shown, though the debugger runs in another folder: found by its absolute path.
    assert!(said.contains("total += x"), "the line of SG is not shown:\n{said}");
    // The second stop: in the module's file, in its folder.
    assert!(said.contains(&format!("area.sg:{AREA_LINE}")), "no stop at area.sg:{AREA_LINE}:\n{said}");
    assert!(said.contains("var product = width * height"), "the line of the module is not shown:\n{said}");
    assert!(said.contains("v_width") && said.contains("v_height"), "the parameters of area are not shown:\n{said}");
    // The C's own lines name the C file, not a line of SG (choice 1945).
    assert!(!said.contains("main.sg:0"), "a line 0 of SG:\n{said}");
}

/// A line whose C holds temporaries in blocks of their own (`print` of a call) is one place to
/// stop at, and is stopped on once (choice 2575): clang wrote a block of the debug information
/// for each block that declared a temporary, and lldb set the breakpoint once in each, so that
/// `continue` stopped on the same line again. The C of the line holds such blocks: the test
/// looks at what it was written for.
#[test]
#[cfg(not(windows))]
fn a_line_is_stopped_on_once() {
    let dir = written("once");
    let out = finished(Command::new(env!("CARGO_BIN_EXE_sg")).args(["emit-c", "main.sg"]).current_dir(&dir));
    let code = String::from_utf8_lossy(&out.stdout).into_owned();
    let call = code.lines().skip_while(|line| !line.starts_with(&format!("#line {CALL_LINE} "))).nth(1).unwrap_or_default();
    assert!(call.trim_start().starts_with("{ ") && call.contains(" sg_t") && call.contains("SG_NODEBUG"), "the C of the line holds no block with a temporary: {call}");
    let program = built(&dir, "prog", &[]);
    let continues = ["continue"; 3];
    let said = debugged(&program, &[place("main.sg", CALL_LINE), place("main.sg", PRINT_LINE)], &continues);
    assert!(!said.contains("locations"), "a line has more than one place:\n{said}");
    let stops = if cfg!(target_os = "macos") {
        said.matches("stop reason = breakpoint").count()
    } else {
        said.lines().filter(|line| line.starts_with("Breakpoint ") && line.contains(", ")).count()
    };
    assert_eq!(stops, 2, "each line is not stopped on once:\n{said}");
    assert!(said.contains("exited"), "the program did not run to its end:\n{said}");
}

/// An optimised build given `-g` (choice 1944): what is computed is folded and spread over the
/// helpers it is inlined into, so a line of arithmetic may have no place of its own, as in any
/// optimised C; a line that calls (`print`) keeps one, and the stack names it.
#[test]
#[cfg(not(windows))]
fn a_release_build_with_g_stops_on_lines_of_sg() {
    let dir = written("release");
    let program = built(&dir, "prog", &["--release", "--", "-g"]);
    let said = debugged(&program, &[place("main.sg", PRINT_LINE)], &[stack()]);
    assert!(said.contains(&format!("main.sg:{PRINT_LINE}")), "no stop at main.sg:{PRINT_LINE}:\n{said}");
    assert!(said.contains("print(shapes.area"), "the line of SG is not shown:\n{said}");
}

#[test]
#[cfg(not(windows))]
fn a_release_build_carries_no_lines() {
    let dir = written("plain");
    let program = built(&dir, "prog", &["--release"]);
    let bytes = std::fs::read(&program).unwrap();
    let found = bytes.windows(b"main.sg".len()).any(|window| window == b"main.sg");
    assert!(!found, "a release build names its file of SG");
    assert!(!program.with_extension("dSYM").exists(), "a release build has a .dSYM");
}

/// On Windows the `.pdb` names the files of SG by their paths, the folder that is not ASCII
/// in UTF-8.
#[test]
#[cfg(windows)]
fn a_debug_build_names_its_files_of_sg_in_its_pdb() {
    let dir = written("pdb");
    let program = built(&dir, "prog", &[]);
    let pdb = std::fs::read(program.with_extension("pdb")).expect("a debug build writes a .pdb");
    let has = |what: &str| pdb.windows(what.len()).any(|window| window == what.as_bytes());
    assert!(has("main.sg"), "the .pdb does not name main.sg");
    assert!(has("area.sg"), "the .pdb does not name area.sg");
    assert!(has("çalışma klasörü"), "the .pdb does not name the folder as it is written");
}

/// The C names the language's own module by the name messages give it (choice 1947), and the
/// C after the lines of SG by the C file of the build (1945).
#[test]
fn the_c_names_the_lines_of_its_files() {
    let dir = written("emitted");
    std::fs::write(dir.join("paths.sg"), "void main() {\n    print(Path.join(\"a\", \"b\"))\n}\n").unwrap();
    let out = finished(Command::new(env!("CARGO_BIN_EXE_sg")).args(["emit-c", "paths.sg"]).current_dir(&dir));
    assert!(out.status.success(), "{}", text(&out));
    let code = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(code.contains("\"<built-in>/std/path.sg\""), "the module's own file is not named");
    let own = code.lines().find(|line| line.starts_with("#line 2 ") && line.contains("paths.sg")).expect("a #line of paths.sg");
    let path = own.trim_start_matches("#line 2 ");
    assert!(path.starts_with('"') && Path::new(&decoded(path)).is_absolute(), "the path is not absolute: {own}");
    // The same file, however the folders on the way are written (`/var` is `/private/var` on macOS).
    assert_eq!(std::fs::canonicalize(decoded(path)).unwrap(), std::fs::canonicalize(dir.join("paths.sg")).unwrap());
    // Each `#line` of the C file names the line after it.
    for (at, line) in code.lines().enumerate() {
        if let Some(rest) = line.strip_prefix("#line ").filter(|rest| rest.ends_with(" \"paths.c\"")) {
            let number: usize = rest.split(' ').next().unwrap().parse().unwrap();
            assert_eq!(number, at + 2, "{line}");
        }
    }
    assert!(code.lines().any(|line| line.ends_with(" \"paths.c\"")), "no line gives the C back its own lines");
    assert!(!code.lines().any(|line| line.starts_with("#line") && line.contains(" @")), "a mark was left");
}

/// A C string as `#line` takes it, back to its text: `\\`, `\"`, `\?` and three octal digits.
fn decoded(literal: &str) -> String {
    let inner = &literal[1..literal.len() - 1];
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\' {
            let c = bytes[at + 1];
            if c.is_ascii_digit() {
                out.push(u8::from_str_radix(&inner[at + 1..at + 4], 8).unwrap());
                at += 4;
                continue;
            }
            out.push(c);
            at += 2;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8(out).unwrap()
}

// ---- the formatters of `src/debug` ----
// None of it is used on Windows, where no debugger is run.

/// A program that holds a value of every type the formatters show, each in a variable of
/// `main`: empty, of one item and of a thousand, text that is not ASCII, a list of lists, a map
/// of lists, an optional struct, an enum with what its variants carry, a `Result`, a value
/// that was moved out, a `shared` value with two owners; and `measure`, which is lent a text, a
/// list and a slice.
#[cfg(not(windows))]
const VALUES: &str = r#"struct Point : ICopyable {
    int x
    int y
}

struct Team {
    string name
    List<string> members
}

union Shape {
    Empty
    Circle(int radius)
    Label(string text, Point at)
}

Result<int, string> half(int n) {
    if n % 2 != 0 {
        return Error("odd")
    }
    return Ok(n / 2)
}

Result<void, string> check(int n) {
    if n < 0 {
        return Error("below zero")
    }
    return Ok()
}

void spend(Result<void, string> given) {
    match given {
        Ok() => print("fine")
        Error(cause) => print(cause)
    }
}

void show(Shape shape) {
    match shape {
        Empty => print("empty")
        Circle(radius) => print(radius)
        Label(text, at) => print(text.length() + at.x)
    }
}

int measure(read string text, read List<int> items, read string? missing, read int[] window) {
    var size = (int)text.length() + (int)items.length() + (int)window.length()
    if missing is null {
        size += 1
    }
    return size
}

void main(List<string> args) {
    var empty = ""
    var word = "merhaba dünya"
    var quotes = "a \"b\"\n\tc\\"
    var hidden = "a\u{202e}b\u{feff}c\u{9b}d\u{1b}"
    var grown = "a"
    grown.write("bc")
    var letter = 'ş'
    var none = List<int>()
    var one = List<int> { 7 }
    var many = List<int>()
    for i in 0..1000 {
        many.add(i * 2)
    }
    var nested = List<List<string>> { List<string> { "a", "bç" }, List<string>() }
    var letters = List<char> { 'a', 'ş' }
    var array = int[3] { 10, 20, 30 }
    var ages = HashMap<string, List<int>>()
    ages.add("ada", List<int> { 1, 2 })
    ages.add("grace", List<int>())
    var noAges = HashMap<int, int>()
    var seen = HashSet<int> { 3, 1, 2 }
    int? missing = null
    int? found = 5
    char? initial = 'ç'
    Point? spot = Point { x = 1, y = 2 }
    Point? nowhere = null
    string? maybe = "yes"
    var team = Team { name = "core", members = List<string> { "ada" } }
    var shape = Shape.Label("hi", Point { x = 3, y = 4 })
    var circle = Shape.Circle(9)
    var blank = Shape.Empty
    var gone = Shape.Circle(1)
    show(gone)
    var good = half(8)
    var bad = half(7)
    var fine = check(1)
    (int quotient, int remainder) pair = (3, 1)
    var deep = ("one", (1, 2.5), Point { x = 5, y = 6 }, 'ş')
    var owner = new shared Team { name = "shared", members = List<string>() }
    var second = share owner
    var size = measure(read word, read many, null, many[1..4])
    print(size + (int)args.length())
    print((good ?? 0) + (bad ?? 0))
    spend(fine)
    print(empty.length() + quotes.length() + hidden.length() + grown.length() + none.length() + one.length() + nested.length() + letters.length())
    print(letter)
    print(array[0] + (int)ages.length() + (int)noAges.length() + (int)seen.length())
    print((missing ?? 0) + (found ?? 0))
    print(initial ?? 'x')
    print((spot ?? Point { x = 0, y = 0 }).x + (nowhere ?? Point { x = 0, y = 0 }).x)
    print(maybe ?? "no")
    print(team.name.length() + team.members.length() + owner.name.length() + second.name.length())
    show(shape)
    show(circle)
    show(blank)
    print(pair)
    print(deep.0.length() + deep.2.x)
}
"#;

/// A program for what a formatter must stand: `later` is stopped on its first line, before
/// any of its variables has a value, where `dirty` left bytes that mean nothing; `main` holds
/// a text of 100 MB, and a list and a map of a million entries.
#[cfg(not(windows))]
const HARD: &str = r#"struct Point : ICopyable {
    int x
    int y
}

union Shape {
    Empty
    Circle(int radius)
    Label(string text, Point at)
}

Result<void, string> check(int n) {
    if n < 0 {
        return Error("below zero")
    }
    return Ok()
}

void spend(Result<void, string> given) {
    match given {
        Ok() => print("fine")
        Error(cause) => print(cause)
    }
}

void show(Shape shape) {
    match shape {
        Empty => print("empty")
        Circle(radius) => print(radius)
        Label(text, at) => print(text.length() + at.x)
    }
}

// Leaves bytes that mean nothing where the next call has its variables.
int dirty(int seed) {
    var noise = long[600]()
    for i in 0..600 {
        noise[i] = 0x7f7f7f7f7f7f7f7f - (long)i * (long)seed
    }
    var sum = 0
    for i in 0..600 {
        sum += (int)(noise[i] % 7)
    }
    return sum
}

int later(int seed) {
    var early = seed
    var text = "set"
    var items = List<int> { 1, 2, 3 }
    var names = HashMap<string, int>()
    names.add("one", 1)
    var shape = Shape.Label("late", Point { x = 1, y = 2 })
    int? maybe = 4
    var verdict = check(seed)
    var array = long[4] { 1, 2, 3, 4 }
    var window = items[0..2]
    var count = (int)text.length() + (int)items.length() + (int)names.length() + (maybe ?? 0) + (int)array[0] + (int)window.length()
    show(shape)
    spend(verdict)
    return early + count
}

int measure(read string text, read List<long> items, read long[] window) {
    var size = (int)text.length() + (int)items.length() + (int)window.length()
    return size
}

void main(List<string> args) {
    print(dirty((int)args.length() + 3))
    print(later((int)args.length() + 3))
    var big = "ş".repeat(52428800)
    var longs = List<long>()
    var table = HashMap<int, int>()
    for i in 0..1000000 {
        longs.add((long)i)
        table.add(i, i * 2)
    }
    var word = "merhaba dünya"
    var letters = List<char> { 'a', 'ş', '\n' }
    var marks = HashSet<string> { "x", "y" }
    var shape = Shape.Circle(3)
    var bad = check(-1)
    var size = measure(read big, read longs, longs[10..20])
    print(size + (int)table.length() + (int)letters.length() + (int)marks.length() + (int)word.length())
    show(shape)
    spend(bad)
}
"#;

/// The number of the line of `source` that holds `text`.
#[cfg(not(windows))]
fn line_with(source: &str, text: &str) -> usize {
    source.lines().position(|line| line.contains(text)).unwrap_or_else(|| panic!("no line holds `{text}`")) + 1
}

/// Whether this system's debugger is there, with the Python the formatters are written in;
/// says why not when it is not.
#[cfg(not(windows))]
fn debugger_there() -> bool {
    let mut command;
    if cfg!(target_os = "macos") {
        command = Command::new("lldb");
        command.args(["--batch", "--no-lldbinit", "-o", "script print(6 * 7)"]);
    } else {
        command = Command::new("gdb");
        command.args(["-batch", "-nx", "-ex", "python print(6 * 7)"]);
    }
    let name = command.get_program().to_string_lossy().into_owned();
    match command.stdin(Stdio::null()).output() {
        Ok(out) if text(&out).contains("42") => true,
        Ok(out) => {
            eprintln!("skipped: {name} has no Python, which the formatters need:\n{}", text(&out));
            false
        }
        Err(error) => {
            eprintln!("skipped: {name} is not installed ({error})");
            false
        }
    }
}

/// The C of the program in `dir`, which holds the names its variables have in the debugger.
#[cfg(not(windows))]
fn emitted(dir: &Path) -> String {
    let out = finished(Command::new(env!("CARGO_BIN_EXE_sg")).args(["emit-c", "main.sg"]).current_dir(dir));
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The name the C gives a variable of a function: `v_many_12` for `many`, the number being the
/// compiler's. It is looked for from where the C defines the function.
#[cfg(not(windows))]
fn c_name(code: &str, function: &str, name: &str) -> String {
    let head = format!(" f_{function}(");
    let defined = |at: &usize| code[*at..].lines().next().is_some_and(|line| line.ends_with('{'));
    let from = code.match_indices(&head).map(|(at, _)| at).find(defined).unwrap_or_else(|| panic!("the C has no function `{function}`"));
    let code = &code[from..];
    let start = format!("v_{name}_");
    for (at, _) in code.match_indices(&start) {
        let digits: String = code[at + start.len()..].chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            return format!("{start}{digits}");
        }
    }
    panic!("the C has no variable `{name}`")
}

/// What the debugger wrote of the variable or parameter `name`, on one line: lldb writes the
/// children of a value on the lines after it, which are joined here with one space between.
/// A text is shown without its length, which is said only of one that is cut (choice 2488).
#[cfg(not(windows))]
fn value_of(said: &str, name: &str) -> String {
    let named = |line: &str| {
        let rest = if cfg!(target_os = "macos") { line.strip_prefix('(').and_then(|line| line.split_once(") ")).map(|(_, rest)| rest) } else { Some(line) };
        rest.and_then(|rest| rest.strip_prefix(&format!("v_{name}"))).is_some_and(|rest| {
            let rest = rest.strip_prefix('_').map_or(rest, |rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()));
            rest.starts_with(" = ")
        })
    };
    let mut lines = said.lines().skip_while(|line| !named(line));
    let Some(first) = lines.next() else { panic!("the debugger did not show `{name}`:\n{said}") };
    let mut shown = first.to_string();
    if cfg!(target_os = "macos") {
        for line in lines.take_while(|line| line.starts_with(' ') || *line == "}") {
            shown.push(' ');
            shown.push_str(line.trim());
        }
    }
    shown
}

/// The variable `name` is shown as this debugger shows it: what lldb writes after the name,
/// or what gdb does.
#[cfg(not(windows))]
#[track_caller]
fn shown_as(said: &str, name: &str, lldb: &str, gdb: &str) {
    let shown = value_of(said, name);
    let expected = if cfg!(target_os = "macos") { lldb } else { gdb };
    assert!(shown.ends_with(&format!(" = {expected}")), "`{name}` is not shown as `{expected}` but as:\n{shown}\nin:\n{said}");
}

/// The command that shows one variable by the name the C gives it.
#[cfg(not(windows))]
fn show_one(name: &str) -> String {
    if cfg!(target_os = "macos") { format!("frame variable {name}") } else { format!("print {name}") }
}

/// The command that puts a value in a place of the program's memory.
#[cfg(not(windows))]
fn put(place: &str, value: &str) -> String {
    if cfg!(target_os = "macos") { format!("expr {place} = {value}") } else { format!("set var {place} = {value}") }
}

/// The command that puts a byte in a place, whatever type the C gives the place: the tag of
/// an enum is an enum of C in a debug build, which lldb gives no number to.
#[cfg(not(windows))]
fn put_byte(place: &str, value: u8) -> String {
    if cfg!(target_os = "macos") { format!("expr *(unsigned char*)&{place} = {value}") } else { format!("set var *(unsigned char*)&{place} = {value}") }
}

/// The command that writes a line of its own, to tell the parts of a session apart.
#[cfg(not(windows))]
fn mark(text: &str) -> String {
    if cfg!(target_os = "macos") { format!("script print(\"{text}\")") } else { format!("python print(\"{text}\")") }
}

/// What the debugger wrote between the line `from` and the line `to`, which `mark` wrote.
#[cfg(not(windows))]
fn between<'a>(said: &'a str, from: &str, to: &str) -> &'a str {
    let start = said.find(&format!("\n{from}\n")).unwrap_or_else(|| panic!("no line `{from}`:\n{said}"));
    let rest = &said[start + from.len() + 2..];
    let end = rest.find(&format!("\n{to}\n")).unwrap_or_else(|| panic!("no line `{to}`:\n{said}"));
    // lldb writes each command before what it answers: the last line is the command that wrote `to`.
    let part = &rest[..end];
    match part.rfind('\n') {
        Some(last) if part[last + 1..].starts_with("(lldb) ") => &part[..last],
        _ => part,
    }
}

/// No formatter failed: neither debugger wrote what Python writes of an error.
#[cfg(not(windows))]
#[track_caller]
fn none_failed(said: &str) {
    for sign in ["Traceback", "Python Exception", "Error while executing Python"] {
        assert!(!said.contains(sign), "a formatter failed ({sign}):\n{said}");
    }
}

#[test]
#[cfg(not(windows))]
fn the_formatters_show_the_values_of_sg() {
    if !debugger_there() {
        return;
    }
    let dir = written_as("values", VALUES);
    let program = built(&dir, "prog", &[]);
    let code = emitted(&dir);
    let lldb = cfg!(target_os = "macos");
    let in_measure = line_with(VALUES, "if missing is null");
    let in_main = line_with(VALUES, "print(size + (int)args.length())");
    // gdb lists the parameters and the variables with two commands, lldb with one.
    let all = if lldb { vec!["frame variable"] } else { vec!["info args", "info locals"] };
    let (owner, letter, one) = (c_name(&code, "main", "owner"), c_name(&code, "main", "letter"), c_name(&code, "main", "one"));
    let (shape, bad) = (c_name(&code, "main", "shape"), c_name(&code, "main", "bad"));
    let raw = if lldb { format!("frame variable --raw {one} {shape} {bad}") } else { format!("print /r {one}") };
    let (raw_shape, raw_bad) = (format!("print /r {shape}"), format!("print /r {bad}"));
    let (rc, as_char, lent, stop) = (format!("sg-rc {owner}"), format!("sg-char {letter}"), mark("lent"), mark("main"));
    let mut commands = all.clone();
    commands.extend([lent.as_str(), "continue", stop.as_str()]);
    commands.extend(all.iter().copied());
    let (filtered, counts, character, as_c, end) = (mark("filtered"), mark("counts"), mark("character"), mark("as the C has it"), mark("end"));
    commands.extend([filtered.as_str(), "sg-locals", counts.as_str(), rc.as_str(), character.as_str(), as_char.as_str(), as_c.as_str(), raw.as_str()]);
    if !lldb {
        commands.extend([raw_shape.as_str(), raw_bad.as_str()]);
    }
    commands.push(end.as_str());
    let said = session(&program, true, true, &[place("main.sg", in_measure), place("main.sg", in_main)], &commands);
    none_failed(&said);

    // In `measure`: what is lent. A text is lent as a look at it, a list as a pointer to it,
    // which lldb writes before what it points at; a text that may be missing, and is, is `null`.
    let lent = &said[..said.find("\nlent\n").unwrap_or_else(|| panic!("the first stop was not met:\n{said}"))];
    shown_as(lent, "text", "\"merhaba dünya\"", "\"merhaba dünya\"");
    shown_as(lent, "missing", "null", "null");
    shown_as(lent, "window", "len=3 { [0] = 2 [1] = 4 [2] = 6 }", "len=3 = {2, 4, 6}");
    let items = value_of(lent, "items");
    assert!(items.contains("len=1000 cap=1024"), "the list that is lent:\n{items}");

    // In `main`: a variable of every type.
    let main = between(&said, "main", "filtered");
    // Text: empty, not ASCII, with what a text of SG escapes, and grown at run time.
    shown_as(main, "empty", "\"\"", "\"\"");
    shown_as(main, "word", "\"merhaba dünya\"", "\"merhaba dünya\"");
    shown_as(main, "quotes", r#""a \"b\"\n\tc\\""#, r#""a \"b\"\n\tc\\""#);
    // What is not seen is shown by its code, as `sg` writes a text it did not make.
    shown_as(main, "hidden", r#""a\u{202e}b\u{feff}c\u{9b}d\u{1b}""#, r#""a\u{202e}b\u{feff}c\u{9b}d\u{1b}""#);
    shown_as(main, "grown", "\"abc\"", "\"abc\"");
    // Lists: empty, of one item, of a thousand (each debugger writes as many as its own limit
    // says), of lists of text, of characters.
    shown_as(main, "none", if lldb { "len=0 cap=0 {}" } else { "len=0 cap=0" }, "len=0 cap=0");
    shown_as(main, "one", "len=1 cap=4 { [0] = 7 }", "len=1 cap=4 = {7}");
    let many = value_of(main, "many");
    let first = if lldb { " = len=1000 cap=1024 { [0] = 0 [1] = 2 [2] = 4 " } else { " = len=1000 cap=1024 = {0, 2, 4, " };
    assert!(many.contains(first), "the list of a thousand:\n{many}");
    shown_as(
        main,
        "nested",
        "len=2 cap=4 { [0] = len=2 cap=4 { [0] = \"a\" [1] = \"bç\" } [1] = len=0 cap=0 {} }",
        "len=2 cap=4 = {len=2 cap=4 = {\"a\", \"bç\"}, len=0 cap=0}",
    );
    shown_as(main, "letters", "len=2 cap=4 { [0] = 'a' [1] = 'ş' }", "len=2 cap=4 = {'a', 'ş'}");
    shown_as(main, "array", "len=3 { [0] = 10 [1] = 20 [2] = 30 }", "len=3 = {10, 20, 30}");
    // A map: each value under its key, in the order they were added. A set: its keys.
    shown_as(
        main,
        "ages",
        "len=2 { [\"ada\"] = len=2 cap=4 { [0] = 1 [1] = 2 } [\"grace\"] = len=0 cap=0 {} }",
        "len=2 = {[\"ada\"] = len=2 cap=4 = {1, 2}, [\"grace\"] = len=0 cap=0}",
    );
    shown_as(main, "noAges", if lldb { "len=0 {}" } else { "len=0" }, "len=0");
    shown_as(main, "seen", "len=3 { [0] = 3 [1] = 1 [2] = 2 }", "len=3 = {3, 1, 2}");
    // Optional values: `null`, or the value as it is shown by itself.
    shown_as(main, "missing", "null", "null");
    shown_as(main, "found", "5", "5");
    shown_as(main, "initial", "'ç'", "'ç'");
    shown_as(main, "spot", "{ x = 1 y = 2 }", "{x = 1, y = 2}");
    shown_as(main, "nowhere", "null", "null");
    shown_as(main, "maybe", "\"yes\"", "\"yes\"");
    // A struct: its fields by the names SG gives them.
    shown_as(
        main,
        "team",
        "{ name = \"core\" members = len=1 cap=4 { [0] = \"ada\" } }",
        "{name = \"core\", members = len=1 cap=4 = {\"ada\"}}",
    );
    // An enum: its variant by its name, which a debug build has (choice 2490), and what that
    // variant carries; `moved` where its value was taken.
    shown_as(main, "shape", "Label { text = \"hi\" at = (x = 3, y = 4) }", "Label = {text = \"hi\", at = {x = 3, y = 4}}");
    shown_as(main, "circle", "Circle { radius = 9 }", "Circle = {radius = 9}");
    shown_as(main, "blank", "Empty", "Empty");
    shown_as(main, "gone", "moved", "moved");
    // A `Result`.
    shown_as(main, "good", "Ok(4)", "Ok(4)");
    shown_as(main, "bad", "Error(\"odd\")", "Error(\"odd\")");
    shown_as(main, "fine", "Ok", "Ok");
    // A tuple: its items as `print` writes them, and lldb names its type as SG does (choice 2776).
    shown_as(main, "pair", "(3, 1)", "(3, 1)");
    shown_as(main, "deep", "(\"one\", (1, 2.5), {x = 5, y = 6}, 'ş')", "(\"one\", (1, 2.5), {x = 5, y = 6}, 'ş')");
    if lldb {
        assert!(main.contains("((int, int)) v_pair") && main.contains("((string, (int, double), Point, char)) v_deep"), "the types of the tuples:\n{main}");
    }
    // A `char` by itself, which a debug build names (2495).
    shown_as(main, "letter", "'ş'", "'ş'");
    // A `shared` value, which a debug build names too: its owners, and those that look at it.
    let owner_shown = value_of(main, "owner");
    assert!(if lldb { owner_shown.ends_with(" owners=2 weak=0") } else { owner_shown.ends_with(" = owners=2 weak=0 = {name = \"shared\", members = len=0 cap=0}") }, "the `shared` value:\n{owner_shown}");

    // `sg-locals`: the parameter and the variables, each as it was shown above, without what
    // the C computes on the way, which the debugger's own command lists among them in a build
    // of GCC. A build of clang writes no temporary for a debugger (choice 2575).
    let filtered = between(&said, "filtered", "counts");
    let clang = cfg!(target_os = "macos") || std::env::var("CC").is_ok_and(|cc| cc.contains("clang"));
    if clang {
        assert!(!main.contains("sg_t"), "a build of clang shows a temporary:\n{main}");
    } else {
        assert!(main.contains("sg_t"), "the debugger's own command shows no temporary, so the filter is not tried:\n{main}");
    }
    assert!(!filtered.contains("sg_t"), "`sg-locals` shows a temporary:\n{filtered}");
    // The `i` of the loop above is of a block the program has left.
    assert!(!filtered.contains("v_i_") && !filtered.contains("out of scope"), "`sg-locals` shows a variable of another block:\n{filtered}");
    for variable in ["args", "word", "many", "ages", "shape", "size"] {
        assert_eq!(value_of(filtered, variable), value_of(main, variable), "`{variable}` under `sg-locals`");
    }

    // The two other commands, and a value as the C has it.
    assert_eq!(between(&said, "counts", "character").lines().last(), Some("owners=2 weak=0"), "{said}");
    assert_eq!(between(&said, "character", "as the C has it").lines().last(), Some("'ş' U+015F"), "{said}");
    let as_c = between(&said, "as the C has it", "end");
    assert!(as_c.contains("ptr = 0x") && as_c.contains("len = 1") && as_c.contains("cap = 4"), "the list as the C has it:\n{as_c}");
    // Without the formatters a debug build still names the variant: the tag is an enum of C,
    // of one byte by `packed` or, on Windows, by a type written after its name (`SG_TAG`).
    assert!(code.contains("SG_TAG_BEGIN typedef SG_TAG(T_Shape, uint8_t) { T_Shape_Empty = 0, T_Shape_Circle = 1, T_Shape_Label = 2, T_Shape_moved = 255 } T_Shape; SG_TAG_END"), "the tag of `Shape` in the C");
    assert!(code.contains("#define SG_TAG(name, type) enum name : type") && code.contains("#define SG_TAG(name, type) enum __attribute__((packed)) name"), "the two ways a tag is one byte");
    assert!(as_c.contains("tag = T_Shape_Label") && as_c.contains("tag = sg_Error"), "the tags as the C has them:\n{as_c}");

    // gdb in a terminal that takes only ASCII: the other letters are written as SG escapes them.
    if !lldb {
        let word = c_name(&code, "main", "word");
        let said = session(&program, true, false, &[place("main.sg", in_main)], &[&show_one(&word)]);
        none_failed(&said);
        assert!(said.contains(r#" = "merhaba d\u{fc}nya""#), "the text in a terminal of ASCII:\n{said}");
    }
}

#[test]
#[cfg(not(windows))]
fn the_formatters_stand_what_means_nothing() {
    if !debugger_there() {
        return;
    }
    let dir = written_as("hard", HARD);
    let program = built(&dir, "prog", &[]);
    let code = emitted(&dir);
    let lldb = cfg!(target_os = "macos");
    let all = if lldb { vec!["frame variable"] } else { vec!["info args", "info locals"] };
    let name = |name: &str| c_name(&code, "main", name);
    let (big, longs, table, word, letters, marks, shape, bad) = (name("big"), name("longs"), name("table"), name("word"), name("letters"), name("marks"), name("shape"), name("bad"));
    let limit = |limit: &str, to: usize| if lldb { format!("script sg_lldb.MAX_{} = {to}", limit.to_uppercase()) } else { format!("set sg-max-{limit} {to}") };
    // Each step: a line that names it, what is put into the program's memory, and the value shown.
    let steps: Vec<(&str, String, &String)> = vec![
        ("a length beyond memory", put(&format!("{longs}.len"), "1LL << 60"), &longs),
        ("a length below zero", put(&format!("{longs}.len"), "-5"), &longs),
        ("a text nowhere", put(&format!("{big}.ptr"), "(uint8_t*)8"), &big),
        ("an enum moved out", put_byte(&format!("{shape}.tag"), 255), &shape),
        ("a tag of no variant of the enum", put_byte(&format!("{shape}.tag"), 9), &shape),
        ("a map without entries", put(&format!("{table}.entries"), "0"), &table),
        ("a tag of no variant", put_byte(&format!("{bad}.tag"), 9), &bad),
        ("a length beyond the room", put(&format!("{marks}.len"), "2000000000"), &marks),
        ("two children", limit("children", 2), &letters),
        ("ten bytes", limit("text", 10), &word),
    ];
    let mut commands: Vec<String> = all.iter().map(|each| each.to_string()).collect();
    commands.extend([mark("unset"), "continue".to_string()]);
    commands.extend(all.iter().map(|each| each.to_string()));
    commands.extend([mark("lent"), put("v_items", "0"), show_one("v_items"), mark("null"), "continue".to_string(), mark("main")]);
    commands.extend(all.iter().map(|each| each.to_string()));
    for (step, change, shown) in &steps {
        commands.extend([mark(step), change.clone(), show_one(shown)]);
    }
    commands.push(mark("end"));
    let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
    let breaks = [place("main.sg", line_with(HARD, "var early = seed")), place("main.sg", line_with(HARD, "return size")), place("main.sg", line_with(HARD, "print(size + (int)table.length()"))];
    let start = std::time::Instant::now();
    let said = session(&program, true, true, &breaks, &commands);
    let took = start.elapsed();
    none_failed(&said);
    // Every command was reached: nothing a variable held stopped the debugger or made it wait.
    assert!(said.contains("\nend\n"), "the session did not reach its end:\n{said}");
    assert!(took < std::time::Duration::from_secs(120), "the session took {took:?}");

    // On the first line of `later` no variable has its value yet: each is shown, as what it
    // happens to hold or as `<invalid>`.
    let unset = &said[..said.find("\nunset\n").unwrap()];
    for variable in ["text", "items", "names", "shape", "maybe", "verdict", "array", "window"] {
        let shown = value_of(unset, variable);
        assert!(shown.len() < 20_000, "`{variable}` before it has a value is shown in {} bytes", shown.len());
    }

    // In `measure`: a text of 100 MB is shown by its first bytes and its length, a list of a
    // million items by as many as the debugger's own limit; a pointer to no list is `null`.
    let lent = between(&said, "unset", "lent");
    let text = value_of(lent, "text");
    assert!(text.ends_with("\"... len=104857600") && text.contains("= \"şşşşşşşş") && text.len() < 1000, "the text of 100 MB:\n{text}");
    assert!(value_of(lent, "items").contains("len=1000000 cap=1048576"), "the list of a million:\n{lent}");
    let null = between(&said, "lent", "null");
    assert!(null.trim_end().ends_with(if lldb { "v_items = NULL" } else { " = null" }), "a pointer to no list:\n{null}");

    // In `main`: the same, and a map of a million entries.
    let main = between(&said, "main", steps[0].0);
    let shown = value_of(main, "big");
    assert!(shown.ends_with("\"... len=104857600") && shown.len() < 1000, "the text of 100 MB:\n{shown}");
    let shown = value_of(main, "longs");
    assert!(shown.contains(" = len=1000000 cap=1048576 ") && shown.len() < 20_000, "the list of a million:\n{shown}");
    let shown = value_of(main, "table");
    assert!(shown.contains(" = len=1000000 ") && shown.contains(if lldb { "[0] = 0 [1] = 2 [2] = 4 " } else { "{[0] = 0, [1] = 2, [2] = 4, " }) && shown.len() < 20_000, "the map of a million:\n{shown}");

    // What cannot be is said to be invalid, and what was moved out to be moved.
    let after = |step: usize| between(&said, steps[step].0, steps.get(step + 1).map_or("end", |next| next.0)).trim_end().to_string();
    for step in [0, 1, 2, 4, 5, 6, 7] {
        let shown = after(step);
        let invalid = if lldb && [0, 1, 5, 7].contains(&step) { " = <invalid> {}" } else { " = <invalid>" };
        assert!(shown.ends_with(invalid), "{}:\n{shown}", steps[step].0);
    }
    assert!(after(3).ends_with(" = moved"), "an enum moved out:\n{}", after(3));
    // The limits a session sets: two of three characters, and ten bytes of a text, which end
    // in the middle of its `ü`, so nine are shown.
    let two = after(8);
    assert!(two.contains("'a'") && two.contains("'ş'") && !two.contains("'\\n'"), "two children:\n{two}");
    assert!(after(9).ends_with(" = \"merhaba d\"... len=14"), "ten bytes:\n{}", after(9));
}

// ---- what a debug build names: variants, frames of async functions, panics, functions ----

/// Two `async` functions, one awaiting the other, with parameters, variables and a wait.
#[cfg(not(windows))]
const ASYNC: &str = r#"async int worker(string name, int ms) {
    var count = ms * 2
    var label = $"{name}!"
    await Task.delay(ms)
    var total = count + (int)label.toString().length()
    print(total)
    return total
}

async void main() {
    var first = await worker("fast", 10)
    var items = List<int> { first }
    var second = await worker("slow", 20)
    print(items.length() + second)
}
"#;

/// A method with `this`, one without, and two tests.
#[cfg(not(windows))]
const TYPED: &str = r#"struct Point : ICopyable {
    int x
    int y

    public int sum(read this) {
        return this.x + this.y
    }

    public Point origin() {
        return Point { x = 0, y = 0 }
    }
}

int twice(int n) {
    return n * 2
}

test "twice doubles" {
    assert(twice(2) == 4)
}

test "a point sums" {
    var p = Point { x = 1, y = 2 }
    assert(p.sum() + Point.origin().x == 3)
}

test "has \"quotes\"" {
    var p = Point { x = 3, y = 4 }
    assert(p.sum() == 7)
}

test "long LONG" {
    var p = Point { x = 5, y = 6 }
    assert(p.sum() == 11)
}

void main() {
    print(twice(3))
}
"#;

/// Programs that panic: in `main` of a program with one thread, in a thread of its own, in an
/// `async` task and in a test.
#[cfg(not(windows))]
const PANIC_PLAIN: &str = r#"int pick(read List<int> xs, int at) {
    var chosen = xs[at]
    return chosen
}

void main(List<string> args) {
    var xs = List<int> { 1, 2, 3 }
    var at = 7 + (int)args.length()
    print(pick(read xs, at))
}
"#;
#[cfg(not(windows))]
const PANIC_THREAD: &str = r#"int pick(int at) {
    var xs = List<int> { 1, 2, 3 }
    return xs[at]
}

void main(List<string> args) {
    var task = Task.run(pick, 7 + (int)args.length())
    print(task.wait())
}
"#;
#[cfg(not(windows))]
const PANIC_TASK: &str = r#"async int pick(int at) {
    var xs = List<int> { 1, 2, 3 }
    await Task.delay(1)
    return xs[at]
}

async void main(List<string> args) {
    var picked = await pick(7 + (int)args.length())
    print(picked)
}
"#;
#[cfg(not(windows))]
const PANIC_TEST: &str = r#"int pick(int at) {
    var xs = List<int> { 1, 2, 3 }
    return xs[at]
}

test "the first holds" {
    assert(pick(0) == 1)
}

test "a pick past the end" {
    assert(pick(7) == 1)
}

void main() {
    print(pick(1))
}
"#;

/// The command that gives the program its words, to be given before it is started.
#[cfg(not(windows))]
fn words_of_run(words: &str) -> String {
    if cfg!(target_os = "macos") { format!("settings set -- target.run-args {words}") } else { format!("set args {words}") }
}

/// A frame of the stack that names `function` as this debugger writes a frame: lldb between
/// the program and the parameters, gdb at the start of the frame's text.
#[cfg(not(windows))]
#[track_caller]
fn frame_named(said: &str, function: &str) {
    let found = if cfg!(target_os = "macos") { said.contains(&format!("`{function}(")) || said.contains(&format!("`{function} at ")) } else { said.contains(&format!(" {function} (")) };
    assert!(found, "no frame is named `{function}`:\n{said}");
}

#[cfg(not(windows))]
#[track_caller]
fn no_frame_named(said: &str, function: &str) {
    let found = if cfg!(target_os = "macos") { said.contains(&format!("`{function}(")) || said.contains(&format!("`{function} at ")) } else { said.contains(&format!(" {function} (")) };
    assert!(!found, "a frame is named `{function}`:\n{said}");
}

/// A release build given `-g` has the C of a release build, which names less (2490, 2495): the
/// formatters show the number of a variant, a `char` by itself as a number, and a `shared`
/// value as the pointer it is, and the two commands say the rest. `-O0` keeps the variables
/// where the debugger finds them.
#[test]
#[cfg(not(windows))]
fn the_formatters_show_a_release_build_given_g() {
    if !debugger_there() {
        return;
    }
    let dir = written_as("release values", VALUES);
    let program = built(&dir, "prog", &["--release", "--", "-g", "-O0"]);
    let out = finished(Command::new(env!("CARGO_BIN_EXE_sg")).args(["emit-c", "main.sg", "--release"]).current_dir(&dir));
    let code = String::from_utf8_lossy(&out.stdout).into_owned();
    for word in ["sg_panic_stop", "T_Shape", "typedef uint32_t sg_char", "sg_SH_", "sg_result_tag"] {
        assert!(!code.contains(word), "the C of a release build has `{word}`");
    }
    let lldb = cfg!(target_os = "macos");
    let all = if lldb { vec!["frame variable"] } else { vec!["info args", "info locals"] };
    let (owner, letter) = (c_name(&code, "main", "owner"), c_name(&code, "main", "letter"));
    let (rc, as_char, counts, character, end) = (format!("sg-rc {owner}"), format!("sg-char {letter}"), mark("counts"), mark("character"), mark("end"));
    let mut commands = all.clone();
    commands.extend([counts.as_str(), rc.as_str(), character.as_str(), as_char.as_str(), end.as_str()]);
    let said = session(&program, true, true, &[place("main.sg", line_with(VALUES, "print(size + (int)args.length())"))], &commands);
    none_failed(&said);
    let main = &said[..said.find("\ncounts\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))];
    shown_as(main, "shape", "tag 2 { text = \"hi\" at = (x = 3, y = 4) }", "tag 2 = {text = \"hi\", at = {x = 3, y = 4}}");
    shown_as(main, "blank", "tag 0", "tag 0");
    shown_as(main, "gone", "moved", "moved");
    shown_as(main, "bad", "Error(\"odd\")", "Error(\"odd\")");
    shown_as(main, "letter", "351", "351");
    shown_as(main, "letters", "len=2 cap=4 { [0] = U+0061 U'a' [1] = U+015F U'ş' }", "len=2 cap=4 = {97 U'a', 351 U'ş'}");
    assert!(!value_of(main, "owner").contains("owners="), "a `shared` value of a release build is a plain pointer:\n{main}");
    assert_eq!(between(&said, "counts", "character").lines().last(), Some("owners=2 weak=0"), "{said}");
    assert_eq!(between(&said, "character", "end").lines().last(), Some("'ş' U+015F"), "{said}");
}

/// The variables of an `async` function lie in its frame (choice 2492): `sg-locals` lists
/// them from there, the frame is shown with their names of SG and the frame of the function
/// it awaits, and the stack names the two functions (2494). On the first line of a function
/// its frame is half built: what it shows is its parameters and what its memory happens to
/// hold, and nothing fails.
#[test]
#[cfg(not(windows))]
fn the_formatters_show_the_frame_of_an_async_function() {
    if !debugger_there() {
        return;
    }
    let dir = written_as("async", ASYNC);
    let program = built(&dir, "prog", &[]);
    let lldb = cfg!(target_os = "macos");
    let frame = if lldb { "frame variable *sg_f" } else { "print *sg_f" };
    let (half, whole, stack, own, above, caller, shown, end) = (mark("half"), mark("whole"), mark("stack"), mark("own"), mark("above"), mark("caller"), mark("shown"), mark("end"));
    let commands = ["sg-locals", frame, half.as_str(), "continue", whole.as_str(), self::stack(), stack.as_str(), "sg-locals", own.as_str(), "up", above.as_str(), "sg-locals", caller.as_str(), frame, shown.as_str(), end.as_str()];
    let breaks = [place("main.sg", line_with(ASYNC, "var count = ms * 2")), place("main.sg", line_with(ASYNC, "var total = count"))];
    let said = session(&program, true, true, &breaks, &commands);
    none_failed(&said);
    assert!(said.contains("\nend\n"), "the session did not reach its end:\n{said}");

    // Half built: the parameters are there, the variables are not yet.
    let half = &said[..said.find("\nhalf\n").unwrap()];
    assert!(half.contains("sg_f->v_name = \"fast\"") && half.contains("sg_f->v_ms = 10"), "the parameters of a frame half built:\n{half}");

    // The stack names the functions of SG, and leaves the runtime's as they are.
    let stack = between(&said, "whole", "stack");
    frame_named(stack, "worker");
    frame_named(stack, "main");
    frame_named(stack, "a_run_main");
    no_frame_named(stack, "a_poll_worker");

    // In `worker`: its parameters and variables, by the names the C gives them in its frame.
    let own = between(&said, "stack", "own");
    for line in ["sg_f->v_name = \"fast\"", "sg_f->v_ms = 10", "sg_f->v_count_1 = 20"] {
        assert!(own.lines().any(|shown| shown.ends_with(line)), "`sg-locals` in an async function has no `{line}`:\n{own}");
    }
    assert!(!own.contains("sg_t") && !own.contains("sg_state"), "`sg-locals` shows what the C computes on the way:\n{own}");

    // In `main`, which awaits it: its own variables, and the frame of `worker` inside its own.
    let caller = between(&said, "above", "caller");
    assert!(caller.contains("sg_f->v_first_") && caller.contains("sg_f->v_items_"), "the variables of the caller:\n{caller}");
    let awaited = caller.lines().find(|line| line.contains("sg_f->sg_u.")).unwrap_or_else(|| panic!("the frame it awaits is not listed:\n{caller}"));
    let fields = if lldb { "(name = \"fast\", ms = 10, count = 20, total = " } else { "{name = \"fast\", ms = 10, count = 20, total = " };
    assert!(awaited.contains(fields), "the frame it awaits:\n{awaited}");

    // The frame itself: the names of SG, no `sg_state`, and `awaits`.
    let shown = between(&said, "caller", "shown");
    let shown: String = shown.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    for part in ["first = ", "items = ", "second = ", &format!("awaits = {fields}")] {
        assert!(shown.contains(part), "the frame of `main` has no `{part}`:\n{shown}");
    }
    assert!(!shown.contains("sg_state") && !shown.contains("sg_t") && !shown.contains("v_first"), "the frame of `main` shows the names of the C:\n{shown}");
}

/// A debug build stops where it panics (choice 2493): on `sg_panic_stop`, which every panic
/// calls first, with the frames of the program above it; in a program of one thread, in a
/// thread of its own, in an `async` task and in a test. `sg-panic-stop off` lets the program
/// end as it does without a debugger.
#[test]
#[cfg(not(windows))]
fn a_debug_build_stops_where_it_panics() {
    if !debugger_there() {
        return;
    }
    let none: &[&str] = &[];
    let cases = [("panic plain", PANIC_PLAIN, none, None), ("panic thread", PANIC_THREAD, none, None), ("panic task", PANIC_TASK, none, None), ("panic test", PANIC_TEST, &["--test"][..], Some("--only 1"))];
    for (name, source, how, words) in cases {
        let dir = written_as(name, source);
        let program = built(&dir, "prog", how);
        let before: Vec<String> = words.map(words_of_run).into_iter().collect();
        let said = started(&program, true, true, &before, &[], &[stack(), &mark("end")]);
        none_failed(&said);
        assert!(said.contains("\nend\n"), "{name}: the session did not reach its end:\n{said}");
        // Stopped before the message is written, in the function every panic calls.
        assert!(said.contains("sg_panic_stop"), "{name}: no stop on `sg_panic_stop`:\n{said}");
        let ended = if cfg!(target_os = "macos") { "exited with status = 1" } else { "exited with code 01" };
        assert!(!said.contains(ended), "{name}: the program ended:\n{said}");
        frame_named(&said, "pick");
        let line = line_with(source, "xs[at]");
        assert!(said.contains(&format!("main.sg:{line}")), "{name}: the stack does not name main.sg:{line}:\n{said}");
        if source == PANIC_TEST {
            frame_named(&said, "test \"a pick past the end\"");
        }

        // Turned off: the program writes its panic and ends with 1.
        let mut before = before.clone();
        before.push("sg-panic-stop off".to_string());
        let said = started(&program, true, true, &before, &[], &[&mark("end")]);
        none_failed(&said);
        assert!(said.contains("panic: index 7 is out of range"), "{name}: the panic is not written:\n{said}");
        assert!(said.contains(ended), "{name}: the program did not end with 1:\n{said}");
    }
}

/// The stack names a function as SG does (choice 2494): a function of a module, a method by
/// its type, with `this` and without, a test by its name; a frame that is not SG's stays as
/// the debugger writes it, and `sg-frame-names off` gives the names of the C back.
#[test]
#[cfg(not(windows))]
fn the_stack_names_functions_as_sg_does() {
    if !debugger_there() {
        return;
    }
    // A function of a module.
    let dir = written("names");
    let program = built(&dir, "prog", &[]);
    let (named, plain) = (mark("named"), mark("plain"));
    let said = session(&program, true, true, &[place("area.sg", AREA_LINE)], &[stack(), &named, "sg-frame-names off", stack(), &plain]);
    none_failed(&said);
    let with = &said[..said.find("\nnamed\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))];
    frame_named(with, "shapes.area");
    frame_named(with, "main");
    frame_named(with, "sg_main");
    let without = between(&said, "named", "plain");
    frame_named(without, "f_6shapes_area");
    frame_named(without, "f_main");
    no_frame_named(without, "shapes.area");

    // Methods and a test.
    let dir = written_as("typed", TYPED);
    let program = built(&dir, "prog", &["--test"]);
    let (first, second) = (mark("first"), mark("second"));
    let breaks = [place("main.sg", line_with(TYPED, "return this.x + this.y")), place("main.sg", line_with(TYPED, "return Point { x = 0, y = 0 }"))];
    let said = started(&program, true, true, &[words_of_run("--only 1")], &breaks, &[stack(), &first, "continue", stack(), &second]);
    none_failed(&said);
    let with_this = &said[..said.find("\nfirst\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))];
    frame_named(with_this, "Point.sum");
    frame_named(with_this, "test \"a point sums\"");
    frame_named(with_this, "sg_run_test");
    let without_this = between(&said, "first", "second");
    frame_named(without_this, "Point.origin");

    // A copy of a generic function, by the name of the function and its types (choice 2829):
    // each copy stops at the line the function writes once.
    const GENERIC: &str = "struct Point : IComparable {\n    int x\n\n    int compare(read this, read Point other) {\n        return this.x - other.x\n    }\n}\n\nT larger<T>(T a, T b) where T : IComparable {\n    return a < b ? b : a\n}\n\nvoid main() {\n    print(larger(1, 2))\n    print(larger(\"a\", \"b\"))\n    print(larger(List<Point>().length(), 3))\n    var point = larger(Point { x = 1 }, Point { x = 2 })\n    print(point.x)\n}\n";
    let dir = written_as("generic", GENERIC);
    let program = built(&dir, "prog", &[]);
    let stop = [place("main.sg", line_with(GENERIC, "return a < b"))];
    let (first, second, third, fourth) = (mark("first"), mark("second"), mark("third"), mark("fourth"));
    let said = session(&program, true, true, &stop, &[stack(), &first, "continue", stack(), &second, "continue", stack(), &third, "continue", stack(), &fourth]);
    none_failed(&said);
    frame_named(&said[..said.find("\nfirst\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))], "larger<int>");
    frame_named(between(&said, "first", "second"), "larger<string>");
    frame_named(between(&said, "second", "third"), "larger<nint>");
    frame_named(between(&said, "third", "fourth"), "larger<Point>");

    // A loop over an iterator function (choice 2881): the copy of the function made for the
    // loop is named as the function, and the body of the loop, a function of C of its own, as
    // the function the loop is written in.
    const ITERATOR: &str = "yield long multiples(read List<long> xs) {\n    for x in read xs {\n        if x % 3 == 0 {\n            yield x\n        }\n    }\n}\n\nstruct Node {\n    long value\n    Node*? left\n\n    yield long values(read this) {\n        var left = read this.left\n        if left is not null {\n            for v in left.values() {\n                yield v\n            }\n        }\n        long own = this.value\n        yield own\n    }\n}\n\nvoid main() {\n    var xs = List<long> { 3, 4 }\n    long total = 0\n    for x in multiples(read xs) {\n        total += x\n    }\n    var node = Node { value = 2, left = new Node { value = 1, left = null } }\n    for v in node.values() {\n        total += v\n    }\n    print(total)\n}\n";
    let dir = written_as("iterator", ITERATOR);
    let program = built(&dir, "prog", &[]);
    let stop = [place("main.sg", line_with(ITERATOR, "total += x")), place("main.sg", line_with(ITERATOR, "long own = this.value"))];
    let (first, second) = (mark("first"), mark("second"));
    let said = session(&program, true, true, &stop, &[stack(), &first, "continue", stack(), &second]);
    none_failed(&said);
    let in_body = &said[..said.find("\nfirst\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))];
    // gdb says the stop by the name in C, before the stack: only the frames are looked at.
    frame_named(in_body, "multiples");
    frame_named(in_body, "main");
    frame_named(between(&said, "first", "second"), "Node.values");

    // A method of a copy of a generic struct or union, and a copy of a method with a type
    // parameter of its own: by the type with its types, then the method with its own.
    const GENERIC_TYPES: &str = "struct Stack<T> {\n    List<T> items\n\n    void push(ref this, T item) {\n        this.items.add(item)\n    }\n\n    U pass<U>(read this, U item) {\n        var kept = item\n        return kept\n    }\n\n    Stack<T> create() {\n        return Stack<T> { items = List<T>() }\n    }\n}\n\nunion Option<T> {\n    Some(T value)\n    None\n\n    bool there(read this) {\n        return this is Some(_)\n    }\n}\n\nstruct Box {\n    int value\n\n    T pick<T>(read this, T first, T second) {\n        return first\n    }\n\n    T made<T>(T item) {\n        var made = item\n        return made\n    }\n}\n\nvoid main() {\n    var stack = Stack<int>.create()\n    stack.push(1)\n    print(stack.pass(\"text\"))\n    print(Option.Some(2.5).there())\n    var box = Box { value = 1 }\n    print(box.pick(1, 2))\n    print(Box.made<long>(3))\n}\n";
    let dir = written_as("generic_types", GENERIC_TYPES);
    let program = built(&dir, "prog", &[]);
    let stop = [
        place("main.sg", line_with(GENERIC_TYPES, "return Stack<T> { items")),
        place("main.sg", line_with(GENERIC_TYPES, "this.items.add(item)")),
        place("main.sg", line_with(GENERIC_TYPES, "var kept = item")),
        place("main.sg", line_with(GENERIC_TYPES, "return this is Some(_)")),
        place("main.sg", line_with(GENERIC_TYPES, "return first")),
        place("main.sg", line_with(GENERIC_TYPES, "var made = item")),
    ];
    let marks: Vec<String> = ["first", "second", "third", "fourth", "fifth", "sixth"].iter().map(|word| mark(word)).collect();
    let mut commands: Vec<&str> = Vec::new();
    for (at, each) in marks.iter().enumerate() {
        if at > 0 {
            commands.push("continue");
        }
        commands.push(stack());
        commands.push(each);
    }
    let said = session(&program, true, true, &stop, &commands);
    none_failed(&said);
    frame_named(&said[..said.find("\nfirst\n").unwrap_or_else(|| panic!("the stop was not met:\n{said}"))], "Stack<int>.create");
    frame_named(between(&said, "first", "second"), "Stack<int>.push");
    frame_named(between(&said, "second", "third"), "Stack<int>.pass<string>");
    frame_named(between(&said, "third", "fourth"), "Option<double>.there");
    frame_named(between(&said, "fourth", "fifth"), "Box.pick<int>");
    frame_named(between(&said, "fifth", "sixth"), "Box.made<long>");

    // The name of a test is the program's: it is shown in quotes as a text is (what is not seen
    // by its code, choice 2649: no name of a test of SG has such a character, choice 2651, and
    // what another program holds there may), and at most 512 bytes of it are read.
    let long = "a".repeat(600);
    let dir = written_as("named", &TYPED.replace("LONG", &long));
    let program = built(&dir, "prog", &["--test"]);
    let stop = [place("main.sg", line_with(TYPED, "return this.x + this.y"))];
    let said = started(&program, true, true, &[words_of_run("--only 2")], &stop, &[stack()]);
    none_failed(&said);
    frame_named(&said, "test \"has \\\"quotes\\\"\"");
    let said = started(&program, true, true, &[words_of_run("--only 3")], &stop, &[stack()]);
    none_failed(&said);
    assert!(said.contains(&format!("test \"long {}", "a".repeat(500))) && said.contains("a\"...") && !said.contains(&"a".repeat(520)), "{said}");
}
