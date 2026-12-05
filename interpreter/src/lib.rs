//! Interpreter for the language: parses, checks and runs source text.
//!
//! Written as a library; the language server will later reuse the same parsing and checking code.

pub mod ast;
pub mod calls;
pub mod cc;
pub mod complete;
pub mod check;
pub mod static_reads;
pub mod diag;
pub mod emit_c;
pub(crate) mod erase;
pub(crate) mod generic;
pub(crate) mod tuples;
pub mod exhaust;
pub mod header;
pub mod help;
pub mod index;
pub mod ffi;
pub mod freestanding;
pub mod interp;
pub mod input;
pub mod lexer;
pub mod link;
pub mod net;
pub mod parser;
pub mod plain;
pub mod quiet;
pub mod raw;
pub mod reading;
pub mod reach;
pub mod rename;
pub mod root;
pub mod shortest;
pub mod signature;
#[cfg(unix)]
pub mod signals;
#[cfg(windows)]
#[path = "sys/signals_windows.rs"]
pub mod signals;
pub mod names;
pub mod source;
pub mod project;
pub mod fetch;
pub(crate) mod git;
pub mod fmt;
pub mod folding;
pub mod inlay;
pub mod lens;
pub mod semantic;
pub mod sha256;
pub mod opening;
pub mod json;
pub mod lsp;
pub mod sums;
pub(crate) mod sys;
pub mod text;
pub mod types;
pub mod unicode;
pub mod unicode_tables;
pub mod unread;
pub mod unwritten;
pub mod waits;
pub mod watch;

use std::io::Write;

pub use diag::{Diag, Diags};
pub use interp::{Stop, World};
pub use source::{load, load_over, Sources};

/// The tree is walked recursively, so deep calls need stack: each thread of the interpreter has
/// this much, taken by the system a page at a time, and a call or a walk of a value that finds
/// too little of it left is a panic of the program (choices 1343 and 1823).
pub(crate) const STACK_BYTES: usize = 1 << 30;

/// Parses the files of the program into one tree. With `tests`, the test command: only the
/// `test` blocks of the files it was pointed at are kept, and of those only the ones `--only`
/// names, when it names one (choice 2554).
fn parse(sources: &Sources, tests: bool) -> Result<ast::Program, Diags> {
    let (prog, wrong) = parse_all(sources, tests);
    if !wrong.is_empty() {
        return Err(Diags(wrong));
    }
    Ok(finish(prog, sources)?)
}

/// Parses the files of the program into one tree, each read to its end whatever is wrong in
/// it: the tree of what could be read, and the mistakes of the syntax, the first of each
/// declaration and method (choices 2516-2520).
fn parse_all(sources: &Sources, tests: bool) -> (ast::Program, Vec<Diag>) {
    let files: Vec<parser::FileIn> = sources.files.iter().map(|file| (file.start, file.end, file.module.clone(), file.map.clone())).collect();
    let (mut prog, wrong) = parser::parse_all(&sources.text, &files);
    prog.tests.retain(|test| !tests || (sources.file_at(test.name_span.start).tested && sources.only_test.as_ref().is_none_or(|only| test.name == *only)));
    (prog, wrong)
}

/// What the program needs beside its files once they are read: the C files and the files
/// `embed` names, found beside them, and where the program is.
fn finish(mut prog: ast::Program, sources: &Sources) -> Result<ast::Program, Diag> {
    c_files(&mut prog, sources)?;
    unsafe_in_packages(sources)?;
    embeds(&mut prog, sources)?;
    prog.lib_dirs = sources.lib_dirs.clone();
    prog.home = sources.files.first().and_then(|file| std::path::Path::new(&file.path).parent()).and_then(|folder| std::path::absolute(if folder.as_os_str().is_empty() { std::path::Path::new(".") } else { folder }).ok());
    Ok(prog)
}

/// `unsafe` and `extern` in a package the program does not allow them (choice 1562): found in
/// the source of each file of a package the program reads, from a folder or from the cache, so
/// what the lock says is not trusted for it (choice 1578).
fn unsafe_in_packages(sources: &Sources) -> Result<(), Diag> {
    for file in &sources.files {
        let Some(package) = sources.packages.iter().find(|package| !file.map.prefix.is_empty() && package.name == file.map.prefix) else { continue };
        if package.allows_unsafe {
            continue;
        }
        let Some((span, word, _)) = fetch::unsafe_words(&sources.text, crate::diag::Span::new(file.start, file.end)).into_iter().next() else { continue };
        let last = package.address.rsplit('/').next().unwrap_or(&package.address);
        let name = if package.named { package.name.clone() } else if project::is_name(last) { last.to_string() } else { project::suggested(last) };
        let line = format!("require {name} {} {} unsafe", package.address, package.version);
        let hint = match package.named {
            true => format!("the program allows it by ending the package's `require` line in `unsafe`: `{line}`"),
            false => format!("the program uses it through another package, and allows it on a `require` line of its own that ends in `unsafe`: `{line}`"),
        };
        return Err(Diag::error(span, format!("`{word}` is in the package {}, and the program's `sg.project` does not allow it", package.address)).hint(hint));
    }
    Ok(())
}

