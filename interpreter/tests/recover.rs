//! A file that does not read is read to its end (choices 2516-2520): the first mistake of each
//! declaration and method is told, and what is not wrong is kept in the tree for the editor.
//! Held here over the programs of the repository cut at their bytes, over each of their
//! declarations broken in turn, over a file of 5 MB, and over the shapes a file has while it is
//! written: a bracket or a brace not closed, a string not ended.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sg::ast::Program;
use sg::diag::Diag;
use sg::parser::{first_mistake, parse_all};

/// How long one reading of a cut program may take in a debug build before it is taken to hang.
const LIMIT: Duration = Duration::from_secs(5);

fn cases() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("cases");
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "sg") && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("ok_"))).collect();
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

fn read(text: &str) -> (Program, Vec<Diag>) {
    parse_all(text, &[(0, text.len(), String::new(), Default::default())])
}

fn same(a: &Diag, b: &Diag) -> bool {
    a.msg == b.msg && a.span == b.span && a.hint == b.hint
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

/// Each `ok_` program, cut at its bytes: reading the part before the cut ends in time, without a
/// panic; it tells nothing when the part reads as before, and when it does not, its first mistake
/// is the one it was read with before (a mistake of the lexer is among those told, now in the order
/// of the places). One cut in each twenty is checked as the editor checks it, telling nothing.
/// `SG_CUT_ALL=1` cuts at every byte; by default at each line start and every 61st byte.
#[test]
fn every_cut_program_reads_to_its_end() {
    let all = std::env::var_os("SG_CUT_ALL").is_some();
    let started = Instant::now();
    let cuts = std::sync::atomic::AtomicUsize::new(0);
    let wrong = in_parallel(&cases(), |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut wrong = Vec::new();
        let places = (0..=text.len()).filter(|&at| text.is_char_boundary(at) && (all || at % 61 == 0 || at == 0 || text.as_bytes()[at - 1] == b'\n'));
        for (n, at) in places.enumerate() {
            let part = &text[..at];
            cuts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let begun = Instant::now();
            let found = std::panic::catch_unwind(|| read(part));
            let took = begun.elapsed();
            let Ok((_, told)) = found else {
                wrong.push(format!("{name} cut at {at}: the parser panicked"));
                continue;
            };
            if took > LIMIT {
                wrong.push(format!("{name} cut at {at}: reading took {took:?}"));
            }
            match first_mistake(part) {
                None if !told.is_empty() => wrong.push(format!("{name} cut at {at}: reads, but {} mistake(s) told, first `{}`", told.len(), told[0].msg)),
                None => {}
                Some(first) if told.is_empty() => wrong.push(format!("{name} cut at {at}: `{}` is not told", first.msg)),
                Some(first) => {
                    let lexer = sg::lexer::lex(part, sg::diag::Span::new(0, part.len()), false).is_err();
                    let kept = match lexer {
                        true => told.iter().any(|diag| same(diag, &first)),
                        false => same(&told[0], &first),
                    };
                    if !kept {
                        wrong.push(format!("{name} cut at {at}: told first `{}` at {}, was `{}` at {}", told[0].msg, told[0].span.start, first.msg, first.span.start));
                    }
                }
            }
            if n % 20 == 0 {
                let sources = sg::Sources::single(part, "/sg-recover-nowhere/cut.sg");
                if std::panic::catch_unwind(|| sg::examine(&sources, |_, _| ())).is_err() {
                    wrong.push(format!("{name} cut at {at}: checking what was read panicked"));
                }
            }
        }
        wrong
    });
    eprintln!("{} cuts read in {:?}", cuts.into_inner(), started.elapsed());
    assert!(wrong.is_empty(), "{} cut(s) wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The names a tree declares: its functions, structs, enums and the methods of each.
fn declared(program: &Program) -> Vec<String> {
    let mut names: Vec<String> = program.funcs.iter().map(|func| func.name.clone()).collect();
    for decl in &program.structs {
        names.push(decl.name.clone());
        names.extend(decl.methods.iter().map(|method| format!("{}.{}", decl.name, method.name)));
    }
    for decl in &program.enums {
        names.push(decl.name.clone());
        names.extend(decl.methods.iter().map(|method| format!("{}.{}", decl.name, method.name)));
    }
    // A static in a block is given its value by a function named by its place, which the line
    // put in moves.
    names.retain(|name| !name.contains('#'));
    names.sort();
    names
}

/// A line put at the top of a body, by its number: a mistake of the parser, a string not ended,
/// a bracket not closed, a character the lexer does not take.
const BREAKS: [&str; 4] = ["x = = 1", "var s = \"open", "print((1)", "var c = 1 @ 2"];

/// Each function and method of each `ok_` program whose head ends its line with `{`, broken in
/// turn by a line at the top of its body: one mistake is told, on that line (or, for a bracket
/// not closed, on the line that goes on without closing it), and the tree keeps every function,
/// struct, enum and method the program declares.
#[test]
fn a_broken_body_leaves_the_rest() {
    let started = Instant::now();
    let tries = std::sync::atomic::AtomicUsize::new(0);
    let wrong = in_parallel(&cases(), |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let Ok(program) = sg::parser::parse(&text) else { return Vec::new() };
        let before = declared(&program);
        let mut heads: Vec<usize> = program.funcs.iter().map(|func| func.name_span.end).collect();
        heads.extend(program.structs.iter().flat_map(|decl| decl.methods.iter().map(|method| method.name_span.end)));
        heads.extend(program.enums.iter().flat_map(|decl| decl.methods.iter().map(|method| method.name_span.end)));
        heads.sort();
        heads.dedup();
        let mut wrong = Vec::new();
        for (n, head) in heads.into_iter().enumerate() {
            let end = text[head..].find('\n').map_or(text.len(), |at| head + at);
            if !text[head..end].trim_end().ends_with('{') || end == text.len() {
                continue;
            }
            let start = text[..head].rfind('\n').map_or(0, |at| at + 1);
            let indent = &text[start..start + text[start..].len() - text[start..].trim_start().len()];
            let broken_line = format!("{indent}    {}\n", BREAKS[n % BREAKS.len()]);
            let broken = format!("{}{broken_line}{}", &text[..end + 1], &text[end + 1..]);
            tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (tree, told) = read(&broken);
            let line = line_of(&broken, end + 1);
            // A bracket not closed is found where the next line goes on without closing it.
            let next = broken[end + 1 + broken_line.len()..].lines().position(|text| !text.trim().is_empty() && !text.trim().starts_with("//")).map_or(line, |skipped| line + 1 + skipped);
            let lines = match broken_line.contains("((") {
                true => line..=next,
                false => line..=line,
            };
            if told.len() != 1 || !lines.contains(&line_of(&broken, told[0].span.start)) {
                let shown: Vec<String> = told.iter().map(|diag| format!("{}: {}", line_of(&broken, diag.span.start), diag.msg)).collect();
                wrong.push(format!("{name}, line {line} `{}`: told {shown:?}", broken_line.trim()));
                continue;
            }
            let after = declared(&tree);
            let lost: Vec<&String> = before.iter().filter(|declared| !after.contains(declared)).collect();
            if !lost.is_empty() {
                wrong.push(format!("{name}, line {line} `{}`: lost {lost:?}", broken_line.trim()));
            }
        }
        wrong
    });
    eprintln!("{} bodies broken in {:?}", tries.into_inner(), started.elapsed());
    assert!(wrong.is_empty(), "{} broken bodies wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// A file of 5 MB with a mistake in every tenth function, each of the four kinds in turn: read in
/// a time that grows with the file, every mistake told and every function kept.
#[test]
fn a_large_file_with_many_mistakes() {
    let mut text = String::new();
    let mut count = 0;
    let mut broken = 0;
    while text.len() < 5 << 20 {
        text.push_str(&format!("int f{count}(int a) {{\n    var b = a + {count}\n"));
        if count % 10 == 0 {
            text.push_str(&format!("    {}\n", BREAKS[broken % BREAKS.len()]));
            broken += 1;
        }
        text.push_str("    return b * 2\n}\n\n");
        count += 1;
    }
    let found = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn_scoped(scope, || {
                let begun = Instant::now();
                let found = read(&text);
                (found, begun.elapsed())
            })
            .unwrap()
            .join()
            .unwrap()
    });
    let ((tree, told), took) = found;
    eprintln!("{} bytes, {count} functions, {broken} broken: read in {took:?}", text.len());
    assert_eq!(told.len(), broken, "one mistake of each broken function");
    assert_eq!(tree.funcs.len(), count, "every function is kept");
    assert!(took < Duration::from_secs(60), "reading took {took:?}");
}

/// What a file being written tells: each mistake by its line and message, and the functions kept.
fn shape(text: &str, mistakes: &[(usize, &str)], funcs: &[&str]) {
    let (tree, told) = read(text);
    let shown: Vec<(usize, String)> = told.iter().map(|diag| (line_of(text, diag.span.start), diag.msg.clone())).collect();
    let wanted: Vec<(usize, String)> = mistakes.iter().map(|(line, msg)| (*line, msg.to_string())).collect();
    assert_eq!(shown, wanted, "in\n{text}");
    let names: Vec<&str> = tree.funcs.iter().map(|func| func.name.as_str()).collect();
    assert_eq!(names, funcs, "in\n{text}");
}

#[test]
fn a_bracket_not_closed() {
    let text = "void main() {\n    print((1)\n    print(2)\n    var x = 3\n    print(x)\n}\n\nint other() {\n    return 1\n}\n";
    shape(text, &[(3, "expected `)`, found `print`")], &["main", "other"]);
    let (tree, _) = read(text);
    assert_eq!(tree.funcs[0].body.len(), 3, "the lines after the one not closed are kept");
}

#[test]
fn a_brace_not_closed() {
    let text = "int first() {\n    if true {\n        print(1)\n    return 1\n}\n\nint second() {\n    return 2\n}\n";
    let (tree, told) = read(text);
    let shown: Vec<(usize, &str)> = told.iter().map(|diag| (line_of(text, diag.span.start), diag.msg.as_str())).collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let names: Vec<&str> = tree.funcs.iter().map(|func| func.name.as_str()).collect();
    assert_eq!(names, ["first", "second"]);
}

#[test]
fn a_head_not_closed() {
    shape("int first(int a {\n    return a\n}\n\nint second() {\n    return 2\n}\n", &[(1, "expected `)`, found `{`")], &["second"]);
}

#[test]
fn a_string_not_ended() {
    shape("int first() {\n    var s = \"open\n    return 1\n}\n\nint second() {\n    var t = \"also\n    return 2\n}\n", &[(2, "unterminated string"), (7, "unterminated string")], &["first", "second"]);
}

#[test]
fn a_raw_text_not_ended() {
    shape("int first() {\n    return 1\n}\n\nvoid main() {\n    var s = \"\"\"\n        text\n", &[(6, "unterminated raw text")], &["first", "main"]);
}

#[test]
fn a_struct_with_a_broken_method() {
    let text = "struct Point {\n    int x\n    int y\n\n    int sum() {\n        return x +\n    }\n\n    int twice() {\n        return x * 2\n    }\n    int z\n}\n\nint other() {\n    return 1\n}\n";
    let (tree, told) = read(text);
    assert_eq!(told.len(), 1, "{:?}", told.iter().map(|diag| &diag.msg).collect::<Vec<_>>());
    assert_eq!(line_of(text, told[0].span.start), 7);
    let point = &tree.structs[0];
    assert_eq!(point.fields.iter().map(|field| field.name.as_str()).collect::<Vec<_>>(), ["x", "y", "z"]);
    assert_eq!(point.methods.iter().map(|method| method.name.as_str()).collect::<Vec<_>>(), ["sum", "twice"]);
    assert_eq!(tree.funcs.iter().map(|func| func.name.as_str()).collect::<Vec<_>>(), ["other"]);
}

#[test]
fn each_method_tells_its_own() {
    let text = "struct Point {\n    int x\n\n    int one() {\n        return = 1\n    }\n\n    int two() {\n        return = 2\n    }\n}\n";
    let (_, told) = read(text);
    assert_eq!(told.iter().map(|diag| line_of(text, diag.span.start)).collect::<Vec<_>>(), [5, 9]);
}

#[test]
fn lines_that_are_not_code_at_the_top() {
    shape("int first() {\n    return 1\n}\n)))\n}\nint second() {\n    return 2\n}\n", &[(4, "expected a type name, found `)`")], &["first", "second"]);
}

#[test]
fn a_file_with_no_mistake_tells_nothing() {
    for path in cases().iter().take(40) {
        let text = std::fs::read_to_string(path).unwrap();
        let (_, told) = read(&text);
        assert!(told.is_empty() || sg::parser::parse(&text).is_err(), "{}", path.display());
    }
}
