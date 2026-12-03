use std::io::Write;
use std::process::ExitCode;

use std::path::{Path, PathBuf};

use sg::Stop;

/// A line of the tool's own on the standard error: a check's error, what it could not do. What
/// it holds of a name or a path is written plain (`plain::message`): nothing of it drives the
/// terminal, and a line after the first stands in. A pipe whose reader is gone ends the tool by
/// `SIGPIPE` on Linux and macOS, as its output does (1330, 1604); any other failure loses the
/// line, and the tool ends with the code it would have, 1 or 2.
macro_rules! tell {
    ($($arg:tt)*) => {
        told(writeln!(std::io::stderr(), "{}", sg::plain::message(&format!($($arg)*))))
    };
}

/// A text that is written already as it is to be read: the mistakes of a check as they are
/// rendered, the usage.
fn tell_whole(text: &str) {
    told(std::io::stderr().write_all(text.as_bytes()));
}

fn told(written: std::io::Result<()>) {
    if let Err(error) = written {
        if error.kind() == std::io::ErrorKind::BrokenPipe {
            sg::signals::end_by_closed_output();
        }
    }
}

/// Takes the folders `-L` names out of the words (`-L folder` or `-Lfolder`), each checked and
/// made absolute. `None` after the error is written.
fn take_folders(words_left: &mut Vec<String>) -> Option<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    let mut rest = Vec::new();
    let mut words = std::mem::take(words_left).into_iter();
    while let Some(word) = words.next() {
        let written = match word.strip_prefix("-L") {
            Some("") => match words.next() {
                Some(folder) => folder,
                None => {
                    tell!("error: -L names a folder: `-L folder`");
                    return None;
                }
            },
            Some(folder) => folder.to_string(),
            None => {
                rest.push(word);
                continue;
            }
        };
        match sg::link::folder(&written) {
            Ok(dir) => dirs.push(dir),
            Err(error) => {
                tell!("error: {error}");
                return None;
            }
        }
    }
    *words_left = rest;
    Some(dirs)
}

/// What `sg build` makes: a program, the program that runs the tests, a library C calls,
/// static (`.a`, `.lib` on Windows) or shared (`.so`, `.dylib` on macOS, `.dll` with its
/// `.dll.lib` on Windows), or the object of a program that runs
/// without an operating system (`.o`), which the code that starts the machine is linked with.
#[derive(Clone, Copy, PartialEq)]
enum Made {
    Program,
    Tests,
    Static,
    Shared,
    Freestanding,
}

/// How the C is compiled: a program without an operating system for the machine `target` names
/// (Clang's `--target`); every build with `flags`, the ones after `--`, given to the C compiler
/// after sg's own, so that the last one written wins (choices 1935 and 1936).
#[derive(Default)]
struct Machine {
    target: Option<String>,
    flags: Vec<String>,
}