/// Finds the C file each `extern "./native.c"` block names, beside the file of SG it is
/// written in, and keeps where it lies in every declaration of the block.
fn c_files(prog: &mut ast::Program, sources: &Sources) -> Result<(), Diag> {
    let mut found: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    let mut find = |foreign: &mut ast::Foreign| -> Result<(), Diag> {
        let Some(written) = &foreign.file else { return Ok(()) };
        if let Some(path) = found.get(&foreign.span.start) {
            foreign.path = Some(path.clone());
            return Ok(());
        }
        let file = sources.file_at(foreign.span.start);
        // A package brings SG and no C: `sg` compiles no C a package gives (choice 1560).
        if !file.map.prefix.is_empty() {
            return Err(Diag::error(foreign.span, format!("a package does not bring C of its own: `{written}` is in the package `{}`", file.map.prefix))
                .note("a package calls a C library the system has, as `extern \"z\"`; it is not given C to compile"));
        }
        let source = &file.path;
        let folder = std::path::Path::new(source).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let place = folder.join(&written[2..]);
        // On Windows without `\\?\`, which the C compiler does not take in an `#include`.
        let whole = match cfg!(windows) {
            true => std::path::absolute(&place),
            false => std::fs::canonicalize(&place),
        };
        let path = match whole {
            Ok(path) if path.is_file() => path,
            _ => {
                return Err(Diag::error(foreign.span, format!("there is no C file `{written}` beside this file"))
                    .note(format!("it is looked for at {}", place.display())))
            }
        };
        inside(&folder, &place, written, foreign.span)?;
        let path = path.to_string_lossy().into_owned();
        found.insert(foreign.span.start, path.clone());
        foreign.path = Some(path);
        Ok(())
    };
    for (_, foreign) in &mut prog.blocks {
        find(foreign)?;
    }
    for func in &mut prog.funcs {
        if let Some(foreign) = &mut func.foreign {
            find(foreign)?;
        }
    }
    for var in &mut prog.cvars {
        find(&mut var.foreign)?;
    }
    Ok(())
}

/// A file a program takes in (`embed`, `extern "./native.c"`) lies in the folder of the file
/// that names it or below it, also where a link leads: a module of someone else's does not read
/// a file of the machine that builds it (choice 1339).
fn inside(folder: &std::path::Path, place: &std::path::Path, written: &str, span: crate::diag::Span) -> Result<(), Diag> {
    let folder = if folder.as_os_str().is_empty() { std::path::Path::new(".") } else { folder };
    match (std::fs::canonicalize(folder), std::fs::canonicalize(place)) {
        (Ok(folder), Ok(found)) if found.starts_with(&folder) => Ok(()),
        (_, found) => {
            let leads = found.map(|found| format!("it leads to {}", sys_path(&found))).unwrap_or_else(|error| format!("where it leads cannot be found: {error}"));
            Err(Diag::error(span, format!("`{written}` lies outside the folder of this file")).note(leads).note("a file a program takes in lies in the folder of the file that names it or below it, also where a link leads"))
        }
    }
}

/// A path as the system writes it, without Windows' `\\?\`.
fn sys_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(text)
}

/// The most bytes a file of `embed` may have: a program carries them, and its C writes each.
pub const EMBED_LIMIT: u64 = 64 << 20;

/// The most bytes `embed` takes in one program, a file named twice counted once (choice 2606):
/// every check reads them, an editor's too, and a file of many bytes can come from a few
/// thousand in git.
pub const EMBED_TOTAL: u64 = 64 << 20;

/// Reads each file `embed("...")` names, beside the file of SG it is written in: once each, a
/// file named again, by any path or link, given the bytes read the first time.
fn embeds(prog: &mut ast::Program, sources: &Sources) -> Result<(), Diag> {
    let mut read: std::collections::HashMap<std::path::PathBuf, std::sync::Arc<[u8]>> = std::collections::HashMap::new();
    let mut total: u64 = 0;
    for embed in &mut prog.embeds {
        let source = &sources.file_at(embed.span.start).path;
        let folder = std::path::Path::new(source).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        // The path is written from the folder of the file it is in.
        let place = folder.join(&embed.written);
        let size = match std::fs::metadata(&place) {
            Ok(found) if found.is_file() => found.len(),
            _ => return Err(Diag::error(embed.span, format!("there is no file `{}` beside this file", embed.written)).note(format!("it is looked for at {}", place.display()))),
        };
        inside(&folder, &place, &embed.written, embed.span)?;
        if size > EMBED_LIMIT {
            return Err(Diag::error(embed.span, format!("`{}` has {size} bytes, and `embed` takes a file of at most 64 MB", embed.written))
                .note("the program carries the bytes, and so does the C it is compiled from"));
        }
        let canonical = std::fs::canonicalize(&place).unwrap_or_else(|_| place.clone());
        if let Some(bytes) = read.get(&canonical) {
            embed.bytes = Some(bytes.clone());
            continue;
        }
        let unread = |unread: crate::reading::Unread| Diag::error(embed.span, format!("`{}` cannot be read: {}", embed.written, unread.why()));
        let bytes: std::sync::Arc<[u8]> = crate::reading::read(&place, EMBED_LIMIT, None).map_err(unread)?.into();
        total += bytes.len() as u64;
        if total > EMBED_TOTAL {
            return Err(Diag::error(embed.span, format!("with `{}` the files of `embed` have more than 64 MB in all", embed.written))
                .note("a program takes at most 64 MB by `embed`, a file named twice counted once: every check of the program reads them"));
        }
        read.insert(canonical, bytes.clone());
        embed.bytes = Some(bytes);
    }
    Ok(())
}

/// Parses and checks the program. For a name that was not found, the modules no file names
/// are looked at too: if one of them has the name and it is `public`, the hint is the missing
/// `use` line.
fn check_all(sources: &Sources, tests: bool) -> Result<ast::Program, Diags> {
    let mut prog = parse(sources, tests)?;
    checked(&mut prog, sources, tests, true)?;
    Ok(prog)
}

/// Checks a program that is read, and gives what is wrong in it as it is told: every mistake
/// the checker found (choice 2477), each with the hint of the `use` line it lacks, or, with
/// `beside`, of the file of its folder that has the name.
fn checked(prog: &mut ast::Program, sources: &Sources, tests: bool, beside: bool) -> Result<(), Diags> {
    let Err(found) = check::check(prog, &sources.text, tests) else { return Ok(()) };
    Err(told(found, sources, beside))
}

/// What a check found, as it is told: each mistake with the hint of the `use` line it lacks,
/// or, with `beside`, of the file of its folder that has the name.
fn told(found: Diags, sources: &Sources, beside: bool) -> Diags {
    // The modules no file names, and the files beside the program's own, are read once, and
    // only if a mistake asks for them.
    let (unread, others) = (std::cell::OnceCell::new(), std::cell::OnceCell::new());
    let told = found.0.into_iter().map(|diag| match missing_use(sources, &diag, &unread) {
        Some(module) => with_use(sources, diag, &module),
        None => match beside.then(|| beside_in_folder(sources, &diag, &others)).flatten() {
            Some((file, folder)) => {
                let name = diag.msg.split('`').nth(1).unwrap_or_default().to_string();
                let mut diag = diag.hint(format!("`{name}` is in `{file}`; the files of a folder are one program: name the folder, `{folder}`, in place of the file"));
                diag.fix = None;
                diag
            }
            // The module was read (another file names it, or an editor reads every module of
            // the folder, choice 2481) and the checker gave the `use` line itself: the same fix.
            None => match diag.hint.as_deref().and_then(|hint| hint.strip_prefix("`use ")?.strip_suffix("` at the top of the file")).map(str::to_string) {
                Some(module) if diag.fix.is_none() => with_use(sources, diag, &module),
                _ => diag,
            },
        },
    });
    // Telling only the first mistake would be `.take(1)` here: every command and the editor
    // read what a check found through this one place.
    Diags(told.collect())
}

/// The names each file beside the program's own declares, in the order of the files, and the
/// folder they are in: read once for all the mistakes of a check.
type Beside = (String, Vec<(String, Vec<String>)>);