/// Writes the program as C. Without `out` the C goes to the output; with it, the C compiler
/// turns it into a program of that name. `release`: integer overflow wraps and the C compiler
/// optimises; otherwise a debug build, which checks. `made` with `Made::Tests`: the program that
/// runs the `test` blocks instead of `main`; with a folder, those of every module in it.
fn build(path: &str, out: Option<String>, release: bool, made: Made, machine: &Machine, dirs: &[PathBuf], only: Option<String>) -> ExitCode {
    let mut sources = match sg::load(&os_path(path), made == Made::Tests) {
        Ok(sources) => sources,
        Err(error) => {
            tell!("error: {error}");
            return ExitCode::from(2);
        }
    };
    sources.lib_dirs = dirs.to_vec();
    if let Some(name) = only {
        if !keeps_test(&mut sources, name) {
            return ExitCode::from(2);
        }
    }
    let name = library_name(path);
    let emitted = match made {
        Made::Tests => sg::emit_c_tests(&sources, !release).map(|code| (code, None)),
        Made::Program => sg::emit_c_sources(&sources, !release).map(|code| (code, None)),
        Made::Freestanding => sg::emit_c_freestanding_for(&sources, !release, machine.target.is_some()).map(|code| (code, None)),
        Made::Static | Made::Shared => sg::emit_c_library(&sources, !release, &name).map(|(code, header)| (code, Some(header))),
    };
    let (code, header) = match emitted {
        Ok(code) => code,
        Err(mut found) => {
            // `sg emit-c` prints the C of a library or an object, which `sg build` builds: its hint
            // names its own command (choice 2240).
            if out.is_none() {
                for hint in found.0.iter_mut().filter_map(|diag| diag.hint.as_mut()) {
                    for made in ["--library`, or `--shared", "--freestanding"] {
                        *hint = hint.replace(&format!("is built with `sg build <folder> {made}`"), &format!("is printed with `sg emit-c <folder> {}`", made.split('`').next().unwrap_or(made)));
                    }
                }
            }
            tell_whole(&found.render_in(&sources));
            return ExitCode::FAILURE;
        }
    };
    let Some(out) = out else { return say(&code) };
    // A `vector` lives in the registers of SIMD, which some flags of C take away (choice 2417).
    if let (Some(site), Some(flag)) = (sg::emit_c::vector_site(&code), sg::cc::no_simd_flag(&machine.flags)) {
        tell!("error: {flag} in the C flags: the program holds a `vector` ({site}), which lives in the registers of SIMD that the flag takes away");
        return ExitCode::FAILURE;
    }
    let work = match sg::cc::Work::new() {
        Ok(work) => work,
        Err(error) => {
            tell!("error: cannot make a folder for the build in the temporary folder: {error}");
            return ExitCode::FAILURE;
        }
    };
    let c_file = work.path().join(format!("{name}.c"));
    // The libraries the `extern` blocks of the program name.
    let libs = sg::emit_c::link_flags(&code);
    // The C files of the program's own `extern "./x.c"` blocks, which the C takes in.
    let code_files = included_files(&code);
    // A program with a `TaskGroup` is compiled to unwind a panic (`emit_c::unwinds`).
    let unwinds = sg::emit_c::unwinds_in(&code);
    if let Err(error) = std::fs::write(&c_file, code) {
        tell!("error: cannot write {}: {error}", c_file.display());
        return ExitCode::FAILURE;
    }
    let level = if release { "-O2" } else { "-O0" };
    // No fused multiply-add: a fractional result is the same as in the interpreter. `-lm`
    // for the math functions (`sqrt`, `fmod`), `-pthread` for the threads of tasks.
    // A machine named by its target is compiled for by Clang, which knows them all: the one `CC`
    // names, as C's builds have it, or the first `clang` of the path.
    // On Windows the compiler is Clang anyway.
    let compiler = match machine.target {
        Some(_) if !cfg!(windows) => std::env::var("CC").ok().filter(|cc| !cc.is_empty()).unwrap_or_else(|| "clang".to_string()),
        _ => match sg::cc::compiler() {
            Ok(compiler) => compiler,
            Err(error) => {
                tell!("error: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let mut cc = std::process::Command::new(&compiler);
    cc.args(["-std=c11", level, "-ffp-contract=off"]);
    // A vector of 32 or 64 bytes given by value where AVX is not on goes through memory, as C
    // passes it there; GCC says at each such function that AVX would pass it otherwise. Every
    // part of the program is built with the same flags, so that is told nowhere (choice 2420).
    cc.arg("-Wno-psabi");
    if made != Made::Freestanding {
        cc.args(sg::cc::compile_flags(!release, unwinds));
    }
    if !release {
        cc.args(sg::cc::debug_flags(&compiler));
    }
    let system = match made {
        Made::Program | Made::Tests | Made::Shared => match sg::cc::link_flags(work.path()) {
            Ok(flags) => flags,
            Err(error) => {
                tell!("error: cannot write the manifest of the program: {error}");
                return ExitCode::FAILURE;
            }
        },
        Made::Static | Made::Freestanding => Vec::new(),
    };
    let out = match made {
        Made::Program | Made::Tests => sg::cc::program_file(&out),
        _ => out,
    };
    // A library is code that may be placed anywhere, so that the static one goes into a
    // program that is (PIE) and into a shared library too.
    let object = work.path().join(format!("{name}.o"));
    match made {
        Made::Program | Made::Tests => {
            cc.arg("-o").arg(os_path(&out)).arg(&c_file).args(sg::link::folder_flags(dirs, true)).args(&libs).args(&system);
        }
        // Code that may be placed anywhere is all Windows has.
        Made::Static => {
            if !cfg!(windows) {
                cc.arg("-fPIC");
            }
            cc.args(["-c", "-o"]).arg(&object).arg(&c_file);
        }
        // Without an operating system: only the headers C promises there, nothing of C's library
        // assumed, and no guard of the stack, which would call into it. Each function and each
        // variable in a section of its own, as Rust has them, so that a link with
        // `--gc-sections` leaves out what nothing calls.
        Made::Freestanding => {
            cc.args(["-ffreestanding", "-fno-stack-protector", "-ffunction-sections", "-fdata-sections", "-c"]);
            if let Some(target) = &machine.target {
                cc.arg(format!("--target={target}"));
            }
            cc.arg("-o").arg(os_path(&out)).arg(&c_file);
        }
        // What goes to the linker with a name in it is given whole with `-Xlinker`: after
        // `-Wl,` a comma in a name would be read as the start of another option (choice 1339).
        // Only the `export` functions are seen from outside. A shared library is never
        // unloaded: the threads of its tasks would run on in code that is gone (Linux keeps it
        // with `nodelete`; macOS does not unload a library with variables of its threads).
        // On Windows only what is exported from the DLL is seen anyway, and its import library is
        // `x.dll.lib`, beside it (Rust's name: `x.lib` is the static one).
        Made::Shared if cfg!(windows) => {
            cc.args(["-shared", "-o"]).arg(os_path(&out)).arg(&c_file).args(sg::link::folder_flags(dirs, true)).args(&libs).args(&system);
            cc.args(["-Xlinker".to_string(), format!("/IMPLIB:{out}.lib")]);
        }
        Made::Shared => {
            cc.args(["-fPIC", "-shared", "-fvisibility=hidden", "-o"]).arg(os_path(&out)).arg(&c_file).args(sg::link::folder_flags(dirs, true)).args(&libs).args(&system);
            if cfg!(target_os = "macos") {
                let file = os_path(&out).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                cc.args(["-Xlinker", "-install_name", "-Xlinker"]).arg(format!("@rpath/{file}"));
            } else {
                cc.arg("-Wl,-z,nodelete");
            }
        }
    }
    // The flags after `--` last, whatever was made.
    cc.args(&machine.flags);
    // What the C compiler writes to the standard error is caught, to tell whose mistake it found
    // (choice 2230), and written on as it is. A file the C compiler should write is looked at
    // afterwards: one that ends with 0 and writes nothing has built nothing.
    let written = match made {
        Made::Static => object.clone(),
        _ => os_path(&out),
    };
    let before = std::fs::metadata(&written).and_then(|meta| meta.modified()).ok();
    cc.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::inherit()).stderr(std::process::Stdio::piped());
    let ran = cc.output();
    let said = match &ran {
        Ok(output) => {
            told(std::io::stderr().write_all(&output.stderr));
            String::from_utf8_lossy(&output.stderr).into_owned()
        }
        Err(_) => String::new(),
    };
    let status = ran.map(|output| output.status);
    let fresh = std::fs::metadata(&written).and_then(|meta| meta.modified()).is_ok_and(|after| before != Some(after));
    let cc_named = std::env::var("CC").is_ok_and(|cc| !cc.is_empty());
    let what_cc = || match cc_named {
        true => format!("is `{compiler}` a C compiler? `CC` names it"),
        false => format!("is `{compiler}` a C compiler?"),
    };
    if matches!(&status, Ok(status) if status.success()) && !fresh {
        tell!("error: the C compiler `{compiler}` ended without writing {}; {}", written.display(), what_cc());
        return ExitCode::FAILURE;
    }
    let status = match (made, status) {
        // The static library is the object alone, in an archive made new.
        (Made::Static, Ok(status)) if status.success() => {
            let _ = std::fs::remove_file(&out);
            let archiver = if cfg!(windows) { "llvm-lib" } else { "ar" };
            let archived = sg::cc::archive(&os_path(&out), &object).status();
            match archived {
                Ok(archived) if archived.success() => Ok(archived),
                Ok(_) => {
                    tell!("error: `{archiver}` could not make {out}");
                    return ExitCode::FAILURE;
                }
                Err(error) => {
                    tell!("error: cannot run `{archiver}`: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        (_, status) => status,
    };
    // The libraries as a program that links this one gives them: the folders of `-L` first.
    // Each word as a shell reads it back, since a name may hold anything a file's name may (choice 2605).
    let with_folders: Vec<String> = dirs.iter().map(|dir| format!("-L{}", dir.display())).chain(libs.iter().cloned()).map(|word| sg::cc::shell_word(&word)).collect();
    let quoted = sg::cc::shell_word(&out);
    match status {
        Ok(status) if status.success() && made == Made::Freestanding => {
            let links = match libs.is_empty() {
                true => String::new(),
                false => format!(", with {}", with_folders.join(" ")),
            };
            say(&sg::plain::message(&format!("built {out} for a machine without an operating system; link it with the code that starts the machine{links}; it takes nothing of C's library, and of the C compiler's own only what that compiler calls on its own (GCC's atomics on 64-bit Arm, `-lgcc`)\n")))
        }
        Ok(status) if status.success() => {
            // Windows has no `rpath`: the DLLs of the libraries of `-L` go beside the program.
            if cfg!(windows) && matches!(made, Made::Program | Made::Tests | Made::Shared) {
                for line in sg::link::copy_dlls(&libs, dirs, &os_path(&out)) {
                    tell!("{line}");
                }
            }
            let Some(header) = header else { return ExitCode::SUCCESS };
            let header_path = os_path(&out).with_file_name(format!("{name}.h"));
            // A link put at its name since the check is replaced, not written through (choice 2605).
            if let Err(error) = sg::cc::write_new(&header_path, header.as_bytes()) {
                tell!("error: cannot write {}: {error}", header_path.display());
                return ExitCode::FAILURE;
            }
            let linked = match made {
                // On Windows the libraries of the system are named inside the library itself.
                Made::Static if cfg!(windows) => with_folders.iter().fold(quoted.clone(), |line, flag| format!("{line} {flag}")),
                Made::Static => with_folders.iter().cloned().chain(["-lm".to_string(), "-pthread".to_string()]).fold(quoted.clone(), |line, flag| format!("{line} {flag}")),
                Made::Shared if cfg!(windows) => sg::cc::shell_word(&format!("{out}.lib")),
                // `-l` is made of the name `-o` gave (choice 2231): `-lscore` finds `libscore.so`
                // (`.dylib` on macOS), and nothing else, so another name is linked by its path.
                _ => match shared_link_name(&out) {
                    Some(linked_name) => {
                        let dir = os_path(&out).parent().map(|dir| dir.display().to_string()).filter(|dir| !dir.is_empty()).unwrap_or_else(|| ".".to_string());
                        format!("{} {}", sg::cc::shell_word(&format!("-L{dir}")), sg::cc::shell_word(&format!("-l{linked_name}")))
                    }
                    None => quoted.clone(),
                },
            };
            match made {
                // A program finds a DLL in its own folder or in the system's.
                Made::Shared if cfg!(windows) => say(&sg::plain::message(&format!("built {out}, {out}.lib and {}; a program links it with `{linked}`, and finds {out} beside itself\n", header_path.display()))),
                Made::Shared if shared_link_name(&out).is_none() => {
                    let ending = if cfg!(target_os = "macos") { "dylib" } else { "so" };
                    say(&sg::plain::message(&format!("built {out} and {}; a program links it with `{linked}`, its path, since `-l` finds only a name like `libname.{ending}`\n", header_path.display())))
                }
                _ => say(&sg::plain::message(&format!("built {out} and {}; a program links it with `{linked}`\n", header_path.display()))),
            }
        }
        // A C file of the program's own that the C compiler refused (choice 2230): the mistake is
        // in that file, and its first errors are said again under the line that says so, since
        // what the compiler wrote may be long.
        Ok(_) if program_c_error(&code_files, &said, work.path()).is_some() => {
            let (file, errors) = program_c_error(&code_files, &said, work.path()).expect("matched");
            tell!("error: the C compiler did not accept {file}, a file of C of the program; the mistake is in that file");
            for line in errors {
                tell!("  {line}");
            }
            ExitCode::FAILURE
        }
        // A compiler that names no error, as `false` does, has not been shown the C sg writes.
        Ok(status) if !said.to_ascii_lowercase().contains("error") => {
            let ended = match status.code() {
                Some(code) => format!("ended with {code}"),
                None => "was stopped".to_string(),
            };
            tell!("error: the C compiler `{compiler}` {ended} and named no error; {}", what_cc());
            ExitCode::FAILURE
        }
        Ok(_) if !libs.is_empty() => {
            if let Some(diag) = sg::missing_library(&sources, made == Made::Tests, matches!(made, Made::Static | Made::Shared)) {
                tell_whole(&diag.render_in(&sources));
                return ExitCode::FAILURE;
            }
            tell!("error: the C compiler could not build the program; is every library it links ({}) installed where the C compiler looks?", libs.join(" "));
            ExitCode::FAILURE
        }
        Ok(_) if machine.target.is_some() => {
            let target = machine.target.as_deref().unwrap_or_default();
            tell!("error: `{compiler}` did not build the program for `{target}`; if it does not know that machine (Apple's Clang knows only its own), `CC` names a Clang that does");
            ExitCode::FAILURE
        }
        Ok(_) if !machine.flags.is_empty() => {
            tell!("error: the C compiler did not build the program with the C flags given after `--`: {}", machine.flags.join(" "));
            ExitCode::FAILURE
        }
        Ok(_) => {
            tell!("error: the C compiler did not accept the C that sg wrote for the program; this is a mistake in sg");
            tell!("  note: please report it, with the program and what the C compiler wrote above");
            ExitCode::FAILURE
        }
        Err(error) => {
            tell!("error: cannot run the C compiler `{compiler}`: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The name `-l` finds a shared library by, from the file `-o` gave it: `score` for
/// `out/libscore.so` (`libscore.dylib` on macOS). `None` for a name `-l` cannot find, which a
/// program links by its path.
fn shared_link_name(out: &str) -> Option<String> {
    let ending = if cfg!(target_os = "macos") { ".dylib" } else { ".so" };
    let file = os_path(out).file_name()?.to_str()?.to_string();
    let name = file.strip_prefix("lib")?.strip_suffix(ending)?;
    (!name.is_empty()).then(|| name.to_string())
}

/// The C files the C that sg wrote takes in: the program's own, from its `extern "./x.c"` blocks
/// (`#include "/abs/x.c"`, the only `#include` with quotes sg writes).
fn included_files(code: &str) -> Vec<PathBuf> {
    code.lines()
        .filter_map(|line| line.strip_prefix("#include \"")?.strip_suffix('"').map(|quoted| quoted.replace("\\\"", "\"").replace("\\\\", "\\")))
        .map(PathBuf::from)
        .collect()
}

/// The first error the C compiler found, when it is in C of the program's own (choice 2230): in one
/// of its C files, or in a file of C beside one of them (a header it includes), never in the C sg
/// wrote, in the temporary folder, or at a line of SG the C names. Gives the file as it is shown, and
/// the first three lines of the compiler's that say `error:`. A line reads `file:line:col: error: ...`
/// (Clang and GCC; `fatal error:` for a header that is not there).
fn program_c_error(files: &[PathBuf], said: &str, work: &Path) -> Option<(String, Vec<String>)> {
    if files.is_empty() {
        return None;
    }
    let errors: Vec<&str> = said.lines().filter(|line| line.contains(": error: ") || line.contains(": fatal error: ")).collect();
    let first = errors.first()?;
    let place = first.split(": error: ").next().filter(|place| place.len() < first.len()).unwrap_or_else(|| first.split(": fatal error: ").next().unwrap_or_default());
    // The column and the line come off the end; a drive letter of Windows stays.
    let mut file = place;
    for _ in 0..2 {
        if let Some((before, number)) = file.rsplit_once(':') {
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                file = before;
            }
        }
    }
    let path = Path::new(file);
    let canonical = path.canonicalize().ok()?;
    let in_work = work.canonicalize().is_ok_and(|work| canonical.starts_with(work));
    let of_sg = canonical.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sg"));
    let beside = files.iter().filter_map(|own| own.canonicalize().ok()).any(|own| own == canonical || own.parent().is_some_and(|dir| canonical.parent() == Some(dir)));
    if in_work || of_sg || !beside {
        return None;
    }
    let here = std::env::current_dir().ok().and_then(|dir| dir.canonicalize().ok());
    let shown = here.and_then(|here| canonical.strip_prefix(&here).ok().map(|rest| rest.display().to_string())).unwrap_or_else(|| file.to_string());
    let lines = errors.iter().take(3).map(|line| line.replacen(file, &shown, 1)).collect();
    Some((shown, lines))
}

/// What the tool itself writes to the output: the C of `emit-c`, the line `built ...`. An output
/// closed before the end ends the tool quietly, as it ends a program (choice 1399).
fn say(text: &str) -> ExitCode {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {
            sg::signals::end_by_closed_output();
            ExitCode::SUCCESS
        }
        Err(error) => {
            tell!("error: cannot write output: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A path sg was given, as the system writes it (choice 1956).
fn os_path(path: &str) -> PathBuf {
    PathBuf::from(sg::names::os_of(path))
}

/// The name of a library: that of its folder, or of its file without `.sg`.
fn library_name(path: &str) -> String {
    sg::source::program_name(&os_path(path))
}

/// `sg test --only name` (choice 2554): the test command keeps the tests of that name, in
/// every module it runs the tests of. When the program has none, that is said with the names it
/// has, and nothing runs: `false`. A program whose syntax is wrong is checked as before, which
/// tells it.
fn keeps_test(sources: &mut sg::Sources, name: String) -> bool {
    if let Some(names) = sg::test_names(sources) {
        if !names.contains(&name) {
            tell!("error: no test is named `{name}`");
            match names.as_slice() {
                [] => tell!("  the program has no test"),
                _ => {
                    let shown: Vec<String> = names.iter().take(10).map(|name| format!("`{name}`")).collect();
                    let more = if names.len() > 10 { format!(" and {} more", names.len() - 10) } else { String::new() };
                    tell!("  its tests are {}{more}", shown.join(", "));
                }
            }
            return false;
        }
    }
    sources.only_test = Some(name);
    true
}

/// The test command on compiled code: the tests are built into a program in a folder of its own
/// (`sg::cc::Work`), where on Windows the DLLs of `-L` are copied beside it; that program is run,
/// and its exit code is given on.
fn test_compiled(path: &str, dirs: &[PathBuf], only: Option<&str>) -> ExitCode {
    let work = match sg::cc::Work::new() {
        Ok(work) => work,
        Err(error) => {
            tell!("error: cannot make a folder for the tests in the temporary folder: {error}");
            return ExitCode::FAILURE;
        }
    };
    let binary = sg::cc::program_file(&work.path().join("tests").to_string_lossy());
    let built = build(path, Some(binary.clone()), false, Made::Tests, &Machine::default(), dirs, only.map(str::to_string));
    if built != ExitCode::SUCCESS {
        return built;
    }
    match std::process::Command::new(&binary).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            tell!("error: cannot run the compiled tests: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The output or the standard error of the interpreter. On Windows a console is written in
/// UTF-16, which Rust's own stream does, and it refuses bytes that are not UTF-8: here such a byte
/// is shown as U+FFFD, as compiled code and a terminal of Linux or macOS show it, and a character
/// cut between two writes is kept until it is whole. Elsewhere, and into a file or a pipe, the
/// bytes go as they are.
struct Shown<W: std::io::Write + std::io::IsTerminal> {
    inner: W,
    console: bool,
    held: Vec<u8>,
}

impl<W: std::io::Write + std::io::IsTerminal> Shown<W> {
    fn new(inner: W) -> Self {
        let console = cfg!(windows) && inner.is_terminal();
        Shown { inner, console, held: Vec::new() }
    }
}

impl<W: std::io::Write + std::io::IsTerminal> std::io::Write for Shown<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if !self.console {
            return self.inner.write(bytes);
        }
        self.held.extend_from_slice(bytes);
        let mut text = String::new();
        let mut rest: &[u8] = &self.held;
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(std::str::from_utf8(valid).expect("checked"));
                    match error.error_len() {
                        Some(bad) => {
                            text.push('\u{FFFD}');
                            rest = &after[bad..];
                        }
                        // A character cut at the end waits for the next write.
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        let kept = rest.to_vec();
        self.inner.write_all(text.as_bytes())?;
        self.held = kept;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// A word of the command line as the system gave it: its bytes on Linux and macOS; on Windows
/// its UTF-16 turned into UTF-8, where a half of a pair that stands alone becomes bytes that are
/// not UTF-8, so that it is the same error as elsewhere, at the same place.
fn bytes(word: std::ffi::OsString) -> Vec<u8> {
    word.into_encoded_bytes()
}

/// A link at `target`, or in it when it is a folder the build writes into (macOS's `x.dSYM`), which
/// the C compiler, the linker or `dsymutil` would write through (choice 2605): the first one found.
fn link_in(target: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(target).ok()?;
    if meta.file_type().is_symlink() {
        return Some(target.to_path_buf());
    }
    if !meta.is_dir() {
        return None;
    }
    let mut folders = vec![target.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_symlink() => return Some(entry.path()),
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                _ => {}
            }
        }
    }
    None
}

/// Whether writing `target` would replace a source of the program at `program` (choice 2089): the program's
/// file itself, a file of SG or of C that is there, or a header there that `sg build` did not write. A program or
/// a header the last build wrote is written again.
fn writes_over_source(program: &Path, target: &Path) -> Option<&'static str> {
    if !target.is_file() {
        return None;
    }
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if program.is_file() && same(program, target) {
        return Some("the program itself");
    }
    match target.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("sg") => Some("a file of SG"),
        Some("c") => Some("a file of C"),
        Some("h") => {
            let mut head = [0u8; 512];
            let read = std::fs::File::open(target).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
            (!String::from_utf8_lossy(&head[..read]).contains("Written by `sg build`")).then_some("a header that `sg build` did not write")
        }
        _ => None,
    }
}

/// The command whose page `--help` or `-h` asks for: `Some(None)` for `sg` itself, `Some(Some("build"))` for
/// `sg build ... --help`; `None` when no help is asked for, or when the word belongs to a program.
/// The folders `-L` names may come before the program, or before `--help`: `lead` words.
fn help_asked(args: &[String], lead: usize) -> Option<Option<&str>> {
    let asks = |word: &String| word == "--help" || word == "-h";
    let first = args.get(lead)?;
    if lead > 0 {
        return asks(first).then_some(None);
    }
    if asks(first) {
        return Some(None);
    }
    let command = first.as_str();
    if !matches!(command, "test" | "build" | "emit-c" | "lsp" | "fmt" | "help" | "add" | "update" | "remove" | "lock") {
        return None;
    }
    args[1..].iter().take_while(|word| *word != "--").any(asks).then_some(Some(command))
}

fn main() -> ExitCode {
    // A word that is not UTF-8 is left as it is for the program, which checks it.
    let words: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // sg's own words as names of the system made text (choice 1956), and back to paths by `path`.
    let args: Vec<String> = words.iter().map(|word| sg::names::text_of_os(word)).collect();
    const USAGE: &str = "usage: sg [-L folder]... <file.sg | folder> [args...]              runs the program; the words after it are its command line\n       sg test <file.sg | folder> [--compiled] [-L folder]...     runs its tests; with a folder, those of every module in it\n       sg test ... --only \"name\"                                  runs only the tests of that name\n       sg build <file.sg | folder> [--release] [--test] [-o out]  compiles it through C; with --test, the program that runs its tests\n       sg build ... --test --only \"name\"                          only the tests of that name, test 0 for a debugger\n       sg build ... -L folder                                     looks for the libraries of `extern` blocks there too\n       sg build ... -- C flags...                                 gives the C compiler these flags too, after sg's own\n       sg build <file.sg | folder> --library|--shared [--release] [-o out]\n                                                                  a library C calls, static (.a, .lib) or shared (.so, .dylib, .dll), and its header\n       sg build <file.sg | folder> --freestanding [--target triple] [--release] [-o out.o] [-- C flags...]\n                                                                  an object for a machine without an operating system\n       sg emit-c <file.sg | folder> [--release] [--test | --library | --shared | --freestanding] [-L folder]...\n                                                                  prints the C (--shared: the same as --library)\n       sg lsp [--stdio]                                           the language server an editor starts\n       sg fmt [--check] [file.sg | folder]...                     lays the files out as the `sg.format` above them says\n       sg help [name | index]                                     the page of a word of SG, with no network\n       sg <command> --help                                        the page of the command (sg --help: of sg)\n       sg add <address>[@1.4] | sg update [name] | sg remove <name>\n                                                                  the packages of the `sg.project` here, and its `sg.lock`\n       sg lock                                                    writes `sg.lock` for what `sg.project` says, raising no version";
    let usage = || {
        tell_whole(&format!("{USAGE}\n"));
        ExitCode::from(2)
    };
    // The folders `-L` names before the program, whose own words come after it.
    let mut lead = 0;
    while let Some(word) = args.get(lead) {
        match word.as_str() {
            "-L" => lead += 2,
            _ if word.starts_with("-L") => lead += 1,
            _ => break,
        }
    }
    // `sg --help` and `sg <command> --help` (or `-h`) print the page of the command (choice 2088); what follows
    // `--` is C's, and the words after a program are the program's own.
    if let Some(command) = help_asked(&args, lead) {
        told(std::io::stdout().lock().write_all(sg::help::of_command(command).as_bytes()));
        return ExitCode::SUCCESS;
    }
    // The commands of packages, on the `sg.project` of the current folder (choices 1564, 1580).
    if args.first().is_some_and(|word| matches!(word.as_str(), "add" | "update" | "remove" | "lock")) {
        return match sg::fetch::command(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(sg::fetch::Failure::Usage) => usage(),
            Err(sg::fetch::Failure::Error(message)) => {
                tell!("error: {message}");
                ExitCode::from(1)
            }
        };
    }
    // The page of a word, from `sg` itself (choice 2082).
    if args.first().is_some_and(|word| word == "help") {
        return match sg::help::text(&args[1..]) {
            Ok(text) => {
                told(std::io::stdout().lock().write_all(text.as_bytes()));
                ExitCode::SUCCESS
            }
            Err(sg::help::Refusal::Usage) => usage(),
            Err(sg::help::Refusal::Unknown(message)) => {
                tell!("error: {message}");
                ExitCode::from(2)
            }
        };
    }
    // The layout of the program's files (choices 2432, 2452-2467).
    if args.first().is_some_and(|word| word == "fmt") {
        return ExitCode::from(sg::fmt::command(&args[1..]));
    }
    // The language server an editor starts: it talks on the input and the output (choice 1370).
    // `--stdio`, which clients such as vscode-languageclient add, names the only way it talks
    // (choice 2237).
    if args.first().is_some_and(|word| word == "lsp") {
        let rest: Vec<&str> = args[1..].iter().map(String::as_str).collect();
        if !matches!(rest.as_slice(), [] | ["--stdio"]) {
            return usage();
        }
        let code = sg::lsp::serve(std::io::stdin().lock(), std::io::stdout());
        return ExitCode::from(code as u8);
    }
    let mut only = None;
    let (path, tests, dirs, skip) = match args.as_slice() {
        [command, rest @ ..] if command == "test" => {
            let mut rest = rest.to_vec();
            let Some(dirs) = take_folders(&mut rest) else { return ExitCode::from(2) };
            // The program, `--compiled` and `--only name` (choice 2554), in any order, each once.
            let (mut path, mut compiled) = (None, false);
            let mut words = rest.into_iter();
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--compiled" if !compiled => compiled = true,
                    "--only" if only.is_none() => match words.next() {
                        Some(name) => only = Some(name),
                        None => {
                            tell!("error: --only names a test: `--only \"name\"`");
                            return ExitCode::from(2);
                        }
                    },
                    _ if path.is_none() && !word.starts_with("--") => path = Some(word),
                    _ => return usage(),
                }
            }
            let Some(path) = path else { return usage() };
            if compiled {
                return test_compiled(&path, &dirs, only.as_deref());
            }
            (path, true, dirs, 0)
        }
        [command, rest @ ..] if command == "build" || command == "emit-c" => {
            // What follows `--` is C's, `-L` too.
            let split = rest.iter().position(|word| word == "--").unwrap_or(rest.len());
            let mut ours = rest[..split].to_vec();
            // `emit-c` takes the folders too: which name of an `extern` block's library is found
            // there decides what the first line of the C says to link.
            let Some(dirs) = take_folders(&mut ours) else { return ExitCode::from(2) };
            ours.extend(rest[split..].iter().cloned());
            // A debug build checks integer overflow; `--release` wraps and optimises.
            // Not a usage: a second program, a flag given twice, `-o` or `--target` with nothing
            // after it (choices 1326 and 1327).
            let (mut path, mut out, mut release, mut made, mut wrong) = (None, None, false, Made::Program, false);
            let mut machine = Machine::default();
            let mut c_flags = false;
            // `--only "name"` keeps the tests of that name, as `sg test --only` does (choice 2581): a
            // debugger stops in a test only in the process it starts, and the program of tests runs
            // each test in a process of its own unless it is given `--only N`.
            let mut only = None;
            let mut rest = ours.iter();
            while let Some(arg) = rest.next() {
                let kind = match arg.as_str() {
                    "--test" => Some(Made::Tests),
                    "--library" => Some(Made::Static),
                    "--shared" => Some(Made::Shared),
                    "--freestanding" => Some(Made::Freestanding),
                    _ => None,
                };
                match arg.as_str() {
                    "--release" => {
                        wrong |= release;
                        release = true;
                    }
                    "-o" => {
                        wrong |= out.is_some();
                        out = rest.next().cloned();
                        wrong |= out.is_none();
                    }
                    "--only" => {
                        wrong |= only.is_some();
                        only = rest.next().cloned();
                        wrong |= only.is_none();
                    }
                    "--target" => {
                        wrong |= machine.target.is_some();
                        machine.target = rest.next().cloned();
                        wrong |= machine.target.is_none();
                    }
                    "--" => {
                        c_flags = true;
                        machine.flags = rest.by_ref().cloned().collect();
                    }
                    _ if kind.is_some() => {
                        wrong |= made != Made::Program;
                        made = kind.expect("matched");
                    }
                    _ => {
                        wrong |= path.is_some();
                        path = Some(arg);
                    }
                }
            }
            // A target is for a machine without an operating system (1940); `emit-c` writes to
            // the output, so `-o` is not its (1328), and compiles nothing, so neither are flags of
            // C (1935); `--only` names a test, so it goes with `--test`, of a build (2581).
            let stray = (made != Made::Freestanding && machine.target.is_some()) || (only.is_some() && (made != Made::Tests || command == "emit-c"));
            let Some(path) = path.filter(|_| !wrong && !stray && !(command == "emit-c" && (out.is_some() || c_flags))) else {
                return usage();
            };
            // The flags of C: what sg owns is refused before anything is compiled; what may change
            // fractional results, takes away a guard, or touches SG's runtime is said on every
            // build (1937, 1938).
            match sg::cc::judge_flags(&machine.flags) {
                sg::cc::Judged::Refused(why) => {
                    tell!("error: {why}");
                    return ExitCode::from(2);
                }
                sg::cc::Judged::Given(warnings) => {
                    for warning in warnings {
                        tell!("warning: {warning}");
                    }
                }
            }
            let name = library_name(path);
            let stem = match made {
                Made::Static if cfg!(windows) => Some(format!("{name}.lib")),
                Made::Static => Some(format!("lib{name}.a")),
                Made::Shared if cfg!(windows) => Some(format!("{name}.dll")),
                Made::Shared if cfg!(target_os = "macos") => Some(format!("lib{name}.dylib")),
                Made::Shared => Some(format!("lib{name}.so")),
                Made::Freestanding => Some(format!("{name}.o")),
                // A folder's program is named after the folder, `.` too (choice 2232).
                _ if os_path(path).is_dir() => Some(name.clone()),
                _ => os_path(path).file_stem().map(sg::names::text_of_os),
            };
            let named = out.is_some();
            let out = (command == "build").then(|| out.or(stem).unwrap_or_else(|| "a.out".to_string()));
            // An output into a folder that is not there is told before anything is compiled, as
            // a program that cannot be read is (1329); so is an output that is a folder, as the
            // program of a folder is named by default when it is built from the folder above it
            // (1398, as Go tells it).
            if let Some(out) = &out {
                let whole = os_path(out);
                let folder = whole.parent().filter(|folder| !folder.as_os_str().is_empty());
                if let Some(folder) = folder.filter(|folder| !folder.is_dir()) {
                    tell!("error: cannot write {out}: there is no folder {}", folder.display());
                    return ExitCode::from(2);
                }
                let file = match made {
                    Made::Program | Made::Tests => sg::cc::program_file(out),
                    _ => out.clone(),
                };
                if os_path(&file).is_dir() {
                    match named {
                        true => tell!("error: cannot write {file}: it is a folder"),
                        false => tell!("error: `{file}` is a folder; name the program with -o"),
                    }
                    return ExitCode::from(2);
                }
                // What the build writes never replaces a source of the program (choice 2089), as a C compiler
                // refuses an output that is one of its inputs: the program's own file, a file of SG or of C, or
                // a header that `sg build` did not write. A library writes its header beside it.
                let header = matches!(made, Made::Static | Made::Shared).then(|| os_path(out).with_file_name(format!("{name}.h")));
                // Nor does it write through a link at a name it writes (choice 2605): what a project
                // holds would then be written wherever its link points, a start-up file of the shell
                // or a program on the path. The linker's side files are looked at too: the folder of
                // what a debugger reads on macOS (`x.dSYM`), the file of it on Windows (`x.pdb`) and
                // the import library of a DLL (`x.dll.lib`).
                let debug_beside = !release && matches!(made, Made::Program | Made::Tests | Made::Shared);
                let side = [
                    (debug_beside && cfg!(target_os = "macos")).then(|| os_path(&format!("{file}.dSYM"))),
                    (debug_beside && cfg!(windows)).then(|| os_path(&file).with_extension("pdb")),
                    (made == Made::Shared && cfg!(windows)).then(|| os_path(&format!("{file}.lib"))),
                ];
                for target in std::iter::once(os_path(&file)).chain(header.clone()).chain(side.into_iter().flatten()) {
                    if let Some(link) = link_in(&target) {
                        let what = match link == target {
                            true => "it".to_string(),
                            false => format!("{}, in it,", link.display()),
                        };
                        tell!("error: cannot write {}: {what} is a link, which the build would write through; take it away, or name the output with -o", target.display());
                        return ExitCode::from(2);
                    }
                }
                for target in std::iter::once(os_path(&file)).chain(header) {
                    if let Some(what) = writes_over_source(&os_path(path), &target) {
                        tell!("error: cannot write {}: it is {what}, which the build would replace; name the output with -o", target.display());
                        return ExitCode::from(2);
                    }
                }
            }
            return build(path, out, release, made, &machine, &dirs, only);
        }
        [..] if lead < args.len() => {
            let mut before = args[..lead].to_vec();
            let Some(dirs) = take_folders(&mut before) else { return ExitCode::from(2) };
            (args[lead].clone(), false, dirs, lead)
        }
        [..] if lead > 0 => {
            let mut before = args.to_vec();
            if take_folders(&mut before).is_none() {
                return ExitCode::from(2);
            }
            return usage();
        }
        _ => return usage(),
    };
    // A folder is a program whose root module is every file in it; the test command then runs
    // the tests of every module under it.
    let mut sources = match sg::load(&os_path(&path), tests) {
        Ok(sources) => sources,
        Err(error) => {
            tell!("error: {error}");
            return ExitCode::from(2);
        }
    };
    sources.lib_dirs = dirs;
    if let Some(name) = only {
        if !keeps_test(&mut sources, name) {
            return ExitCode::from(2);
        }
    }

    let mut out = std::io::BufWriter::new(Shown::new(std::io::stdout()));
    // A failed test is reported like an error of the program: exit code 1.
    let result = match tests {
        false => {
            use std::io::IsTerminal;
            let mut err = Shown::new(std::io::stderr());
            let input_is_terminal = std::io::stdin().is_terminal();
            let input_waits = input_waits();
            // `Log` colours its level only on a terminal (choice 1455); on Windows the console is
            // asked to take the escape sequences.
            let err_colour = std::io::stderr().is_terminal() && sg::colour_console();
            let program_args = words.into_iter().skip(skip + 1).map(bytes).collect();
            let (output_is_terminal, err_is_terminal) = (std::io::stdout().is_terminal(), std::io::stderr().is_terminal());
            let world = sg::World { args: program_args, input: Box::new(std::io::stdin()), input_is_terminal, input_waits, err_colour, output_is_terminal, err_is_terminal, err: &mut err };
            sg::run_sources_in(&sources, &mut out, world)
        }
        true => sg::test_sources(&sources, &mut out).and_then(|passed| match passed {
            true => Ok(()),
            false => Err(Stop::TestsFailed),
        }),
    };
    // Output written so far goes out before any error message.
    let flushed = out.flush();

    // An output closed before the end ends the program as compiled code ends (1330).
    let closed = || {
        sg::signals::end_by_closed_output();
        ExitCode::SUCCESS
    };
    match result {
        Ok(()) => match flushed {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => closed(),
            Err(error) => {
                tell!("error: cannot write output: {error}");
                ExitCode::FAILURE
            }
        },
        Err(stop @ (Stop::Diag(_) | Stop::Errors(_))) => {
            sg::tell_at_end(&stop, &sources);
            ExitCode::FAILURE
        }
        // The program's error, and then the output's, if it could not be written (1603); a
        // pipe whose reader is gone is not told.
        Err(stop @ Stop::Failed(_)) => {
            sg::tell_at_end(&stop, &sources);
            if let Err(error) = &flushed {
                if error.kind() != std::io::ErrorKind::BrokenPipe {
                    tell!("error: cannot write output: {error}");
                }
            }
            ExitCode::FAILURE
        }
        // A task under a group panicked: told where it did (choice 2634).
        Err(Stop::TestsFailed | Stop::Panicked) => ExitCode::FAILURE,
        // What was printed is out, or the output was closed meanwhile, which ends the program
        // as it ends compiled code, whose writes go out at `exit`.
        Err(Stop::Exit(code)) => match flushed {
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => closed(),
            Err(error) => {
                tell!("error: cannot write output: {error}");
                ExitCode::FAILURE
            }
            Ok(()) => ExitCode::from(code),
        },
        Err(Stop::OutputClosed) => closed(),
        Err(Stop::OutputFailed(error)) => {
            tell!("error: cannot write output: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the input of this process can make it wait: anything but a file (a pipe, a
/// terminal, a socket). A file is always ready.
fn input_waits() -> bool {
    #[cfg(unix)]
    let Ok(own) = std::os::fd::AsFd::as_fd(&std::io::stdin()).try_clone_to_owned() else { return true };
    #[cfg(windows)]
    let Ok(own) = std::os::windows::io::AsHandle::as_handle(&std::io::stdin()).try_clone_to_owned() else { return true };
    !std::fs::File::from(own).metadata().is_ok_and(|meta| meta.is_file())
}