/// The file beside the program's own that declares the name not found, when a file of a folder
/// is given alone (choice 2242), and the folder.
fn beside_in_folder(sources: &Sources, diag: &Diag, others: &std::cell::OnceCell<Beside>) -> Option<(String, String)> {
    // A name the program uses, not a `main` it lacks.
    if !diag.msg.starts_with("there is no ") || !diag.msg.contains(" named `") || diag.msg.contains("module") {
        return None;
    }
    let name = diag.msg.split('`').nth(1)?;
    let file = sources.file_at(diag.span.start);
    if !file.module.is_empty() {
        return None;
    }
    let (folder, beside) = others.get_or_init(|| {
        let (folder, beside) = sources.beside();
        let declared = beside.into_iter().filter_map(|(path, text)| {
            let prog = parser::parse_files(&text, &[(0, text.len(), String::new(), file.map.clone())]).ok()?;
            let types = prog.structs.iter().map(|decl| &decl.name).chain(prog.enums.iter().map(|decl| &decl.name)).chain(prog.aliases.iter().map(|decl| &decl.name)).chain(prog.interfaces.iter().map(|decl| &decl.name));
            let values = prog.funcs.iter().map(|func| &func.name).chain(prog.consts.iter().map(|decl| &decl.name));
            Some((path, types.chain(values).map(|full| ast::short_name(full).to_string()).collect()))
        });
        (folder, declared.collect())
    });
    beside.iter().find(|(_, names)| names.iter().any(|declared| declared == name)).map(|(path, _)| (path.clone(), folder.clone()))
}

/// The hint of the missing `use` line, and its fix: the line put before the first line of the
/// file that is not a comment or blank (choice 1371).
fn with_use(sources: &Sources, diag: Diag, module: &str) -> Diag {
    let file = sources.file_at(diag.span.start);
    let text = &sources.text[file.start..file.end];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("//") {
            break;
        }
        at += line.len();
    }
    let place = diag::Span::new(file.start + at, file.start + at);
    diag.hint(format!("`use {module}` at the top of the file")).fix(place, format!("use {module}\n"))
}

/// The module that has the name a mistake did not find, among those no file of the program
/// names. `unread` keeps the `public` names of those modules, each with its module, once they
/// have been read for one mistake: the others of the same check ask the same folders.
fn missing_use(sources: &Sources, diag: &Diag, unread: &std::cell::OnceCell<Vec<(String, String)>>) -> Option<String> {
    if !diag.msg.starts_with("there is no ") || diag.msg.contains("module") {
        return None;
    }
    let name = diag.msg.split('`').nth(1)?;
    // The folders of the program are not modules a package can name.
    if !sources.file_at(diag.span.start).map.prefix.is_empty() {
        return None;
    }
    let public = unread.get_or_init(|| {
        let Some(all) = sources.with_every_module() else { return Vec::new() };
        let unread = &all.files[sources.files.len()..];
        // Each module is read apart, so that a folder whose files do not parse takes nothing from
        // the others.
        let mut public: Vec<(String, String)> = Vec::new();
        let mut names: Vec<&str> = unread.iter().map(|file| file.module.as_str()).collect();
        names.dedup();
        for module in names {
            let files: Vec<parser::FileIn> = unread.iter().filter(|file| file.module == module).map(|file| (file.start, file.end, file.module.clone(), file.map.clone())).collect();
            let Ok(prog) = parser::parse_files(&all.text, &files) else { continue };
            let types = prog.structs.iter().map(|decl| (&decl.name, decl.public)).chain(prog.enums.iter().map(|decl| (&decl.name, decl.public)));
            let funcs = prog.funcs.iter().map(|func| (&func.name, func.public));
            public.extend(types.chain(funcs).filter(|(_, public)| *public).map(|(full, _)| (ast::short_name(full).to_string(), ast::module_of(full).to_string())));
        }
        public
    });
    public.iter().filter(|(short, _)| short == name).map(|(_, module)| module).min().cloned()
}

/// Whether the standard error, a terminal, shows the colours `Log` gives its levels (choice
/// 1455): on Windows the console is asked to take the escape sequences.
pub fn colour_console() -> bool {
    sys::colour_console()
}

/// The line that tells the error `main` ended with, or the one a `try` in a test met, as
/// compiled code writes it: what the text holds that is not seen, or drives the terminal, by
/// its code; its lines stay, each after the first deeper in (choice 2649).
pub fn failed_line(text: &str) -> String {
    format!("error: {}\n", plain::message(text))
}

/// What the tool or a program tells on the standard error as it ends: a check's error, a panic,
/// `main`'s error, as compiled code tells them (1596). Nothing can be told when the standard
/// error cannot be written, so the code is the same; but a pipe whose reader is gone ends the
/// tool by `SIGPIPE` on Linux and macOS for a check's error (1604), and the program for `main`'s
/// error, as a line of `printError` does (1601), where a panic has left the signal out (1602).
pub fn tell_at_end(stop: &Stop, sources: &Sources) {
    let mut err = std::io::stderr().lock();
    let broken = |written: std::io::Result<()>| matches!(written, Err(error) if cfg!(unix) && error.kind() == std::io::ErrorKind::BrokenPipe);
    let into_a_pipe_no_one_reads = match stop {
        Stop::Diag(diag) => broken(err.write_all(diag.render_in(sources).as_bytes())) && diag.kind == diag::Kind::Error,
        Stop::Errors(found) => broken(err.write_all(found.render_in(sources).as_bytes())),
        Stop::Failed(text) => broken(err.write_all(failed_line(text).as_bytes())),
        Stop::OutputFailed(error) => {
            let _ = writeln!(err, "error: cannot write output: {error}");
            false
        }
        Stop::OutputClosed | Stop::TestsFailed | Stop::Exit(_) | Stop::Panicked => false,
    };
    drop(err);
    if into_a_pipe_no_one_reads {
        signals::end_by_closed_output();
    }
}

/// Parses, checks and runs a program that is one text. `print` output goes to `out`. The
/// `test` blocks are left out, as in a normal build.
pub fn run(src: &str, out: &mut (dyn Write + Send)) -> Result<(), Stop> {
    run_sources(&Sources::single(src, ""), out)
}

/// Parses, checks and runs the program, with no words on its command line, an empty input,
/// and the standard error of this process.
pub fn run_sources(sources: &Sources, out: &mut (dyn Write + Send)) -> Result<(), Stop> {
    let mut err = std::io::stderr();
    run_sources_in(sources, out, World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err })
}

/// Parses, checks and runs the program in the world it is given: its command line, its input
/// and its standard error.
pub fn run_sources_in(sources: &Sources, out: &mut (dyn Write + Send), world: World) -> Result<(), Stop> {
    on_large_stack(|| {
        let prog = check_all(sources, false)?;
        interp::run_program(&prog, sources, out, world)
    })
}

/// The test command for a program that is one text; `path` names it in the messages.
pub fn run_tests(src: &str, path: &str, out: &mut (dyn Write + Send)) -> Result<bool, Stop> {
    test_sources(&Sources::single(src, path), out)
}

/// The names of the tests the test command would run, in the order they are written, when the
/// program reads, before `Sources::only_test` keeps some of them; `None` when its syntax is
/// wrong, which the command then tells.
pub fn test_names(sources: &Sources) -> Option<Vec<String>> {
    let (prog, wrong) = parse_all(sources, true);
    wrong.is_empty().then(|| prog.tests.into_iter().map(|test| test.name).collect())
}

/// The test command: parses and checks the program with its `test` blocks and runs each of
/// them. The report goes to `out`. Gives `true` if no test failed.
pub fn test_sources(sources: &Sources, out: &mut (dyn Write + Send)) -> Result<bool, Stop> {
    on_large_stack(|| {
        let prog = check_all(sources, true)?;
        let mut err = std::io::stderr();
        let world = World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
        let (_, failed) = interp::run_tests(&prog, sources, out, world)?;
        Ok(failed == 0)
    })
}

/// Parses and checks the program, `test` blocks too, as an editor shows it (`sg lsp`): what is
/// wrong in it, or nothing.
pub fn check_sources(sources: &Sources) -> Result<(), Diags> {
    on_large_stack(|| check_all(sources, true).map(|_| ()))
}

/// Whether the checker takes the program, its `test` blocks too when `tests` is set, as the
/// back end checks it before it writes C: so a program the back end gives no C for is told
/// from one that is wrong.
pub fn is_checked(sources: &Sources, tests: bool) -> bool {
    on_large_stack(|| check_all(sources, tests).is_ok())
}

/// What a check found for an editor (`sg lsp`): what is wrong, in the order it is shown; when
/// nothing is, the `use` lines that bring no name (choice 2256), of the files whose tests were
/// checked; and what `then` made of the checked program, when its declarations were right.
pub struct Examined<T> {
    pub wrong: Vec<Diag>,
    pub unused_uses: Vec<diag::Span>,
    pub seen: Option<T>,
}

/// Parses and checks a program with its tests, as an editor shows it, and lets `then` look at
/// the checked tree and at what its declarations say while they are still there, on the thread
/// that has the stack for them. The commands do not come this way and pay nothing for it.
pub fn examine<T: Send>(sources: &Sources, then: impl FnOnce(&ast::Program, &check::Decls) -> T + Send) -> Examined<T> {
    examine_as(sources, true, then)
}

/// The same for a request that reads only what `then` saw, as the completion does of a program
/// with a hole where the name is being written: the mistakes are left as the checker gave them,
/// without the hints that read the other files of the folder and the modules no file names,
/// which a program with a hole would ask for at every request (choice 2645).
pub(crate) fn examine_names<T: Send>(sources: &Sources, then: impl FnOnce(&ast::Program, &check::Decls) -> T + Send) -> Examined<T> {
    examine_as(sources, false, then)
}

fn examine_as<T: Send>(sources: &Sources, hints: bool, then: impl FnOnce(&ast::Program, &check::Decls) -> T + Send) -> Examined<T> {
    let told = |found: Diags| if hints { told(found, sources, true).0 } else { found.0 };
    on_large_stack(|| {
        let (prog, wrong) = parse_all(sources, true);
        // With a mistake in the syntax, only those mistakes are told (choice 2520): what the
        // checker finds in what could be read may come of them. It still reads that tree, for
        // what the editor shows of the names.
        let syntax = !wrong.is_empty();
        let mut prog = match finish(prog, sources) {
            Ok(prog) => prog,
            Err(_) if syntax => return Examined { wrong, unused_uses: Vec::new(), seen: None },
            Err(finished) => return Examined { wrong: vec![finished], unused_uses: Vec::new(), seen: None },
        };
        match check::check_or_back(&mut prog, &sources.text, true, Some(check::Recorder::default()), then) {
            Ok((_, seen)) if syntax => Examined { wrong, unused_uses: Vec::new(), seen: Some(seen) },
            Ok((Ok(()), seen)) => Examined { wrong: Vec::new(), unused_uses: check::unused_uses(&prog).into_iter().filter(|span| sources.file_at(span.start).tested).collect(), seen: Some(seen) },
            Ok((Err(found), seen)) => Examined { wrong: told(found), unused_uses: Vec::new(), seen: Some(seen) },
            // A declaration is wrong: that one mistake is told (choice 2524), and what the editor
            // shows of the names comes from the program without it (choice 2523).
            Err(back) => {
                let (declared, then, noted) = *back;
                let seen = without_wrong(sources, declared.span.start, then, noted);
                let wrong = if syntax { wrong } else { told(declared.into()) };
                Examined { wrong, unused_uses: Vec::new(), seen }
            }
        }
    })
}

/// The check of a program whose declarations are wrong, made again without the declaration the
/// mistake is in, and then without the next one found wrong, until they are right (choice 2523):
/// what `then` makes of that check, which tells nothing. Each time the program is read again from
/// its text, as the checker changes the tree it reads. Nothing, when a mistake is in no
/// declaration (a program without `main`) or the same one is found again.
fn without_wrong<T, F: FnOnce(&ast::Program, &check::Decls) -> T>(sources: &Sources, mut at: usize, mut then: F, mut noted: Option<check::Recorder>) -> Option<T> {
    let mut gone: Vec<Unit> = Vec::new();
    // Where the language server asked what may be written (choice 2527), what the check noted in
    // the declaration found wrong that holds the place, a const's value or the default of a
    // parameter, is kept for the check without it: the names seen there, the
    // type in front of a dot.
    let hole = sources.text.find(check::HOLE);
    let mut carried = check::Recorder::default();
    loop {
        let (prog, _) = parse_all(sources, true);
        let mut prog = finish(prog, sources).ok()?;
        let unit = unit_at(&prog, at)?;
        if gone.contains(&unit) {
            return None;
        }
        let inside = |span: &diag::Span| unit.extent.start <= span.start && span.end <= unit.extent.end;
        if let Some(left) = noted.take().filter(|_| hole.is_some_and(|hole| inside(&diag::Span::new(hole, hole)))) {
            carried.refs.extend(left.refs.into_iter().filter(|(span, _)| inside(span)));
            carried.types.extend(left.types.into_iter().filter(|(span, _)| inside(span)));
            carried.locals.extend(left.locals.into_iter().filter(|(span, _, _)| inside(span)));
            if left.scope.is_some() {
                carried.scope = left.scope;
                carried.scope_globals = left.scope_globals;
            }
        }
        gone.push(unit);
        for unit in &gone {
            leave_out(&mut prog, *unit);
        }
        match check::check_or_back(&mut prog, &sources.text, true, Some(carried.clone()), then) {
            Ok((_, seen)) => return Some(seen),
            Err(wrong) => {
                let (wrong, back, left) = *wrong;
                at = wrong.span.start;
                then = back;
                noted = left;
            }
        }
    }
}

/// What is left out of a program whose declarations are wrong (choice 2523): a declaration, a
/// method, a field, a variant or what a type says it is after `:`, by where its name starts and where it is written in the whole;
/// or a `use` line (`key` is where it starts).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Unit {
    key: usize,
    extent: diag::Span,
    used: bool,
}

/// The smallest declaration, method, field, variant or name after `:` in the head of a type
/// written around `at`, or the `use` line there.
fn unit_at(prog: &ast::Program, at: usize) -> Option<Unit> {
    let around = |extent: &diag::Span| extent.start <= at && at < extent.end.max(extent.start + 1);
    if let Some((_, span)) = prog.files.iter().flat_map(|file| &file.uses).find(|(_, span)| around(span)) {
        return Some(Unit { key: span.start, extent: *span, used: true });
    }
    // A `const assert` has no place in the outline, nor a const of a block: one found wrong is
    // left out without the function it is written in. The const the parser made
    // for a default value goes with its parameter's function or its field.
    let defaults: std::collections::HashSet<&str> = prog
        .funcs
        .iter()
        .chain(prog.structs.iter().flat_map(|decl| &decl.methods))
        .chain(prog.enums.iter().flat_map(|decl| &decl.methods))
        .flat_map(|func| func.params.iter().map(|param| &param.default))
        .chain(prog.structs.iter().flat_map(|decl| decl.fields.iter().map(|field| &field.default)))
        .filter_map(|default| match default {
            Some(ast::FieldDefault::Const(full)) => Some(full.as_str()),
            _ => None,
        })
        .collect();
    let asserts = prog.consts.iter().filter(|decl| !defaults.contains(decl.name.as_str()) && (decl.local.is_some() || !prog.extents.contains_key(&decl.name_span.start))).map(|decl| (decl.name_span.start, decl.name_span.to(decl.init.span)));
    // A name after `:` in the head of a type: what the type says it is.
    let said = prog.structs.iter().flat_map(|decl| &decl.interfaces).chain(prog.enums.iter().flat_map(|decl| &decl.interfaces)).chain(prog.interfaces.iter().flat_map(|decl| &decl.over)).map(|(_, span)| (span.start, *span));
    let (key, extent) = prog.extents.iter().map(|(key, extent)| (*key, *extent)).chain(asserts).chain(said).filter(|(_, extent)| around(extent)).min_by_key(|(key, extent)| (extent.end - extent.start, *key))?;
    Some(Unit { key, extent, used: false })
}

/// Takes a unit out of the program, with the consts and statics of the blocks written in it. A
/// method the language calls by its name goes with what its type says it is that asks for it, so
/// that the type stays.
fn leave_out(prog: &mut ast::Program, unit: Unit) {
    if unit.used {
        for file in prog.files.iter_mut() {
            file.uses.retain(|(_, span)| *span != unit.extent);
        }
        return;
    }
    let key = unit.key;
    let kept = |span: &diag::Span| span.start != key;
    let outside = |span: &diag::Span| !(unit.extent.start <= span.start && span.start < unit.extent.end);
    prog.funcs.retain(|func| kept(&func.name_span));
    prog.structs.retain(|decl| kept(&decl.name_span));
    let said = |methods: &[ast::Func]| methods.iter().find(|method| !kept(&method.name_span)).and_then(|method| calls::asking(&method.name));
    for decl in prog.structs.iter_mut() {
        if let Some(interface) = said(&decl.methods) {
            decl.interfaces.retain(|(name, _)| name != interface);
        }
        decl.interfaces.retain(|(_, span)| kept(span));
        decl.methods.retain(|method| kept(&method.name_span));
        // A gap of the layout is counted by the fields before it.
        if let Some(at) = decl.fields.iter().position(|field| !kept(&field.span)) {
            decl.fields.remove(at);
            for gap in decl.layout.gaps.iter_mut().filter(|gap| gap.before > at) {
                gap.before -= 1;
            }
        }
    }
    prog.enums.retain(|decl| kept(&decl.name_span));
    for decl in prog.enums.iter_mut() {
        if let Some(interface) = said(&decl.methods) {
            decl.interfaces.retain(|(name, _)| name != interface);
        }
        decl.interfaces.retain(|(_, span)| kept(span));
        decl.methods.retain(|method| kept(&method.name_span));
        decl.variants.retain(|variant| kept(&variant.span));
    }
    prog.consts.retain(|decl| kept(&decl.name_span) && (decl.local.is_none() || outside(&decl.name_span)));
    // A flag of a `flags enum` that is left out is no longer seen by the flags below it, and one
    // with nothing written is the bit after the flags still above it.
    let live: std::collections::HashSet<String> = prog.consts.iter().map(|decl| decl.name.clone()).collect();
    // A const left out is seen by no other.
    for decl in prog.consts.iter_mut() {
        decl.visible.retain(|(_, seen)| live.contains(seen));
    }
    let flags: Vec<Vec<(String, String)>> = prog.enums.iter().filter(|decl| decl.flags.is_some()).map(|decl| decl.variants.iter().filter_map(|variant| Some((variant.name.clone(), variant.number.clone()?))).collect()).collect();
    for of_enum in &flags {
        for (at, (_, full)) in of_enum.iter().enumerate() {
            let Some(decl) = prog.consts.iter_mut().find(|decl| decl.name == *full) else { continue };
            if matches!(&decl.init.kind, ast::ExprKind::Method { name, .. } if name == check::NEXT_FLAG) {
                decl.init = parser::next_flag(of_enum[..at].iter().map(|(name, _)| name.as_str()), decl.name_span);
            }
        }
    }
    prog.statics.retain(|decl| kept(&decl.name_span) && (decl.local.is_none() || outside(&decl.name_span)));
    prog.aliases.retain(|decl| kept(&decl.name_span));
    prog.interfaces.retain(|decl| kept(&decl.name_span));
    for decl in prog.interfaces.iter_mut() {
        decl.over.retain(|(_, span)| kept(span));
        decl.methods.retain(|method| kept(&method.name_span));
    }
    prog.cvars.retain(|decl| kept(&decl.name_span));
}

/// Checks a program with its tests, as `check_sources` does, and gives the `use` lines that
/// brought no name (choice 2256). Only of the files whose tests were checked: a `use` a test
/// alone needs is used, and the tests of a module read only because the program names it are
/// left out (`load` without `every_module`).
pub fn unused_uses(sources: &Sources) -> Result<Vec<diag::Span>, Diags> {
    let spans = on_large_stack(|| check_all(sources, true).map(|prog| check::unused_uses(&prog)))?;
    Ok(spans.into_iter().filter(|span| sources.file_at(span.start).tested).collect())
}

/// The back end for a program that is one text. `path` names the source file in the panic
/// messages of the compiled program.
pub fn emit_c(src: &str, path: &str, checked: bool) -> Result<String, Diags> {
    emit_c_sources(&Sources::single(src, path), checked)
}

/// The back end: parses and checks the program and writes it as C. `checked`: a debug build,
/// where integer overflow panics; a release build wraps.
pub fn emit_c_sources(sources: &Sources, checked: bool) -> Result<String, Diags> {
    on_large_stack(|| {
        let mut prog = check_all(sources, false)?;
        Ok(emit_c::emit(&mut prog, sources, checked, false)?)
    })
}

/// The back end for a library C calls (`sg build --library` or `--shared`): the C of the
/// library, which has no `main`, and its header, named `name`; `links` are the libraries a
/// program adds when it links the static one.
pub fn emit_c_library(sources: &Sources, checked: bool, name: &str) -> Result<(String, String), Diags> {
    on_large_stack(|| {
        let mut prog = parse(sources, false)?;
        prog.library = true;
        self::checked(&mut prog, sources, false, false)?;
        let code = emit_c::emit(&mut prog, sources, checked, false)?;
        let links = emit_c::link_flags(&code);
        Ok((code, header::header(&prog, name, &links)))
    })
}

/// The back end for a program built without an operating system (`sg build --freestanding`):
/// its C has no `main` and includes only the headers C promises there; the code that starts
/// the machine calls its `export` functions.
pub fn emit_c_freestanding(sources: &Sources, checked: bool) -> Result<String, Diags> {
    emit_c_freestanding_for(sources, checked, false)
}

/// The same, for the machine Clang's `--target` names when `other_machine` is set.
pub fn emit_c_freestanding_for(sources: &Sources, checked: bool, other_machine: bool) -> Result<String, Diags> {
    on_large_stack(|| {
        let mut prog = parse(sources, false)?;
        prog.freestanding = true;
        prog.other_machine = other_machine;
        self::checked(&mut prog, sources, false, false)?;
        Ok(emit_c::emit(&mut prog, sources, checked, false)?)
    })
}

/// The back end for the test command: the program that runs the `test` blocks, each in a
/// process of its own, and reports them as the interpreter does.
pub fn emit_c_tests(sources: &Sources, checked: bool) -> Result<String, Diags> {
    on_large_stack(|| {
        let mut prog = check_all(sources, true)?;
        Ok(emit_c::emit(&mut prog, sources, checked, true)?)
    })
}

/// Once the C compiler could not link the program: the library it did not find, said at the
/// `extern` block that names it. `None` if each one is there.
pub fn missing_library(sources: &Sources, tests: bool, library: bool) -> Option<Diag> {
    on_large_stack(|| {
        let mut prog = parse(sources, tests).ok()?;
        prog.library = library;
        check::check(&mut prog, &sources.text, tests).ok()?;
        // What compiled code leaves out links nothing (see `reach`).
        prog.left_out = reach::left_out(&prog, tests);
        let used = ffi::used(&prog, tests);
        let (blocks, _) = ffi::links(&prog, &used);
        link::missing(&prog, &blocks)
    })
}

pub(crate) fn on_large_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, || {
                crate::interp::mark_stack(STACK_BYTES);
                work()
            })
            .expect("could not start the interpreter thread")
            .join()
            .expect("the interpreter stopped unexpectedly")
    })
}
