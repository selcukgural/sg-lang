//! Runs every `.sg` file and compares the output with the `.out` file next to it.
//! `.out`: what the program printed, followed by the error or panic message if any.
//! To regenerate the expected outputs: `UPDATE_GOLDEN=1 cargo test`

use std::path::{Path, PathBuf};

/// How many programs the tests of this file build or run at once: one on each thread of the
/// machine.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |count| count.get())
}

/// A place among the programs that build or run at once. The tests of this file run side by side,
/// and they share these places: several of them together still build or run no more programs at
/// once than the machine has threads, so a program that waits for a time is not kept from the
/// processor by a crowd.
struct Slot;

static BUSY: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static FREED: std::sync::Condvar = std::sync::Condvar::new();

impl Slot {
    fn take() -> Slot {
        let most = threads();
        let mut busy = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *busy >= most {
            busy = FREED.wait(busy).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *busy += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner) -= 1;
        FREED.notify_one();
    }
}

/// `work` on each of `items`, several at a time (see `Slot`). What each gives comes back in the
/// order of `items`, so a report reads the same as one of a run one by one.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: std::sync::Mutex<Vec<Option<R>>> = std::sync::Mutex::new(items.iter().map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..threads().min(items.len()) {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(at) else { break };
                let done = {
                    let _slot = Slot::take();
                    work(item)
                };
                results.lock().unwrap()[at] = Some(done);
            });
        }
    });
    results.into_inner().unwrap().into_iter().map(|done| done.unwrap()).collect()
}


/// `PATH` as the tests of other programs see it: the folder of `sg-test-tool` (`tests/tool`) first,
/// the program they start in place of `sh`, `cat` and their kin, which Windows does not have. It
/// is built once, with `sg build`; a test that needs it fails when it cannot be built.
fn tool_path() -> std::ffi::OsString {
    static PATH: std::sync::OnceLock<std::ffi::OsString> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folder = root.join("target").join("tool");
        std::fs::create_dir_all(&folder).unwrap();
        let built = std::process::Command::new(env!("CARGO_BIN_EXE_sg"))
            .arg("build")
            .arg(root.join("tests").join("tool").join("main.sg"))
            .arg("-o")
            .arg(folder.join("sg-test-tool"))
            .output()
            .unwrap();
        assert!(built.status.success(), "sg-test-tool, which the tests of other programs start, could not be built:\n{}{}", String::from_utf8_lossy(&built.stdout), String::from_utf8_lossy(&built.stderr));
        let mut folders = vec![folder];
        folders.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        std::env::join_paths(folders).unwrap()
    })
    .clone()
}

/// What a program is given besides its source: the words of its command line, one on each
/// line of the `.args` file next to it, and its input, the `.in` file. `{dir}` in a word is a
/// folder of its own that the program can write into; the folder is written back as `{dir}`
/// in what the program prints.
struct Given {
    args: Vec<String>,
    input: Vec<u8>,
    dir: PathBuf,
}

fn given(path: &Path, work: &Path) -> Given {
    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    let dir = work.join(&stem);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let args = match std::fs::read_to_string(path.with_extension("args")) {
        Ok(text) => text.lines().map(|line| line.replace("{dir}", &dir.display().to_string())).collect(),
        Err(_) => Vec::new(),
    };
    let input = std::fs::read(path.with_extension("in")).unwrap_or_default();
    Given { args, input, dir }
}

/// The folder of the official packages (choice 2267). The `tests` folder of each holds programs of
/// one file, as `tests/cases` does, which take the package by the `local` line of the `sg.project`
/// beside them.
fn packages_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("packages")
}

/// The programs of one file that test the official packages.
fn package_cases() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(packages_root()).unwrap() {
        let Ok(tests) = std::fs::read_dir(entry.unwrap().path().join("tests")) else { continue };
        for test in tests {
            let path = test.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "sg") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Whether `path` is a program that tests an official package: read with its `sg.project`, and
/// its paths written from the folder of the packages (`json/tests/ok_json.sg`, `json/json.sg`).
fn in_package(path: &Path) -> bool {
    path.starts_with(packages_root())
}

/// The output a program is held to: `name.out`, or on Windows `name.windows.out` where the output
/// is not the same there (a path written with `\`). On Windows on Arm `name.windows-arm64.out`
/// comes first: there a panic under a group ends the process (`PANIC_ISOLATES`, choice 2631).
fn golden_of(out: &Path) -> PathBuf {
    if cfg!(windows) {
        let stem = out.file_stem().unwrap().to_string_lossy();
        let arm = out.with_file_name(format!("{stem}.windows-arm64.out"));
        if cfg!(target_arch = "aarch64") && arm.exists() {
            return arm;
        }
        let windows = out.with_file_name(format!("{stem}.windows.out"));
        if windows.exists() {
            return windows;
        }
    }
    out.to_path_buf()
}

/// Where `UPDATE_GOLDEN=1` writes the output of a program: on Windows into `name.windows.out`
/// when it is not what `name.out` holds (and that file goes when it is).
fn write_golden(out: &Path, actual: &str) {
    if cfg!(windows) {
        let stem = out.file_stem().unwrap().to_string_lossy();
        let windows = out.with_file_name(format!("{stem}.windows.out"));
        match std::fs::read_to_string(out).is_ok_and(|common| common == actual) {
            true => {
                let _ = std::fs::remove_file(&windows);
            }
            false => std::fs::write(&windows, actual).unwrap(),
        }
        return;
    }
    std::fs::write(out, actual).unwrap();
}

/// A program the tests start gets the default action of `Interrupt` and `Quit`, whatever this
/// process was given: a shell that starts `cargo test` in the background (`&`, without job
/// control) has both ignored, an ignored signal stays ignored in every program started after it,
/// and a test that sends one (`ok_signals_process`) would then depend on how the tests were
/// started. They are set back to the default in this process, once, and not in each child
/// between `fork` and `exec`: with nothing to run there, std starts a child with `posix_spawn`,
/// which copies nothing. A `fork` of this process, which holds a stack of 1 GB for each thread
/// of the programs it interprets, was refused with `ENOMEM` on GitHub's Linux.
fn default_signals(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(unix)]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        extern "C" {
            fn signal(number: i32, handler: usize) -> usize;
        }
        // SAFETY: `signal` with SIG_DFL (0) for SIGINT and SIGQUIT changes no memory of Rust's.
        ONCE.call_once(|| unsafe {
            signal(2, 0);
            signal(3, 0);
        });
    }
    command
}

/// The exit code is part of what a program did when it is neither 0 nor 1 (1 is also what a
/// panic and an error of `main` end with).
/// The warnings of the C compiler that fail the build of a compiled program: every one of
/// `-Wall -Wextra`, so that C the back end writes badly is seen here and not by a user. One is
/// left on as a warning only: a function nobody calls (`-Wunused-function`). The runtime is a
/// library every program carries, the language's own module comes whole, and SG lets a program
/// have a function it does not call; the C compiler leaves out what is not called.
///
/// gcc's analyses that follow values through the optimiser also see paths that cannot happen.
/// Each one found is listed in `GCC_SEES_WHAT_IS_NOT_THERE` with the program it is in, and is a
/// warning only there: anywhere else it fails the test, as does any other warning there.
fn warnings(stem: &str) -> Vec<String> {
    // `sg build` gives `-Wno-psabi` (choice 2420): GCC's note on x86 that a vector of 32 or 64 bytes
    // goes by value through memory without AVX is not a fault of the C written.
    let mut flags: Vec<String> = ["-Wall", "-Wextra", "-Werror", "-Wno-unused-function", "-Wno-psabi"].iter().map(|flag| flag.to_string()).collect();
    if c_compiler_is_gcc() {
        for (program, warning) in GCC_SEES_WHAT_IS_NOT_THERE {
            if stem == program {
                flags.push(format!("-Wno-error={warning}"));
            }
        }
    }
    flags
}

/// gcc's warnings that are not true of the program they are listed with, and why.
const GCC_SEES_WHAT_IS_NOT_THERE: [(&str, &str); 6] = [
    // `free` on the bytes of a constant text (`"y"`): a text is freed only when its capacity is
    // above 0, and a constant's is 0 (`SG_LIT`); gcc warns on the `free` behind the test. In
    // `ok_with` since `main` runs on a thread of its own (choice 1821), which changed what gcc
    // puts inline.
    ("ok_disposable", "free-nonheap-object"),
    ("ok_with", "free-nonheap-object"),
    // A borrow of a `shared checked` value puts its guard, on the stack, on the value's list,
    // and takes it off again (`sg_unlend`) before the block ends; gcc does not follow it off.
    ("ok_folders", "dangling-pointer"),
    // The same, for what an arm of `?:` lends: it is taken off at the end of the statement, and
    // on the way out of a `try` in it, after a call gcc cannot see into.
    ("ok_checked_arm_lends_for_the_line", "dangling-pointer"),
    // A read of more than 64 KB straight into the buffer, never taken for the 3-byte array
    // the program reads into: the length of the read is the buffer's.
    ("ok_text_blocks", "stringop-overflow"),
    // The same read, in the server of the tests of `examples/curl`, into `buffer[0..length]` of a
    // 256-byte array: a longer window is a panic before the read, which gcc does not follow.
    ("curl", "stringop-overflow"),
];

/// Whether `cc` is gcc (clang says so in its version).
fn c_compiler_is_gcc() -> bool {
    static IS_GCC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS_GCC.get_or_init(|| {
        if cfg!(windows) {
            return false;
        }
        let version = std::process::Command::new("cc").arg("--version").output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default();
        !version.contains("clang")
    })
}

/// The C compiler of the tests: the one `sg build` uses (`cc` on Linux and macOS, Clang on
/// Windows), with what it is given on this system before the C file.
fn c_command() -> std::process::Command {
    static COMPILER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let compiler = COMPILER.get_or_init(|| sg::cc::compiler().unwrap_or_else(|error| panic!("{error}")));
    let mut command = std::process::Command::new(compiler);
    command.args(sg::cc::compile_flags(false, false));
    command
}

/// The C file given to the C compiler, after the flags of a program that unwinds a panic (one with
/// a `TaskGroup`, see `sg::cc::unwind_flags`), as `sg build` gives them.
fn c_input(c_file: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    if std::fs::read_to_string(c_file).is_ok_and(|code| sg::emit_c::unwinds_in(&code)) {
        args.extend(sg::cc::unwind_flags().into_iter().map(std::ffi::OsString::from));
    }
    args.push(c_file.into());
    args
}

/// The folders where the libraries of the examples lie on this machine, from `SG_TEST_LIB_DIRS`,
/// as `PATH` lists folders: on the CI of Windows the `lib` and `bin` of vcpkg. Linux and macOS
/// find them where the C compiler looks.
fn test_lib_dirs() -> Vec<PathBuf> {
    std::env::var_os("SG_TEST_LIB_DIRS").map(|dirs| std::env::split_paths(&dirs).filter(|dir| !dir.as_os_str().is_empty()).collect()).unwrap_or_default()
}

/// What links the libraries of a program: the folders of `test_lib_dirs`, then the `-l` of its
/// `extern` blocks. On Windows, which has no `rpath`, their DLLs are copied beside `binary`, as
/// `sg build` copies them.
fn libraries_of(code: &str, binary: &Path) -> Vec<std::ffi::OsString> {
    let dirs = test_lib_dirs();
    let libs = sg::emit_c::link_flags(code);
    if cfg!(windows) {
        for line in sg::link::copy_dlls(&libs, &dirs, binary) {
            assert!(!line.starts_with("warning"), "{line}");
        }
    }
    let mut flags = sg::link::folder_flags(&dirs, true);
    flags.extend(libs.into_iter().map(Into::into));
    flags
}

/// What the C compiler is given after the C file to link a program on this system.
fn system_libs(work: &Path) -> Vec<String> {
    sg::cc::link_flags(work).unwrap()
}

/// A program built into `work`: on Windows with `.exe`.
fn program_at(work: &Path, stem: &str) -> PathBuf {
    PathBuf::from(sg::cc::program_file(&work.join(stem).to_string_lossy()))
}

/// The address and the undefined-behaviour sanitizers as this machine has them: both, with
/// their runtime, on Linux and macOS. On Windows each is tried once on a program of a few lines;
/// what it lacks is said in the output, not passed over: the undefined-behaviour check without
/// its runtime stops the program at the fault (`-fsanitize-trap`).
fn sanitizer_flags(work: &Path) -> Vec<String> {
    static FLAGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FLAGS
        .get_or_init(|| {
            let full = ["-fsanitize=address,undefined", "-fno-sanitize-recover=all"].map(String::from).to_vec();
            if !cfg!(windows) {
                return full;
            }
            let probe = work.join("sanitizer-probe.c");
            std::fs::write(&probe, "#include <stdio.h>\nint main(void) { int x[2] = { 1, 2 }; printf(\"%d\\n\", x[1]); return 0; }\n").unwrap();
            let address_trap = ["-fsanitize=address", "-fsanitize=undefined", "-fsanitize-trap=undefined"].map(String::from).to_vec();
            let trap = ["-fsanitize=undefined", "-fsanitize-trap=undefined"].map(String::from).to_vec();
            for (flags, said) in [(full, None), (address_trap, Some("undefined behaviour: checked without its runtime (a fault stops the program)")), (trap, Some("address sanitizer: not on this machine; undefined behaviour: checked without its runtime"))] {
                let out = program_at(work, "sanitizer-probe");
                let built = c_command().args(["-std=c11", "-O1", "-g"]).args(&flags).arg("-o").arg(&out).arg(&probe).output();
                let ran = built.is_ok_and(|built| built.status.success()) && std::process::Command::new(&out).output().is_ok_and(|run| run.status.success());
                if ran {
                    if let Some(said) = said {
                        eprintln!("{said}");
                    }
                    return flags;
                }
            }
            panic!("the C compiler builds no program under the undefined-behaviour sanitizer on this machine");
        })
        .clone()
}

/// How long a compiled program, or one the interpreter runs in a process of its own, may run in
/// the tests before it is taken for hung: far more than any needs under the sanitizers.
const PROGRAM_SECONDS: u64 = 180;

/// What a started program wrote and how it ended, as `wait_with_output` gives them, but a program
/// that runs longer than `PROGRAM_SECONDS` is killed: the test then fails, and says which, in
/// place of waiting for ever (a lost wake-up of the pool hung `compiled_small_pools` on Linux).
fn wait_within(mut child: std::process::Child, label: &str) -> std::process::Output {
    use std::io::Read;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(PROGRAM_SECONDS);
    let mut pause = std::time::Duration::from_millis(1);
    let mut hung = false;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            hung = true;
            break child.wait().unwrap();
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(std::time::Duration::from_millis(20));
    };
    let stdout = out.join().unwrap();
    let mut stderr = err.join().unwrap();
    if hung {
        eprintln!("{label} has not ended after {PROGRAM_SECONDS} s, and was killed");
        stderr.extend(format!("[{label}: killed after {PROGRAM_SECONDS} s]\n").bytes());
    }
    std::process::Output { status, stdout, stderr }
}

/// `command` run to its end, or killed after `PROGRAM_SECONDS` (see `wait_within`).
fn output_within(command: &mut std::process::Command, label: &str) -> std::process::Output {
    let child = command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    wait_within(child, label)
}

fn exit_line(code: Option<i32>) -> String {
    match code {
        Some(0 | 1) => String::new(),
        Some(code) => format!("exit code {code}\n"),
        None => "ended by a signal\n".to_string(),
    }
}

/// Whether the interpreter keeps a cell for each item of a list, as `SG_ITEMS=cells` has it,
/// where it keeps numbers, truths and characters as their bytes (choice 2662).
static CELLS_ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn run_file(path: &Path) -> String {
    let src = std::fs::read_to_string(path).unwrap();
    let name = path.file_name().unwrap().to_string_lossy();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let given = given(path, &root.join("target").join("io").join("interpreted"));
    // A signal reaches the whole process, and one no listener is left for ends it: a program
    // that sends signals runs in a process of its own, as compiled code does. So does one that
    // starts other programs, which finds `sg-test-tool` on the `PATH` of its own process. So
    // does one whose tasks panic under a group: the messages are told as the tasks panic, from
    // the file of the program, and a panic as one unwinds ends the process.
    if name.contains("signals") || name.contains("process") || name.starts_with("panic_task_group_") {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_sg"));
        if CELLS_ALONE.load(std::sync::atomic::Ordering::Relaxed) {
            command.env("SG_ITEMS", "cells");
        }
        let mut child = default_signals(&mut command)
            .arg(&*name)
            .args(&given.args)
            .current_dir(path.parent().unwrap())
            .env("PATH", tool_path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let input = given.input.clone();
        let feeding = std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&input);
        });
        // Killed after `PROGRAM_SECONDS`, as a compiled program is: one that waits for ever fails
        // the test and says so, in place of holding up the run.
        let run = wait_within(child, &name);
        feeding.join().unwrap();
        let text = format!("{}{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr), exit_line(run.status.code()));
        return log_times(&with_slashes(&text.replace(&given.dir.display().to_string(), "{dir}")));
    }
    let mut out = Vec::new();
    let mut err = Vec::new();
    // A program that tests a package is read with its `sg.project`, and the packages it names.
    if in_package(path) {
        let mut sources = sg::load(path, false).unwrap();
        if !name.starts_with("error_") {
            sources.lib_dirs = test_lib_dirs();
        }
        let args = given.args.iter().map(|arg| arg.clone().into_bytes()).collect();
        let world = sg::World { args, input: Box::new(std::io::Cursor::new(given.input)), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
        let result = sg::run_sources_in(&sources, &mut out, world);
        let mut text = String::from_utf8(out).unwrap();
        text.push_str(&String::from_utf8(err).unwrap());
        match result {
            Ok(()) => {}
            Err(sg::Stop::Diag(diag)) => text.push_str(&diag.render_in(&sources)),
            Err(sg::Stop::Errors(found)) => text.push_str(&found.render_in(&sources)),
            Err(sg::Stop::Failed(error)) => text.push_str(&sg::failed_line(&error)),
            Err(sg::Stop::Exit(code)) => text.push_str(&exit_line(Some(code as i32))),
            Err(other) => text.push_str(&format!("{other:?}\n")),
        }
        // On Windows the folder is written with `\` (`D:\a\packages\`) and the place of a panic, after
        // `with_slashes`, with `/`: both forms are taken away.
        let within = format!("{}/", packages_root().display()).replace('\\', "/");
        let text = with_slashes(&text.replace(&given.dir.display().to_string(), "{dir}")).replace(&within, "");
        return default_compiler(&log_times(&text));
    }
    // A file named `tests_...` is run by the test command.
    let result = match name.starts_with("tests_") {
        true => sg::run_tests(&src, &name, &mut out).map(|_| ()),
        false => {
            let args = given.args.iter().map(|arg| arg.clone().into_bytes()).collect();
            let world = sg::World { args, input: Box::new(std::io::Cursor::new(given.input)), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
            let mut sources = sg::Sources::single(&src, "");
            // A program that tells which folders were looked in is not given those of this
            // machine.
            if !name.starts_with("error_") {
                sources.lib_dirs = test_lib_dirs();
            }
            sg::run_sources_in(&sources, &mut out, world)
        }
    };
    let mut text = String::from_utf8(out).unwrap();
    text.push_str(&String::from_utf8(err).unwrap());
    match result {
        Ok(()) => {}
        Err(sg::Stop::Diag(diag)) => text.push_str(&diag.render(&src, &name)),
        Err(sg::Stop::Errors(found)) => text.push_str(&found.render(&src, &name)),
        Err(sg::Stop::Failed(error)) => text.push_str(&sg::failed_line(&error)),
        Err(sg::Stop::Exit(code)) => text.push_str(&exit_line(Some(code as i32))),
        Err(other) => text.push_str(&format!("{other:?}\n")),
    }
    default_compiler(&log_times(&with_slashes(&text.replace(&given.dir.display().to_string(), "{dir}"))))
}

/// A message that names the C compiler, written with the name of the one used when `CC` names
/// none (`cc`, on Windows `clang`): `CC` is honoured (1533), and the tests of other machines set it.
fn default_compiler(text: &str) -> String {
    let default = if cfg!(windows) { "clang" } else { "cc" };
    text.replace(&format!("the C compiler `{}`", sg::cc::shown_here()), &format!("the C compiler `{default}`"))
}

/// A program of several files: `path` is its main file, or its folder. With `tests` the test
/// command is run on it. The folder the program is in is left out of the paths in the output.
fn run_program(path: &Path, tests: bool, within: &Path) -> String {
    let mut sources = sg::load(path, tests).unwrap();
    sources.lib_dirs = test_lib_dirs();
    let mut out = Vec::new();
    let mut err = Vec::new();
    // What a program writes to its standard error, and the exit code it gives, are kept as
    // for a program of one file, so that compiled code is held to the same.
    let result = match tests {
        true => sg::test_sources(&sources, &mut out).map(|_| ()),
        false => {
            let world = sg::World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
            sg::run_sources_in(&sources, &mut out, world)
        }
    };
    let mut text = String::from_utf8(out).unwrap();
    text.push_str(&String::from_utf8(err).unwrap());
    match result {
        Ok(()) => {}
        Err(sg::Stop::Diag(diag)) => text.push_str(&diag.render_in(&sources)),
        Err(sg::Stop::Errors(found)) => text.push_str(&found.render_in(&sources)),
        Err(sg::Stop::Failed(error)) => text.push_str(&sg::failed_line(&error)),
        Err(sg::Stop::Exit(code)) => text.push_str(&exit_line(Some(code as i32))),
        Err(other) => text.push_str(&format!("{other:?}\n")),
    }
    let text = log_times(&with_slashes(&text));
    text.replace(&format!("{}/", within.display()), "").replace(&format!("{}/", within.display()).replace('\\', "/"), "")
}

/// On Windows the place of an error is written with `\` (`--> stock\items.sg:3:5`); the
/// output of the program is compared with these written as on Linux and macOS.
/// The time at the start of a line of `Log` (`2026-11-19T20:15:03.123Z INFO  `) as `<time> `, so that
/// the output of a program that logs is the same on every run (choice 1453). Only a time of
/// exactly that form is replaced: one written otherwise shows in the difference.
fn log_times(text: &str) -> String {
    const FORM: &[u8] = b"0000-00-00T00:00:00.000Z ";
    let mut shown = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let bytes = line.as_bytes();
        let stamped = bytes.len() >= FORM.len()
            && FORM.iter().zip(bytes).all(|(form, byte)| match form {
                b'0' => byte.is_ascii_digit(),
                other => other == byte,
            })
            && ["TRACE ", "DEBUG ", "INFO  ", "WARN  ", "ERROR "].iter().any(|level| line[FORM.len()..].starts_with(level));
        match stamped {
            true => {
                shown.push_str("<time> ");
                shown.push_str(&line[FORM.len()..]);
            }
            false => shown.push_str(line),
        }
    }
    shown
}

/// A path in the folder of the test, `{dir}` and what follows it up to a `:`, a space or a `)`,
/// written with `/`: an `IoError` names the path a call was given (choice 2443), which Windows
/// joins with `\`.
fn dir_slashes(line: &str) -> String {
    let (mut out, mut rest) = (String::new(), line);
    while let Some(at) = rest.find("{dir}") {
        out.push_str(&rest[..at + 5]);
        rest = &rest[at + 5..];
        let end = rest.find(|c: char| c == ':' || c == ')' || c.is_whitespace()).unwrap_or(rest.len());
        out.push_str(&rest[..end].replace('\\', "/"));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn with_slashes(text: &str) -> String {
    if !cfg!(windows) {
        return text.to_string();
    }
    let lines = text.split_inclusive('\n').map(|line| match line.trim_start().starts_with("--> ") {
        true => line.replace('\\', "/"),
        false => dir_slashes(line),
    });
    lines.collect()
}

/// What a compiled program left behind when it ended: `None` if it freed everything it took,
/// otherwise the report. `plain` is the program as it is built, `sanitized` the same program
/// built with the address sanitizer.
///
/// On macOS the sanitizer does not look for leaks, so the system's `leaks` tool runs the plain
/// program. Elsewhere the sanitizer does, when the program ends. A tool that cannot be run is
/// an error, not a pass.
fn left_behind(plain: &Path, sanitized: &Path, args: &[&str], input: &Path) -> Option<String> {
    let stdin = || std::fs::File::open(input).map_or_else(|_| std::process::Stdio::null(), std::process::Stdio::from);
    if cfg!(target_os = "macos") {
        let _ = sanitized;
        let run = match std::process::Command::new("leaks").arg("--atExit").arg("--").arg(plain).args(args).stdin(stdin()).env("PATH", tool_path()).output() {
            Ok(run) => run,
            Err(error) => return Some(format!("the `leaks` tool could not be run: {error}")),
        };
        let report = String::from_utf8_lossy(&run.stdout).into_owned();
        // "Process 123: 0 leaks for 0 total leaked bytes."
        match report.lines().find(|line| line.contains(" leaks for ") || line.contains(" leak for ")) {
            Some(line) if line.contains(": 0 leaks for ") => None,
            Some(_) => Some(report.lines().filter(|line| line.contains("leak")).take(12).collect::<Vec<_>>().join("\n")),
            None => Some(format!("`leaks` gave no count:\n{report}{}", String::from_utf8_lossy(&run.stderr))),
        }
    } else {
        let run = match std::process::Command::new(sanitized).args(args).stdin(stdin()).env("ASAN_OPTIONS", "detect_leaks=1").env("PATH", tool_path()).output() {
            Ok(run) => run,
            Err(error) => return Some(format!("the sanitized program could not be run: {error}")),
        };
        let report = String::from_utf8_lossy(&run.stderr);
        report.contains("LeakSanitizer").then(|| report.lines().skip_while(|line| !line.contains("LeakSanitizer")).take(12).collect::<Vec<_>>().join("\n"))
    }
}

/// The leak check tried on a C program that leaks on purpose: a check that does not see that
/// leak, or cannot be run, must not let anything pass.
fn leak_check_sees_a_leak(work: &Path) {
    // Each caller builds its own copy, so two tests running at once do not write one file.
    let stem = format!("leaks-on-purpose-{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let (leaky_c, leaky, leaky_san) = (work.join(format!("{stem}.c")), work.join(&stem), work.join(format!("{stem}-san")));
    std::fs::write(&leaky_c, "#include <stdlib.h>\n#include <string.h>\nint main(void) { char* volatile block = malloc(64); memset(block, 1, 64); block = NULL; return 0; }\n").unwrap();
    for (out, flags) in [(&leaky, &["-O1"][..]), (&leaky_san, &["-O1", "-g", "-fsanitize=address"][..])] {
        let cc = std::process::Command::new("cc").arg("-std=c11").args(flags).arg("-o").arg(out).arg(&leaky_c).output().unwrap();
        assert!(cc.status.success(), "the C compiler rejected the program that leaks on purpose:\n{}", String::from_utf8_lossy(&cc.stderr));
    }
    let seen = left_behind(&leaky, &leaky_san, &[], Path::new(""));
    assert!(
        seen.as_deref().is_some_and(|report| (report.contains("leak") || report.contains("Leak")) && !report.contains("could not be run")),
        "the leak check does not see a leak that is there, so it cannot be trusted: {seen:?}"
    );
}

/// The thread sanitizer tried on a C program that races on purpose: a check that does not see
/// that race, or cannot be built, must not let the programs on several threads pass.
fn race_check_sees_a_race(work: &Path) {
    let stem = format!("races-on-purpose-{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let (racy_c, racy) = (work.join(format!("{stem}.c")), work.join(&stem));
    std::fs::write(
        &racy_c,
        "#include <pthread.h>\n#include <stdio.h>\nstatic long count = 0;\nstatic void* add(void* p) { (void)p; for (int i = 0; i < 1000; i++) count++; return NULL; }\n\
         int main(void) { pthread_t a, b; pthread_create(&a, NULL, add, NULL); pthread_create(&b, NULL, add, NULL); pthread_join(a, NULL); pthread_join(b, NULL); printf(\"%ld\\n\", count); return 0; }\n",
    )
    .unwrap();
    let cc = std::process::Command::new("cc").args(["-std=c11", "-O1", "-g", "-fsanitize=thread", "-o"]).arg(&racy).arg(&racy_c).arg("-pthread").output().unwrap();
    assert!(cc.status.success(), "the C compiler cannot build a program under the thread sanitizer:\n{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&racy).output().unwrap();
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("ThreadSanitizer: data race"),
        "the thread sanitizer does not see a race that is there, so it cannot be trusted:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

/// Programs with modules. `tests/modules` holds a few modules (folders) and, next to them,
/// programs of one file that use them. A folder with a `main.sg` is a program of its own: it
/// is run as a folder, and so are its tests.
#[test]
fn modules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    // (what is run, with the test command, the expected output, the folder left out of paths)
    let mut runs: Vec<(PathBuf, bool, PathBuf, PathBuf)> = Vec::new();
    let dir = root.join("tests/modules");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().path()).collect();
    entries.push(root.join("examples/shop"));
    entries.push(root.join("examples/zlib"));
    entries.push(root.join("examples/sqlite"));
    entries.push(root.join("examples/curl"));
    entries.push(root.join("examples/headers"));
    entries.push(root.join("examples/shutdown"));
    entries.push(root.join("examples/queue"));
    entries.push(root.join("examples/calclib"));
    // The module of `examples/bare` that needs no machine: its tests.
    entries.push(root.join("examples/bare/log"));
    // Programs whose `sg.project` takes packages from `tests/packages/lib` (choice 1552).
    for entry in std::fs::read_dir(root.join("tests/packages")).unwrap() {
        entries.push(entry.unwrap().path());
    }
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|ext| ext == "sg") {
            runs.push((path.clone(), false, path.with_extension("out"), dir.clone()));
        } else if path.join("main.sg").exists() {
            let within = path.parent().unwrap().to_path_buf();
            runs.push((path.clone(), false, path.join("main.out"), within.clone()));
            runs.push((path.clone(), true, path.join("tests.out"), within));
        } else if path.join("tests.out").exists() {
            // A library has no `main`, only its tests.
            runs.push((path.clone(), true, path.join("tests.out"), path.parent().unwrap().to_path_buf()));
        }
    }
    assert!(runs.len() > 10);

    let failures: Vec<String> = in_parallel(&runs, |(path, tests, golden, within)| {
        let actual = run_program(path, *tests, within);
        if update {
            write_golden(golden, &actual);
            return None;
        }
        let expected = std::fs::read_to_string(golden_of(golden)).unwrap_or_default();
        (actual != expected).then(|| format!("--- {}\nexpected:\n{expected}\nactual:\n{actual}", golden.strip_prefix(root).unwrap().display()))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{} program(s) differ:\n{}", failures.len(), failures.join("\n"));
}

/// What a program asks of the C compiler's own library when it is not optimised, as `sg build`
/// compiles a debug build: nothing of 128 bits (`__udivti3` and its kin), which Windows does not
/// link (the C compiler's library is not given to the linker there). Each program of one file is
/// compiled into an object, its undefined names read; on every system, so that what would break
/// Windows is seen where the code is written.
#[test]
fn needs_nothing_of_128_bits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("unoptimised");
    std::fs::create_dir_all(&work).unwrap();
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["examples", "tests/cases", "tests/release", "bench"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "sg") {
                files.push(path);
            }
        }
    }
    files.sort();
    let nm = match cfg!(windows) {
        true => sg::cc::compiler().ok().and_then(|cc| Path::new(&cc).parent().map(|dir| dir.join("llvm-nm.exe"))).filter(|path| path.exists()).map_or_else(|| "llvm-nm".into(), PathBuf::into_os_string),
        false => std::ffi::OsString::from("nm"),
    };
    // For each program: whether it was built, and what it asks for that it should not.
    let done = in_parallel(&files, |path| {
        let mut failures = Vec::new();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let release = path.parent().is_some_and(|dir| dir.ends_with("release"));
        let Ok(code) = sg::emit_c(&std::fs::read_to_string(path).unwrap(), &name, !release) else { return (false, failures) };
        let stem = format!("{}-{}", path.parent().unwrap().file_name().unwrap().to_string_lossy(), path.file_stem().unwrap().to_string_lossy());
        let (c_file, object) = (work.join(format!("{stem}.c")), work.join(format!("{stem}.o")));
        std::fs::write(&c_file, code).unwrap();
        let made = c_command().args(["-std=c11", "-O0", "-w", "-c", "-o"]).arg(&object).args(c_input(&c_file)).output().unwrap();
        if !made.status.success() {
            failures.push(format!("{name}: {}", String::from_utf8_lossy(&made.stderr)));
            return (false, failures);
        }
        let listed = std::process::Command::new(&nm).arg("-u").arg(&object).output().unwrap();
        assert!(listed.status.success(), "nm: {}", String::from_utf8_lossy(&listed.stderr));
        for line in String::from_utf8_lossy(&listed.stdout).lines() {
            let wanted = line.split_whitespace().last().unwrap_or_default();
            if ["ti3", "ti4", "mulodi4"].iter().any(|end| wanted.ends_with(end)) {
                failures.push(format!("{name} asks the C compiler's library for `{wanted}`"));
            }
        }
        (true, failures)
    });
    let built = done.iter().filter(|(built, _)| *built).count();
    let failures: Vec<String> = done.into_iter().flat_map(|(_, failures)| failures).collect();
    assert!(built > 250, "only {built} programs were compiled");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn golden() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["examples", "tests/cases"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "sg") {
                files.push(path);
            }
        }
    }
    files.sort();
    files.extend(package_cases());
    assert!(!files.is_empty());

    // Each program runs with numbers, truths and characters kept as their bytes, and again
    // with a cell for each item: the two give the same answers (choice 2662).
    for cells in [false, true] {
        if cells && update {
            break;
        }
        CELLS_ALONE.store(cells, std::sync::atomic::Ordering::Relaxed);
        sg::interp::keep_items_as_bytes(!cells);
        let failures: Vec<String> = in_parallel(&files, |path| {
            let actual = run_file(path);
            let golden = path.with_extension("out");
            if update {
                write_golden(&golden, &actual);
                return None;
            }
            let expected = std::fs::read_to_string(golden_of(&golden)).unwrap_or_default();
            (actual != expected).then(|| format!("--- {}\nexpected:\n{expected}\nactual:\n{actual}", path.strip_prefix(root).unwrap_or(path).display()))
        })
        .into_iter()
        .flatten()
        .collect();
        sg::interp::keep_items_as_bytes(true);
        CELLS_ALONE.store(false, std::sync::atomic::Ordering::Relaxed);
        let kept = if cells { "a cell for each item" } else { "numbers kept as their bytes" };
        assert!(failures.is_empty(), "{} file(s) differ, with {kept}:\n{}", failures.len(), failures.join("\n"));
    }
}

/// The programs here that the checker takes and the back end gives no C for, each with why: the
/// interpreter alone runs them. Short, and written, so that a program cannot stop being compiled
/// unseen: one the back end refuses that is not here fails the test, and so does one that is here
/// and is compiled.
const NOT_COMPILED: &[(&str, &str)] = &[("panic_array_no_memory.sg", "an array too big for the memory: no stack holds it, and `sg build` says so (choice 1346)")];

/// What the back end says of an `extern` block none of whose libraries this machine has.
const NO_LIBRARY: &str = "none of the libraries this `extern` block names was found";

/// What became of a program the back end gave no C for (`told` is what it said): nothing to tell
/// when the checker refuses it too (its `.out` is that error), `true` when it is written in
/// `NOT_COMPILED`, and else what the test fails with. A program that calls a library this
/// machine does not have (zlib and curl on Windows) is not the back end's to compile here: it is
/// passed over, and named.
fn not_compiled(name: &str, sources: &sg::Sources, tests: bool, told: &sg::diag::Diags) -> Result<bool, String> {
    if !sg::is_checked(sources, tests) {
        return Ok(false);
    }
    if told.first().msg.starts_with(NO_LIBRARY) {
        eprintln!("{name}: not compiled on this machine: {}", told.first().msg);
        return Ok(false);
    }
    if NOT_COMPILED.iter().any(|(known, _)| *known == name) {
        return Ok(true);
    }
    Err(format!("--- {name}: the checker takes it and the back end gives no C for it, and it is not in `NOT_COMPILED`\n{}", told.first().msg))
}

/// A program that calls a library no machine has is given no C, and the test of compiled programs
/// passes it over as it does the programs of zlib and curl where those are not installed, where
/// one given no C for another reason, and not written in `NOT_COMPILED`, fails it.
#[test]
fn a_library_this_machine_lacks_is_passed_over() {
    let name = "error_extern_none_found.sg";
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases").join(name)).unwrap();
    let sources = sg::Sources::single(&text, name);
    let told = sg::emit_c_sources(&sources, true).expect_err("no machine has the libraries it names");
    assert!(told.first().msg.starts_with(NO_LIBRARY), "{}", told.first().msg);
    assert_eq!(not_compiled(name, &sources, false, &told), Ok(false));
    let other = sg::Sources::single(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/panic_array_no_memory.sg")).unwrap(), "other.sg");
    let told = sg::emit_c_sources(&other, true).expect_err("an array no stack holds");
    assert!(not_compiled("other.sg", &other, false, &told).is_err());
}

/// What a program that was compiled fails with when it is written in `NOT_COMPILED`.
fn compiled_after_all(name: &str) -> Option<String> {
    let (_, why) = NOT_COMPILED.iter().find(|(known, _)| *known == name)?;
    Some(format!("--- {name}: it is compiled now, and `NOT_COMPILED` says it is not ({why}): take it out of the list"))
}

/// The back end: every program it can compile must print what the interpreter prints, and
/// panic with the same message (a debug build). The programs in `tests/release` are built as
/// release builds and compared with their own `.out` files: there overflow wraps. A program the
/// checker refuses is passed over; one the back end gives no C for is passed over only if it is
/// written in `NOT_COMPILED`, and is named when the test ends.
///
/// Every compiled program is then run once more to see that it freed everything it took: a
/// value left behind on an early way out is read by nothing and freed by nothing, so neither
/// the output nor the sanitizers show it. Before that the leak check is tried on a C program
/// that leaks on purpose; if it does not see that leak, the test fails instead of passing
/// with a check that checks nothing.
#[test]
fn compiled() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(error) = sg::cc::compiler() {
        panic!("{error}: the back end cannot be tested");
    }
    let work = root.join("target").join("compiled");
    std::fs::create_dir_all(&work).unwrap();
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["examples", "tests/cases", "tests/release"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else { continue };
        for entry in entries {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".sg") && !name.starts_with("tests_") {
                files.push(path);
            }
        }
    }
    files.sort();
    // The programs that test the official packages.
    files.extend(package_cases().into_iter().filter(|path| !path.file_name().unwrap().to_string_lossy().starts_with("tests_")));
    // Programs with modules: the programs of one file next to the modules, and the folders
    // that are programs.
    let modules = root.join("tests/modules");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&modules).unwrap().map(|entry| entry.unwrap().path()).collect();
    programs.push(root.join("examples/shop"));
    programs.push(root.join("examples/zlib"));
    programs.push(root.join("examples/sqlite"));
    programs.push(root.join("examples/curl"));
    programs.push(root.join("examples/headers"));
    programs.push(root.join("examples/shutdown"));
    programs.push(root.join("examples/queue"));
    programs.sort();
    programs.retain(|path| path.extension().is_some_and(|ext| ext == "sg") || path.join("main.sg").exists());
    let total = files.len() + programs.len();
    files.extend(programs);

    // `SG_NO_SANITIZERS=1` skips the second, slower build of every program.
    let sanitizers = std::env::var_os("SG_NO_SANITIZERS").is_none();
    // What became of one program.
    #[derive(Default)]
    struct Done {
        failures: Vec<String>,
        compiled: bool,
        sanitized: bool,
        raced: bool,
        // On several threads, and ran without the thread sanitizer, which Windows has not.
        unraced: bool,
        ended_in_panic: bool,
        ended_by_signal: bool,
        leak_free_counted: bool,
        // To be looked at for leaks: the name, the program, the program under the sanitizers,
        // its command line and the file of its input.
        to_look_at: Option<(String, PathBuf, PathBuf, Vec<String>, PathBuf)>,
        // The back end gave no C for it, as `NOT_COMPILED` says.
        not_compiled: Option<String>,
    }
    // The thread sanitizer has to see a race that is there before it is trusted.
    if sanitizers && !cfg!(windows) {
        race_check_sees_a_race(&work);
    }
    // Each program is built and run in a folder of its own, several at a time.
    let done = in_parallel(&files, |path| {
        let mut done = Done::default();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Deep recursion: both say so when their stack of 1 GB is full, the interpreter naming
        // the call and its line, compiled code neither (choices 1815, 1821 and 1823, tested in
        // `cli.rs`). (An array too big for the memory, of `panic_array_no_memory`, is refused by
        // `sg build`: no stack holds it, choice 1346.)
        if name == "panic_stack_overflow.sg" {
            return done;
        }
        // The interpreter checks every read and write of raw memory against the blocks of
        // `Memory.allocate`; compiled code checks nothing there (it is written inside `unsafe`),
        // and leaves it to the sanitizers.
        if name.starts_with("panic_unsafe_") {
            return done;
        }
        // A library that is not there: the interpreter says so before the program runs, and the
        // C compiler would refuse to link it; where a block names several and none is there, the
        // back end says so itself.
        if name == "error_extern_no_library.sg" || name == "error_extern_none_found.sg" {
            return done;
        }
        // In `tests/release` the build is a release build: overflow wraps.
        let release = path.parent().is_some_and(|dir| dir.ends_with("release"));
        // A program with modules is read from its folder; the folder it is in is left out of
        // the paths in its panic messages, as in the `modules` test.
        let with_modules = path.is_dir() || path.starts_with(&modules) || in_package(path);
        let (sources, golden, within) = match with_modules {
            true => {
                let golden = if path.is_dir() { path.join("main.out") } else { path.with_extension("out") };
                let within = if in_package(path) { packages_root() } else { path.parent().unwrap().to_path_buf() };
                (sg::load(path, false).unwrap(), golden, format!("{}/", within.display()))
            }
            false => (sg::Sources::single(&std::fs::read_to_string(path).unwrap(), &name), path.with_extension("out"), String::new()),
        };
        // A program the checker rejects, or one of `NOT_COMPILED`.
        let code = match sg::emit_c_sources(&sources, with_modules || !release) {
            Ok(code) => code,
            Err(told) => {
                match not_compiled(&name, &sources, false, &told) {
                    Ok(known) => done.not_compiled = known.then(|| name.clone()),
                    Err(failure) => done.failures.push(failure),
                }
                return done;
            }
        };
        done.failures.extend(compiled_after_all(&name));
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let stem = if in_package(path) { format!("package-{stem}") } else if with_modules { format!("modules-{stem}") } else { stem };
        let (c_file, binary) = (work.join(format!("{stem}.c")), program_at(&work, &stem));
        // A program with tasks or `locked` values runs on several threads, and so does one that
        // listens for signals (their relay is a thread).
        let threads = code.contains("#define SG_THREADS 1") || code.contains("#define SG_SIGNALS_ASYNC");
        std::fs::write(&c_file, &code).unwrap();
        let cc = c_command().args(["-std=c11", "-O1", "-ffp-contract=off"]).args(warnings(&stem)).arg("-o").arg(&binary).args(c_input(&c_file)).args(libraries_of(&code, &binary)).args(system_libs(&work)).output().unwrap();
        if !cc.status.success() {
            done.failures.push(format!("--- {name}: the C compiler rejected it\n{}", String::from_utf8_lossy(&cc.stderr)));
            return done;
        }
        let given = given(path, &work.join("io").join(&stem));
        // Each run starts with an empty folder, so a file one run made is not there for the next.
        let run_given = |binary: &Path| {
            let _ = std::fs::remove_dir_all(&given.dir);
            std::fs::create_dir_all(&given.dir).unwrap();
            // Leaks are looked at on their own below (Linux's address sanitizer would look at
            // the end of every run and add its report to the output).
            let mut child = default_signals(&mut std::process::Command::new(binary))
                .args(&given.args)
                .env("ASAN_OPTIONS", "detect_leaks=0")
                .env("PATH", tool_path())
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            let input = given.input.clone();
            let feeding = std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&input);
            });
            let run = wait_within(child, &binary.display().to_string());
            feeding.join().unwrap();
            run
        };
        let run = run_given(&binary);
        let shown = |run: &std::process::Output| {
            let text = format!("{}{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr), exit_line(run.status.code()));
            let text = text.replace(&given.dir.display().to_string(), "{dir}");
            let text = log_times(&with_slashes(&text));
            if within.is_empty() { text } else { text.replace(&within, "").replace(&within.replace('\\', "/"), "") }
        };
        let actual = shown(&run);
        if release && std::env::var_os("UPDATE_GOLDEN").is_some() {
            write_golden(&golden, &actual);
        }
        let expected = std::fs::read_to_string(golden_of(&golden)).unwrap_or_default();
        // Tasks that print in compiled code do so in an order of their own: where the program
        // says so in its `.unordered` file, the lines are compared in any order.
        let unordered = path.with_extension("unordered").exists();
        let same = |actual: &str| match unordered {
            true => {
                let lines = |text: &str| {
                    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
                    lines.sort();
                    lines
                };
                lines(actual) == lines(&expected)
            }
            false => actual == expected,
        };
        if !same(&actual) {
            done.failures.push(format!("--- {name}\nexpected:\n{expected}\nactual:\n{actual}"));
        }
        done.compiled = true;

        // The same C again under the address and undefined-behaviour sanitizers: a use after
        // free, a double free or a read outside a buffer would stop the program here.
        if sanitizers {
            let checked_binary = program_at(&work, &format!("{stem}-san"));
            let cc = c_command()
                .args(["-std=c11", "-O1", "-g", "-ffp-contract=off"])
                .args(sanitizer_flags(&work))
                .arg("-o")
                .arg(&checked_binary)
                .args(c_input(&c_file))
                .args(libraries_of(&code, &checked_binary))
                .args(system_libs(&work))
                .output()
                .unwrap();
            if cc.status.success() {
                let run = run_given(&checked_binary);
                let actual = shown(&run);
                if !same(&actual) {
                    done.failures.push(format!("--- {name}, under the sanitizers\nexpected:\n{expected}\nactual:\n{actual}"));
                }
                done.sanitized = true;
                // A panic does not unwind (the row "Copy and cleanup"): what the program owned
                // is given back by the system, not freed, so it is not looked at for leaks.
                // Whether a pointer to it is still in a register when the process ends is up to
                // the C compiler, and a leak tool would judge that.
                // One that a signal ended did not end at all, as far as its memory goes.
                // A panic that ended a task of a group alone unwound it, and the program went on
                // to its end, so what it owned is looked at as any other's (choice 2619).
                let unwound = ["panic_task_group_alone", "panic_task_group_interface"].iter().any(|alone| name.starts_with(alone));
                if String::from_utf8_lossy(&run.stderr).lines().any(|line| line.starts_with("panic: ")) && !unwound {
                    done.ended_in_panic = true;
                } else if run.status.code().is_none() {
                    done.ended_by_signal = true;
                } else if cfg!(windows) {
                    // No LeakSanitizer on Windows: the count of blocks of the debug build looked
                    // (`leak:` in the output, compared above).
                    done.leak_free_counted = true;
                } else {
                    done.to_look_at = Some((name.clone(), binary.clone(), checked_binary, given.args.clone(), path.with_extension("in")));
                }
            } else {
                done.failures.push(format!("--- {name}: the C compiler rejected it under the sanitizers\n{}", String::from_utf8_lossy(&cc.stderr)));
            }
        }

        // A program on several threads once more under the thread sanitizer: two threads that
        // reach the same memory without a lock between them would stop it here. Windows has no
        // thread sanitizer: what was not checked there is counted, and said below.
        if sanitizers && threads && cfg!(windows) {
            done.unraced = true;
        } else if sanitizers && threads {
            let raced_binary = program_at(&work, &format!("{stem}-tsan"));
            let cc = c_command()
                .args(["-std=c11", "-O1", "-g", "-ffp-contract=off", "-fsanitize=thread", "-o"])
                .arg(&raced_binary)
                .args(c_input(&c_file))
                .args(libraries_of(&code, &raced_binary))
                .arg("-lm")
                .arg("-pthread")
                .output()
                .unwrap();
            if cc.status.success() {
                let run = run_given(&raced_binary);
                let actual = shown(&run);
                if !same(&actual) {
                    done.failures.push(format!("--- {name}, under the thread sanitizer\nexpected:\n{expected}\nactual:\n{actual}"));
                }
                done.raced = true;
            } else {
                done.failures.push(format!("--- {name}: the C compiler rejected it under the thread sanitizer\n{}", String::from_utf8_lossy(&cc.stderr)));
            }
        }
        done
    });
    let mut failures = Vec::new();
    let (mut compiled, mut sanitized, mut raced, mut unraced) = (0, 0, 0, 0);
    let (mut ended_in_panic, mut ended_by_signal, mut leak_free_counted) = (0, 0, 0);
    let (mut built, mut not_compiled) = (Vec::new(), Vec::new());
    for done in done {
        failures.extend(done.failures);
        not_compiled.extend(done.not_compiled);
        compiled += usize::from(done.compiled);
        sanitized += usize::from(done.sanitized);
        raced += usize::from(done.raced);
        unraced += usize::from(done.unraced);
        ended_in_panic += usize::from(done.ended_in_panic);
        ended_by_signal += usize::from(done.ended_by_signal);
        leak_free_counted += usize::from(done.leak_free_counted);
        built.extend(done.to_look_at);
    }

    // Leaks. First the check itself: it has to see a leak that is there.
    let mut leak_free = leak_free_counted;
    if sanitizers && cfg!(windows) {
        eprintln!("leaks: looked at by the count of blocks of each debug build (LeakSanitizer is not on Windows)");
        eprintln!("thread sanitizer: not on Windows; {unraced} program(s) on several threads ran without it");
    }
    if sanitizers && !cfg!(windows) {
        leak_check_sees_a_leak(&work);

        // Then every program, several at a time.
        let found: Vec<String> = in_parallel(&built, |(name, plain, checked, args, input)| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            left_behind(plain, checked, &args, input).map(|report| format!("--- {name}: memory was left behind\n{report}"))
        })
        .into_iter()
        .flatten()
        .collect();
        leak_free = built.len() - found.len();
        failures.extend(found);
    } else if !sanitizers {
        eprintln!("SG_NO_SANITIZERS is set: the compiled programs were NOT run under the sanitizers and NOT looked at for leaks");
    }
    assert!(failures.is_empty(), "{} compiled program(s) differ:\n{}", failures.len(), failures.join("\n"));
    // The list names what is there: a program of it that is gone, or that the checker refuses
    // now, is taken out (the programs of tests are looked at by `compiled_tests`).
    for (known, _) in NOT_COMPILED.iter().filter(|(known, _)| !known.starts_with("tests_")) {
        assert!(not_compiled.iter().any(|name| name == known), "`NOT_COMPILED` names {known}, and no program the back end gave no C for has that name");
    }
    assert!(compiled >= 10, "only {compiled} programs were compiled: the back end skips too much");
    assert!(
        !sanitizers || leak_free + ended_in_panic + ended_by_signal == compiled,
        "only {leak_free} of {compiled} compiled programs were looked at for leaks ({ended_in_panic} ended in a panic, {ended_by_signal} by a signal)"
    );
    assert!(!sanitizers || raced > 0 || cfg!(windows), "no program on several threads ran under the thread sanitizer");
    eprintln!("{} program(s) the checker takes were given no C, as `NOT_COMPILED` says: {}", not_compiled.len(), not_compiled.join(", "));
    eprintln!(
        "{compiled} of {total} programs compiled through C and gave the same output; {sanitized} also ran clean under the sanitizers, {raced} on several threads under the thread sanitizer; {leak_free} of those that did not end in a panic or by a signal left no memory behind ({ended_in_panic} ended in a panic, {ended_by_signal} by a signal)"
    );
}

/// Compiled code reads the input the async way on a thread of input and output, so a task that
/// waits for a line holds no thread of the pool (the interpreter holds every task meanwhile, so
/// this is a test of compiled code alone). Sixty-four tasks wait for a line each, more than the
/// pool has threads, and a task that only waits for a delay still runs: its line on the standard
/// error is looked for before any input is given.
#[test]
fn compiled_input_waits_alone() {
    const PROGRAM: &str = r#"
async Result<long, IoError> one() {
    var line = ""
    _ = try await Stdin.readLineAsync(ref line)
    return Ok(line.length())
}

async Result<long, IoError> readers(int depth) {
    if depth == 0 {
        return await one()
    }
    var left = readers(depth - 1)
    var right = readers(depth - 1)
    long sum = try await left
    sum += try await right
    return Ok(sum)
}

async void tick() {
    await Task.delay(20)
    printError("tick")
}

async Result<void, IoError> main() {
    var ticking = tick()
    var lines = readers(6)
    await ticking
    print(try await lines)
    return Ok()
}
"#;
    use std::io::{BufRead, Write};
    let binary = build_compiled(PROGRAM, "input-waits-alone");
    let mut child = std::process::Command::new(&binary)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let errors = child.stderr.take().unwrap();
    let (send, lines) = std::sync::mpsc::channel();
    let reading = std::thread::spawn(move || {
        for line in std::io::BufReader::new(errors).lines() {
            let _ = send.send(line.unwrap());
        }
    });
    let first = lines.recv_timeout(std::time::Duration::from_secs(10));
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all("ab\n".repeat(64).as_bytes()).unwrap();
    drop(stdin);
    let run = child.wait_with_output().unwrap();
    reading.join().unwrap();
    assert_eq!(first.as_deref(), Ok("tick"), "the task that waits for a delay did not run while the others waited for the input");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "128\n");
    assert!(run.status.success());
}

/// A token ends a wait for a line of the input at once, and the line that comes later is not
/// lost: the next read gets it. The input is a pipe that is written only once the cancel has
/// been seen on the standard error, in compiled code and in the interpreter alike.
const INPUT_CANCEL: &str = r#"
async Result<void, IoError> main() {
    var line = ""
    var soon = CancellationSource.after(50)
    match await Stdin.readLineAsync(ref line, read soon.token()) {
        Ok(more) => printError($"early: {more} {line}")
        Error(cause) => printError($"first: {cause}")
    }
    var more = try await Stdin.readLineAsync(ref line)
    print($"then: {more} {line}")
    return Ok()
}
"#;

/// Waits for the first line on `errors`, then writes `late\n` into `input` and lets it go.
fn feed_after_cancel(errors: impl std::io::Read + Send + 'static, mut input: impl std::io::Write) -> Result<String, std::sync::mpsc::RecvTimeoutError> {
    use std::io::BufRead;
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(errors).lines() {
            let Ok(line) = line else { break };
            let _ = send.send(line);
        }
    });
    let first = lines.recv_timeout(std::time::Duration::from_secs(10));
    let _ = input.write_all(b"late\n");
    first
}

/// A program of one file compiled into `target/compiled` as `stem`, held to the warnings.
/// A task that keeps its thread of the pool for long does not hold up the sockets on that thread's
/// loop of the network: the clock's thread looks at a loop nobody has looked at for a while, and
/// another thread runs the task it wakes (choice 1711). `hold` waits once on a shared datagram
/// socket, which puts the socket on the loop of its thread, and then keeps that thread until `hear`
/// has had a second datagram on the same socket; were nobody to look at that loop, the program
/// would never end. A pool of two threads; compiled code alone, since the interpreter runs every
/// task on one thread.
#[test]
fn compiled_long_task_leaves_its_loop() {
    const PROGRAM: &str = r#"
struct Flag {
    bool holding
    bool heard
}

bool isHolding(shared locked Flag flag) {
    lock flag as f {
        return f.holding
    }
}

bool isHeard(shared locked Flag flag) {
    lock flag as f {
        return f.heard
    }
}

async Result<nint, IoError> hold(shared UdpSocket socket, shared locked Flag flag) {
    var buffer = byte[64]
    var got = try await socket.receiveFromAsync(ref buffer)
    lock flag as f {
        f.holding = true
    }
    while !isHeard(share flag) {
        Atomic.spinLoop()
    }
    return Ok(got.count)
}

async Result<nint, IoError> hear(shared UdpSocket socket, shared locked Flag flag) {
    var buffer = byte[64]
    var got = try await socket.receiveFromAsync(ref buffer)
    lock flag as f {
        f.heard = true
    }
    return Ok(got.count)
}

async Result<void, IoError> main() {
    var flag = new shared locked Flag { holding = false, heard = false }
    var server = new shared (try UdpSocket.bind("127.0.0.1:0"))
    var to = server.localAddress()
    var client = try UdpSocket.bind("127.0.0.1:0")
    var holder = hold(share server, share flag)
    await Task.delay(10)
    try await client.sendToAsync("one".asBytes(), to)
    while !isHolding(share flag) {
        await Task.delay(1)
    }
    var hearer = hear(share server, share flag)
    await Task.delay(10)
    try await client.sendToAsync("second".asBytes(), to)
    var heard = try await hearer
    var held = try await holder
    print($"heard {heard} bytes while a task held its thread with {held}")
    return Ok()
}
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("compiled");
    std::fs::create_dir_all(&work).unwrap();
    let stem = "long-task-leaves-its-loop";
    let (c_file, binary) = (work.join(format!("{stem}.c")), program_at(&work, stem));
    std::fs::write(&c_file, sg::emit_c(PROGRAM, &format!("{stem}.sg"), true).unwrap()).unwrap();
    let cc = c_command().args(["-std=c11", "-O1", "-DSG_POOL_MOST=2"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "the C compiler rejected {stem}:\n{}", String::from_utf8_lossy(&cc.stderr));
    let mut child = std::process::Command::new(&binary).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            panic!("{stem} still ran after 20 seconds: the sockets of a thread busy with one task were not looked at");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take().unwrap(), &mut out).unwrap();
    assert!(status.success(), "{stem} failed: {out}");
    assert_eq!(out, "heard 6 bytes while a task held its thread with 3\n");
}

fn build_compiled(source: &str, stem: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("compiled");
    std::fs::create_dir_all(&work).unwrap();
    let (c_file, binary) = (work.join(format!("{stem}.c")), program_at(&work, stem));
    std::fs::write(&c_file, sg::emit_c(source, &format!("{stem}.sg"), true).unwrap()).unwrap();
    let cc = c_command().args(["-std=c11", "-O1"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "the C compiler rejected {stem}:\n{}", String::from_utf8_lossy(&cc.stderr));
    binary
}

#[test]
fn compiled_input_cancel() {
    let binary = build_compiled(INPUT_CANCEL, "input-cancel");
    let mut child = std::process::Command::new(&binary)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let errors = child.stderr.take().unwrap();
    let stdin = child.stdin.take().unwrap();
    let first = feed_after_cancel(errors, stdin);
    let run = child.wait_with_output().unwrap();
    assert_eq!(first.as_deref(), Ok("first: cancelled"));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "then: true late\n");
    assert!(run.status.success());
}

#[test]
fn interpreted_input_cancel() {
    let (input, mut feeder) = std::io::pipe().unwrap();
    let (errors, mut err) = std::io::pipe().unwrap();
    let running = std::thread::spawn(move || {
        let mut out = Vec::new();
        let world = sg::World { args: Vec::new(), input: Box::new(input), input_is_terminal: false, input_waits: true, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
        let result = sg::run_sources_in(&sg::Sources::single(INPUT_CANCEL, ""), &mut out, world);
        (result.is_ok(), String::from_utf8(out).unwrap())
    });
    let first = feed_after_cancel(errors, &mut feeder);
    drop(feeder);
    let (ok, out) = running.join().unwrap();
    assert_eq!(first.as_deref(), Ok("first: cancelled"));
    assert_eq!(out, "then: true late\n");
    assert!(ok);
}

/// Async programs on the network, on processes and on threads, compiled with a pool of one
/// thread and of two (`SG_POOL_MOST`, which no program sets): the thread that waits on the loop
/// of the network is then soon the only one, and a task that a thread outside the pool wakes
/// meanwhile has to wake the loop to run; and a thousand tasks woken at once fill the queue of a
/// thread (`ok_pool_queues`). Under the thread sanitizer when it is there. Then once more
/// with the pauses of `-DSG_PAUSE_WAKES` (see `ok_wake_races`), under the thread sanitizer and
/// under the address sanitizer: a task freed while the thread that ended its wait still wakes
/// it is seen there.
#[test]
fn compiled_small_pools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(error) = sg::cc::compiler() {
        panic!("{error}: the back end cannot be tested");
    }
    let work = root.join("target").join("compiled-pools");
    std::fs::create_dir_all(&work).unwrap();
    let sanitizers = std::env::var_os("SG_NO_SANITIZERS").is_none();
    let stems = ["ok_net_wakes_from_thread", "ok_pool_queues", "ok_net_echo", "ok_net_cancel", "ok_net_slots", "ok_udp_async", "ok_async_results", "ok_process_async", "ok_process_cancel", "ok_wake_races", "ok_lock_when_async", "ok_channel_async", "ok_select_async"];
    // (the program, the most threads of the pool, the pauses, the address sanitizer in place of the thread one)
    let mut builds = Vec::new();
    for stem in stems {
        let source = std::fs::read_to_string(root.join("tests/cases").join(format!("{stem}.sg"))).unwrap();
        std::fs::write(work.join(format!("{stem}.c")), sg::emit_c(&source, &format!("{stem}.sg"), true).unwrap()).unwrap();
        for (most, paused, address) in [(1, false, false), (2, false, false), (2, true, false), (2, true, true)] {
            if paused && !sanitizers {
                continue;
            }
            builds.push((stem, most, paused, address));
        }
    }
    let failures: Vec<String> = in_parallel(&builds, |&(stem, most, paused, address)| {
        let expected = std::fs::read_to_string(root.join("tests/cases").join(format!("{stem}.out"))).unwrap();
        let c_file = work.join(format!("{stem}.c"));
        let label = format!("{stem}-{most}{}{}", if paused { "-paused" } else { "" }, if address { "-address" } else { "" });
        let binary = program_at(&work, &label);
        let mut cc = c_command();
        cc.args(["-std=c11", "-O1", "-g"]).arg(format!("-DSG_POOL_MOST={most}"));
        if paused {
            cc.arg("-DSG_PAUSE_WAKES");
        }
        // As in `compiled`, the thread sanitizer's build is not held to the warnings: gcc warns
        // that it does not follow `atomic_thread_fence`, which the counts of `shared` use.
        // Windows has no thread sanitizer: there the others look.
        if sanitizers && (cfg!(windows) || address) {
            cc.args(sanitizer_flags(&work));
        } else if sanitizers {
            cc.arg("-fsanitize=thread");
        } else {
            cc.args(warnings(stem));
        }
        let built = cc.arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(built.status.success(), "the C compiler rejected {stem}:\n{}", String::from_utf8_lossy(&built.stderr));
        let run = output_within(std::process::Command::new(&binary).current_dir(&work).env("PATH", tool_path()), &label);
        let actual = format!("{}{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr), exit_line(run.status.code()));
        (actual != expected).then(|| format!("--- {label}\nexpected:\n{expected}\nactual:\n{actual}"))
    })
    .into_iter()
    .flatten()
    .collect();
    if sanitizers && cfg!(windows) {
        eprintln!("thread sanitizer: not on Windows; the programs of small pools ran under the others");
    }
    assert!(failures.is_empty(), "{} program(s) differ:\n{}", failures.len(), failures.join("\n"));
}

/// A source made with `after` let go while the clock cancels it (`tests/clock/let_go.sg`), with
/// the pauses of `-DSG_PAUSE_WAKES`, under the address sanitizer and the thread sanitizer: the
/// clock waits between taking the source off and cancelling it, and the program lets the source
/// go there, in every round. The two then agree on which of them frees it, and it is freed once
/// and read by neither after that. Compiled only: the interpreter's clock cancels a source when a
/// task waits, not while a loop looks at it.
#[test]
fn compiled_source_let_go_as_it_fires() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(error) = sg::cc::compiler() {
        panic!("{error}: the back end cannot be tested");
    }
    let work = root.join("target").join("compiled-clock");
    std::fs::create_dir_all(&work).unwrap();
    let source = std::fs::read_to_string(root.join("tests/clock/let_go.sg")).unwrap();
    let c_file = work.join("let_go.c");
    std::fs::write(&c_file, sg::emit_c(&source, "let_go.sg", true).unwrap()).unwrap();
    let sanitizers = std::env::var_os("SG_NO_SANITIZERS").is_none();
    // (the label, the flags of the sanitizer)
    let mut builds: Vec<(&str, Vec<String>)> = vec![("plain", Vec::new())];
    if sanitizers {
        builds.push(("paused-address", sanitizer_flags(&work)));
        if !cfg!(windows) {
            builds.push(("paused-thread", vec!["-fsanitize=thread".to_string()]));
        }
    }
    let failures: Vec<String> = in_parallel(&builds, |(label, flags)| {
        let binary = program_at(&work, &format!("let_go-{label}"));
        let mut cc = c_command();
        cc.args(["-std=c11", "-O1", "-g"]);
        if label.starts_with("paused") {
            cc.arg("-DSG_PAUSE_WAKES");
        }
        let built = cc.args(flags).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(built.status.success(), "the C compiler rejected let_go.sg ({label}):\n{}", String::from_utf8_lossy(&built.stderr));
        let run = output_within(&mut std::process::Command::new(&binary), &format!("let_go-{label}"));
        let actual = format!("{}{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr), exit_line(run.status.code()));
        (actual != "20 rounds\ndone\n").then(|| format!("--- let_go ({label})\n{actual}"))
    })
    .into_iter()
    .flatten()
    .collect();
    if sanitizers && cfg!(windows) {
        eprintln!("thread sanitizer: not on Windows; the source let go as it fires ran under the others");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `makeUnique` beside tasks that look at the value and own it (`ok_shared_make_unique_tasks`),
/// with the moment in which it counts the owners held open (`SG_ALONE_WAIT` turns of the other
/// threads): one that looked could become an owner in it and let its look go, and an owner make a
/// new look. Counted in two steps, or with a new look not waiting for the count, the value was
/// changed under a reader or freed while owned, which the address sanitizer stops at.
#[test]
fn compiled_make_unique_with_the_count_held() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(error) = sg::cc::compiler() {
        panic!("{error}: the back end cannot be tested");
    }
    let work = root.join("target").join("compiled-alone");
    std::fs::create_dir_all(&work).unwrap();
    let case = root.join("tests/cases/ok_shared_make_unique_tasks.sg");
    let expected = std::fs::read_to_string(case.with_extension("out")).unwrap();
    let c_file = work.join("alone.c");
    std::fs::write(&c_file, sg::emit_c(&std::fs::read_to_string(&case).unwrap(), "alone.sg", true).unwrap()).unwrap();
    let sanitizers = std::env::var_os("SG_NO_SANITIZERS").is_none();
    // (the label, the flags of the sanitizer)
    let mut builds: Vec<(&str, Vec<String>)> = vec![("held", Vec::new())];
    if sanitizers {
        builds.push(("held-address", sanitizer_flags(&work)));
        if !cfg!(windows) {
            builds.push(("held-thread", vec!["-fsanitize=thread".to_string()]));
        }
    }
    let failures: Vec<String> = in_parallel(&builds, |(label, flags)| {
        let binary = program_at(&work, &format!("alone-{label}"));
        let mut cc = c_command();
        cc.args(["-std=c11", "-O1", "-g", "-DSG_ALONE_WAIT=50"]);
        let built = cc.args(flags).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(built.status.success(), "the C compiler rejected ok_shared_make_unique_tasks.sg ({label}):\n{}", String::from_utf8_lossy(&built.stderr));
        let run = output_within(&mut std::process::Command::new(&binary), &format!("alone-{label}"));
        let actual = format!("{}{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr), exit_line(run.status.code()));
        (actual != expected).then(|| format!("--- makeUnique with the count held ({label})\n{actual}"))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The test command on compiled code. Every program of tests is built into the program that
/// runs its `test` blocks, each in a process of its own, and what that program writes is
/// compared with what the test command of the interpreter writes: the same `.out` files. It
/// is run again under the sanitizers, and every test that passes is run once more on its own
/// (`--only N`) to see that it left no memory behind; a test that fails stops where it is and
/// frees nothing.
#[test]
fn compiled_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(error) = sg::cc::compiler() {
        panic!("{error}: the back end cannot be tested");
    }
    let work = root.join("target").join("compiled-tests");
    std::fs::create_dir_all(&work).unwrap();
    // (what is tested, the expected output, the folder left out of the paths)
    let mut programs: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    for dir in ["examples", "tests/cases"] {
        let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(dir)).unwrap().map(|entry| entry.unwrap().path()).collect();
        files.sort();
        for path in files {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with("tests_") && name.ends_with(".sg") {
                programs.push((path.clone(), path.with_extension("out"), String::new()));
            }
        }
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(root.join("tests/modules")).unwrap().map(|entry| entry.unwrap().path()).collect();
    folders.push(root.join("examples/shop"));
    folders.push(root.join("examples/zlib"));
    folders.push(root.join("examples/sqlite"));
    folders.push(root.join("examples/curl"));
    folders.push(root.join("examples/headers"));
    folders.push(root.join("examples/shutdown"));
    folders.push(root.join("examples/queue"));
    folders.push(root.join("examples/calclib"));
    folders.push(root.join("examples/bare/log"));
    folders.sort();
    for path in folders {
        if path.join("tests.out").exists() {
            programs.push((path.clone(), path.join("tests.out"), format!("{}/", path.parent().unwrap().display())));
        }
    }

    let sanitizers = std::env::var_os("SG_NO_SANITIZERS").is_none();
    if sanitizers && !cfg!(windows) {
        leak_check_sees_a_leak(&work);
    } else if sanitizers {
        eprintln!("leaks of the compiled tests: looked at by the count of blocks of each debug build (LeakSanitizer is not on Windows)");
    } else {
        eprintln!("SG_NO_SANITIZERS is set: the compiled tests were NOT run under the sanitizers and NOT looked at for leaks");
    }
    // For each program: what differs, whether it was compiled, and how many of its tests were
    // looked at on their own.
    let done = in_parallel(&programs, |(path, golden, within)| {
        let (mut failures, mut alone) = (Vec::new(), 0);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let sources = match path.is_dir() {
            true => sg::load(path, true).unwrap(),
            false => sg::Sources::single(&std::fs::read_to_string(path).unwrap(), &name),
        };
        // A program the checker rejects (its `.out` is that error), or one of `NOT_COMPILED`.
        let code = match sg::emit_c_tests(&sources, true) {
            Ok(code) => code,
            Err(told) => {
                failures.extend(not_compiled(&name, &sources, true, &told).err());
                return (failures, false, alone);
            }
        };
        failures.extend(compiled_after_all(&name));
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (c_file, plain, checked) = (work.join(format!("{stem}.c")), program_at(&work, &stem), program_at(&work, &format!("{stem}-san")));
        std::fs::write(&c_file, &code).unwrap();
        // The plain build is held to the warnings (see `warnings`); the one under the
        // sanitizers is the same C.
        let plain_flags: Vec<String> = ["-O1", "-g"].iter().map(|flag| flag.to_string()).chain(warnings(&stem)).collect();
        let mut builds = vec![(&plain, plain_flags)];
        if sanitizers {
            builds.push((&checked, ["-O1", "-g"].iter().map(|flag| flag.to_string()).chain(sanitizer_flags(&work)).collect()));
        }
        let mut rejected = false;
        for (binary, flags) in &builds {
            let cc = c_command().args(["-std=c11", "-ffp-contract=off"]).args(flags).arg("-o").arg(binary).args(c_input(&c_file)).args(libraries_of(&code, binary)).args(system_libs(&work)).output().unwrap();
            if !cc.status.success() {
                failures.push(format!("--- {name}: the C compiler rejected it ({})\n{}", flags.join(" "), String::from_utf8_lossy(&cc.stderr)));
                rejected = true;
            }
        }
        if rejected {
            return (failures, false, alone);
        }
        let expected = std::fs::read_to_string(golden_of(golden)).unwrap_or_default();
        for (binary, _) in &builds {
            let run = output_within(&mut std::process::Command::new(binary), &name);
            let actual = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            let actual = with_slashes(&actual);
            let actual = if within.is_empty() { actual } else { actual.replace(within.as_str(), "").replace(&within.replace('\\', "/"), "") };
            if actual != expected {
                let which = if *binary == &checked { ", under the sanitizers" } else { "" };
                failures.push(format!("--- {name}{which}\nexpected:\n{expected}\nactual:\n{actual}"));
            }
            // The exit code says whether every test passed, as the last line does.
            if run.status.success() != expected.trim_end().ends_with("passed") {
                failures.push(format!("--- {name}: the exit code is {:?}, and the report ends with: {}", run.status.code(), expected.lines().last().unwrap_or_default()));
            }
        }

        // Each test on its own: the ones that pass must have freed everything.
        if sanitizers {
            for number in 0.. {
                let only = number.to_string();
                let run = output_within(std::process::Command::new(&plain).args(["--only", &only]), &name);
                match run.status.code() {
                    // There is no test of this number: all of them were looked at. The program says
                    // so and ends with 2 (choice 2233; before, 3 and nothing said); a test that
                    // itself ends with 2 is told apart by the message.
                    Some(2) if String::from_utf8_lossy(&run.stderr).contains("error: `--only` ") => break,
                    // On Windows the count of blocks of the debug build looked, and would have
                    // said so and ended with 1.
                    Some(0) if cfg!(windows) => alone += 1,
                    Some(0) => {
                        if let Some(report) = left_behind(&plain, &checked, &["--only", &only], Path::new("")) {
                            failures.push(format!("--- {name}, test {number}: memory was left behind\n{report}"));
                        }
                        alone += 1;
                    }
                    _ => {}
                }
            }
        }
        (failures, true, alone)
    });
    let (mut failures, mut compiled, mut alone) = (Vec::new(), 0, 0);
    for (differ, built, looked_at) in done {
        failures.extend(differ);
        compiled += usize::from(built);
        alone += looked_at;
    }
    assert!(failures.is_empty(), "{} compiled test program(s) differ:\n{}", failures.len(), failures.join("\n"));
    assert!(compiled >= 4, "only {compiled} programs of tests were compiled: the back end skips too much");
    assert!(!sanitizers || alone >= 8, "only {alone} tests were looked at for leaks");
    eprintln!("{compiled} of {} programs of tests compiled through C and reported the same; {alone} passing tests left no memory behind", programs.len());
}

/// A program is looked for by its name only in the folders of `PATH` that start with `/`: with
/// `.`, an empty part and a relative folder in `PATH`, a file of the folder the program works in
/// is not run by its name alone, in the interpreter and in compiled code. Our own `PATH` cannot be
/// changed inside the golden tests, so the program runs as a process of its own here.
/// A function C calls cannot be unwound through C: a panic in it ends the process, in the
/// interpreter as in compiled code. And the interpreter runs such a function only on a thread
/// that is in a call of C; compiled code runs it on any thread.
#[test]
fn callbacks_end_the_process() {
    const PANICS: &str = r#"
extern {
    void qsort(raw void base, nuint count, nuint size, CFunc<raw void, raw void, int> compare)
}

export int compareInts(raw void a, raw void b) {
    panic("compared")
}

void main() {
    var items = Memory.allocate<int>(2)
    print("before")
    unsafe qsort((raw void)items, 2, 4, compareInts)
    print("after")
}
"#;
    const THREAD_SG: &str = r#"
extern "./native.c" {
    int onThread()
}

export void calledBack(int n) {
    print($"called back with {n}")
}

void main() {
    print(unsafe onThread())
}
"#;
    const THREAD_C: &str = r#"
#include <stddef.h>
#include <stdint.h>
#ifdef _WIN32
#include <windows.h>

static DWORD WINAPI run(void* arg) {
    (void)arg;
    calledBack(7);
    return 0;
}

static int32_t onThread(void) {
    HANDLE thread = CreateThread(NULL, 0, run, NULL, 0, NULL);
    if (!thread) return -1;
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    return 0;
}
#else
#include <pthread.h>

static void* run(void* arg) {
    (void)arg;
    calledBack(7);
    return NULL;
}

static int32_t onThread(void) {
    pthread_t thread;
    if (pthread_create(&thread, NULL, run, NULL) != 0) return -1;
    pthread_join(thread, NULL);
    return 0;
}
#endif
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("callbacks-end");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("panics")).unwrap();
    std::fs::create_dir_all(work.join("thread")).unwrap();
    std::fs::write(work.join("panics/main.sg"), PANICS).unwrap();
    std::fs::write(work.join("thread/main.sg"), THREAD_SG).unwrap();
    std::fs::write(work.join("thread/native.c"), THREAD_C).unwrap();
    let run = |dir: &str| std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg("main.sg").current_dir(work.join(dir)).output().unwrap();

    let panicked = run("panics");
    assert_eq!(String::from_utf8_lossy(&panicked.stdout), "before\n");
    let said = String::from_utf8_lossy(&panicked.stderr);
    assert!(said.starts_with("panic: compared\n") && said.contains("main.sg:7:5"), "interpreter: {said}");
    assert_eq!(panicked.status.code(), Some(1));

    let elsewhere = run("thread");
    assert_eq!(String::from_utf8_lossy(&elsewhere.stdout), "");
    let said = String::from_utf8_lossy(&elsewhere.stderr);
    assert!(said.starts_with("error: C called `calledBack` on a thread where the interpreter is in no call of C\n"), "interpreter: {said}");
    assert_eq!(elsewhere.status.code(), Some(1));

    for (dir, stdout, code) in [("panics", "before\n", Some(1)), ("thread", "called back with 7\n0\n", Some(0))] {
        let sources = sg::load(&work.join(dir), false).unwrap();
        let (c_file, binary) = (work.join(dir).join("out.c"), program_at(&work.join(dir), "out"));
        std::fs::write(&c_file, sg::emit_c_sources(&sources, true).unwrap()).unwrap();
        let cc = c_command().args(["-std=c11", "-O1"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(cc.status.success(), "the C compiler rejected {dir}:\n{}", String::from_utf8_lossy(&cc.stderr));
        let ran = std::process::Command::new(&binary).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), stdout, "compiled {dir}: {}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(ran.status.code(), code, "compiled {dir}: {}", String::from_utf8_lossy(&ran.stderr));
        if dir == "panics" {
            assert!(String::from_utf8_lossy(&ran.stderr).starts_with("panic: compared\n"), "compiled: {}", String::from_utf8_lossy(&ran.stderr));
        }
    }
}

#[test]
fn process_path_lookup() {
    #[cfg(unix)]
    process_path_lookup_here();
    #[cfg(windows)]
    process_path_lookup_windows();
}

/// The same on Windows, with what Windows adds (choices 1032 to 1034): a name without an extension
/// is looked for as `name.exe`; `.`, an empty part, a relative folder and a folder of the drive
/// the program works in (`\bin`) are not looked in; a quoted folder is; a batch file runs only
/// when named with its extension, through `cmd.exe`, its arguments escaped (`%` is not a variable,
/// a quote stays in its argument), and an argument with a line break is `InvalidInput`; a code
/// with its highest bit set is written in hex.
#[cfg(windows)]
fn process_path_lookup_windows() {
    const PROGRAM: &str = r#"
void show(read string what, Result<string, ProcessError> done) {
    match done {
        Ok(text) => print($"{what}: {text.trim().replaceAll("\r\n", " | ")}")
        Error(cause) => print($"{what}: {cause}")
    }
}

Command says(read string program, read string word) {
    var command = Command(program)
    command.arg(read $"out={word}".toString())
    return command
}

void main() {
    show("found", says("found", "found").output())
    show("with its extension", says("found.exe", "found").output())
    show("quoted folder", says("quoted", "quoted").output())
    show("here", says("here", "here").output())
    show("relative", says("relative", "relative").output())
    show("rooted", says("rooted", "rooted").output())
    show("with a slash", says(".\\here", "here").output())
    var batch = Command("hello.bat")
    batch.args(read List<string> { "a b", "50%PATH%", "say \"hi\"", "" })
    show("batch", batch.output())
    show("batch without its extension", Command("hello").output())
    var broken = Command("hello.cmd")
    broken.arg("two\nlines")
    show("a line break", broken.output())
    show("crash code", Command("crash.bat").output())
}
"#;
    const EXPECTED: &str = "found: found\nwith its extension: found\nquoted folder: quoted\nhere: here: not found\nrelative: relative: not found\nrooted: rooted: not found\nwith a slash: here\n\
                            batch: [a b] [50%PATH%] [say \"\"hi\"\"] []\nbatch without its extension: hello: not found\na line break: invalid input\n\
                            crash code: the program exited with code 0xC0000005\n";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("process-path");
    let _ = std::fs::remove_dir_all(&work);
    for folder in ["bin", "ok", "with;semicolon", "rooted"] {
        std::fs::create_dir_all(work.join(folder)).unwrap();
    }
    // `sg-test-tool` under each name: it says the word it is given.
    let tool = std::env::split_paths(&tool_path()).next().unwrap().join("sg-test-tool.exe");
    for path in ["here.exe", "bin/relative.exe", "ok/found.exe", "with;semicolon/quoted.exe", "rooted/rooted.exe"] {
        std::fs::copy(&tool, work.join(path)).unwrap();
    }
    std::fs::write(work.join("ok/hello.bat"), "@echo [%~1] [%~2] [%~3] [%~4]\r\n").unwrap();
    std::fs::copy(work.join("ok/hello.bat"), work.join("ok/hello.cmd")).unwrap();
    std::fs::write(work.join("ok/crash.bat"), "@exit /b -1073741819\r\n").unwrap();
    let source = work.join("main.sg");
    std::fs::write(&source, PROGRAM).unwrap();
    let system = std::env::var("SystemRoot").unwrap();
    // `\rooted` is a folder of the drive the program works in: not absolute, not looked in.
    let rooted = work.join("rooted").to_string_lossy()[2..].to_string();
    let path = format!(".;;bin;{rooted};\"{}\";{};{system}\\System32", work.join("with;semicolon").display(), work.join("ok").display());
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg(&source).current_dir(&work).env("PATH", &path).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "interpreter: {}", String::from_utf8_lossy(&run.stderr));
    let binary = work.join("main.exe");
    let built = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg("build").arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(built.status.success(), "sg build: {}", String::from_utf8_lossy(&built.stderr));
    let run = std::process::Command::new(&binary).current_dir(&work).env("PATH", &path).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "compiled: {}", String::from_utf8_lossy(&run.stderr));
}

#[cfg(unix)]
fn process_path_lookup_here() {
    use std::os::unix::fs::PermissionsExt;
    const PROGRAM: &str = r#"
void show(read string what, Result<string, ProcessError> done) {
    match done {
        Ok(text) => print($"{what}: {text.trim()}")
        Error(cause) => print($"{what}: {cause}")
    }
}

void main() {
    var list = Command("ls")
    list.args(read List<string> { "-d", "/" })
    show("ls", list.output())
    show("here", Command("here").output())
    show("relative", Command("relative").output())
    show("with a slash", Command("./here").output())
}
"#;
    const EXPECTED: &str = "ls: /\nhere: here: not found\nrelative: relative: not found\nwith a slash: here\n";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("process-path");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("bin")).unwrap();
    for (path, says) in [("ls", "wrong ls"), ("here", "here"), ("bin/relative", "relative")] {
        let file = work.join(path);
        std::fs::write(&file, format!("#!/bin/sh\necho {says}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let source = work.join("main.sg");
    std::fs::write(&source, PROGRAM).unwrap();
    let path = ".::bin:/bin:/usr/bin";
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg(&source).current_dir(&work).env("PATH", path).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "interpreter: {}", String::from_utf8_lossy(&run.stderr));
    if std::process::Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler (`cc`) found: the back end is not tested");
        return;
    }
    let (c_file, binary) = (work.join("main.c"), work.join("main"));
    std::fs::write(&c_file, sg::emit_c(PROGRAM, "main.sg", true).unwrap()).unwrap();
    let cc = std::process::Command::new("cc").args(["-std=c11", "-O1"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).arg("-lm").arg("-pthread").output().unwrap();
    assert!(cc.status.success(), "the C compiler rejected it:\n{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&binary).current_dir(&work).env("PATH", path).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "compiled: {}", String::from_utf8_lossy(&run.stderr));
}

/// The time zone of the system, set by `TZ` to the rules of Central Europe written out (choice
/// 1310), so that no file of the system's zones is needed: an hour ahead of UTC in winter, two in
/// summer, from 02:00 on the last Sunday of March to 03:00 on the last Sunday of October (macOS
/// keeps such rules to the years from 1970 on, glibc does not, so a year before has only winter). The
/// interpreter and compiled code read it with `localtime_r`; Windows does not read `TZ`, so
/// there `ok_time_offset` checks the zone of the machine only against itself.
#[cfg(unix)]
#[test]
fn local_time_zone() {
    const PROGRAM: &str = r#"
void local(int month, int day, int hour, int minute) {
    match DateTimeOffset.local(2026, month, day, hour, minute, 0) {
        Ok(moment) => print($"{month}-{day} {hour}:{minute}: {moment} = {moment.toUtc()}")
        Error(cause) => print($"{month}-{day} {hour}:{minute}: {cause}")
    }
}

void at(read string utc) {
    var moment = DateTime.parse(utc) ?? panic("a moment")
    var seen = moment.toLocal()
    print($"{moment} -> {seen} {seen.offset()} {seen.hour()} {seen.dayOfWeek()}")
}

void main() {
    at("2026-01-15T12:00:00Z")
    at("2026-07-01T12:00:00Z")
    at("1950-01-15T12:00:00Z")
    at("2026-03-29T00:59:59Z")
    at("2026-03-29T01:00:00Z")
    at("2026-10-25T00:59:59Z")
    at("2026-10-25T01:00:00Z")
    at("2026-12-31T23:30:00Z")
    // The hour skipped in spring, and the hour seen twice in autumn: the earlier of the two.
    local(3, 29, 1, 59)
    local(3, 29, 2, 0)
    local(3, 29, 2, 30)
    local(3, 29, 3, 0)
    local(10, 25, 1, 59)
    local(10, 25, 2, 0)
    local(10, 25, 2, 30)
    local(10, 25, 3, 0)
    // `plus` keeps the offset; through UTC the offset of the new moment.
    var winter = DateTimeOffset.local(2026, 1, 15, 12, 0, 0) ?? panic("a local time")
    var half = Duration.fromSeconds(86400 * 182)
    print(winter.plus(half))
    print(winter.toUtc().plus(half).toLocal())
}
"#;
    const EXPECTED: &str = "\
2026-01-15T12:00:00Z -> 2026-01-15T13:00:00+01:00 3600s 13 Thursday
2026-07-01T12:00:00Z -> 2026-07-01T14:00:00+02:00 7200s 14 Wednesday
1950-01-15T12:00:00Z -> 1950-01-15T13:00:00+01:00 3600s 13 Sunday
2026-03-29T00:59:59Z -> 2026-03-29T01:59:59+01:00 3600s 1 Sunday
2026-03-29T01:00:00Z -> 2026-03-29T03:00:00+02:00 7200s 3 Sunday
2026-10-25T00:59:59Z -> 2026-10-25T02:59:59+02:00 7200s 2 Sunday
2026-10-25T01:00:00Z -> 2026-10-25T02:00:00+01:00 3600s 2 Sunday
2026-12-31T23:30:00Z -> 2027-01-01T00:30:00+01:00 3600s 0 Friday
3-29 1:59: 2026-03-29T01:59:00+01:00 = 2026-03-29T00:59:00Z
3-29 2:0: SkippedLocalTime
3-29 2:30: SkippedLocalTime
3-29 3:0: 2026-03-29T03:00:00+02:00 = 2026-03-29T01:00:00Z
10-25 1:59: 2026-10-25T01:59:00+02:00 = 2026-10-24T23:59:00Z
10-25 2:0: 2026-10-25T02:00:00+02:00 = 2026-10-25T00:00:00Z
10-25 2:30: 2026-10-25T02:30:00+02:00 = 2026-10-25T00:30:00Z
10-25 3:0: 2026-10-25T03:00:00+01:00 = 2026-10-25T02:00:00Z
2026-07-16T12:00:00+01:00
2026-07-16T13:00:00+02:00
";
    const ZONE: &str = "CET-1CEST,M3.5.0,M10.5.0/3";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("local-time-zone");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("main.sg");
    std::fs::write(&source, PROGRAM).unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg(&source).env("TZ", ZONE).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "interpreter: {}", String::from_utf8_lossy(&run.stderr));
    if std::process::Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler (`cc`) found: the back end is not tested");
        return;
    }
    let (c_file, binary) = (work.join("main.c"), work.join("main"));
    std::fs::write(&c_file, sg::emit_c(PROGRAM, "main.sg", true).unwrap()).unwrap();
    let cc = c_command().args(["-std=c11", "-O1"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).arg("-lm").output().unwrap();
    assert!(cc.status.success(), "the C compiler rejected it:\n{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&binary).env("TZ", ZONE).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "compiled: {}", String::from_utf8_lossy(&run.stderr));
}

/// `examples/shutdown` sent real signals from outside, as Ctrl-C and `kill` send them, interpreted
/// and compiled (also under the thread sanitizer): with no connection, the first signal ends it;
/// with one open, it stops taking connections and serves that one to its end; a second signal cuts
/// it. Each time it says how many it served and ends with 0. Each signal is sent once the line that
/// shows the last one taken is seen, so none is folded into another.
#[test]
fn shutdown_on_signals() {
    #[cfg(unix)]
    shutdown_on_signals_here();
    #[cfg(windows)]
    shutdown_on_signals_windows();
}

/// `examples/shutdown` on Windows, interpreted and compiled, sent Ctrl-C and Ctrl-Break as a
/// console sends them, and its console closed (choice 1046). A small program of C, `tests/sender.c`,
/// attaches to the server's console and raises the event there, so the tests do not lose their
/// own console; for a closed console it runs the server in a pseudo console of its own and closes
/// that, as Windows Terminal closes a tab. A closed console is `Terminate`.
#[cfg(windows)]
fn shutdown_on_signals_windows() {
    use std::io::{BufRead, Read, Write};
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CTRL_C: &str = "0";
    const CTRL_BREAK: &str = "1";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = root.join("examples/shutdown");
    let work = root.join("target").join("shutdown");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let sender = program_at(&work, "sender");
    let cc = c_command().arg("-o").arg(&sender).arg(root.join("tests/sender.c")).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "the C compiler rejected the sender:\n{}", String::from_utf8_lossy(&cc.stderr));
    let binary = program_at(&work, "shutdown");
    let built = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg("build").arg(example.join("main.sg")).arg("-o").arg(&binary).output().unwrap();
    assert!(built.status.success(), "sg build: {}", String::from_utf8_lossy(&built.stderr));
    let ways: Vec<(&str, Vec<std::ffi::OsString>)> = vec![("interpreted", vec![env!("CARGO_BIN_EXE_sg").into(), example.join("main.sg").into()]), ("compiled", vec![binary.into()])];
    for (way, command) in &ways {
        for scenario in ["idle", "one open", "cut", "closed"] {
            // A console closed is a pseudo console the sender makes: the server's first line is the
            // sender's, with the server's number.
            let mut server = if scenario == "closed" {
                let mut line = std::ffi::OsString::new();
                for part in command {
                    line.push("\"");
                    line.push(part);
                    line.push("\" ");
                }
                line.push("127.0.0.1:0");
                let mut pty = std::process::Command::new(&sender);
                pty.arg("pty").arg(line).stdin(std::process::Stdio::piped());
                pty
            } else {
                let mut server = std::process::Command::new(&command[0]);
                server.args(&command[1..]).arg("127.0.0.1:0").stdin(std::process::Stdio::null());
                server
            };
            let mut child = server.creation_flags(CREATE_NO_WINDOW).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
            let mut pid = child.id().to_string();
            let (lines, heard) = std::sync::mpsc::channel();
            let stdout = child.stdout.take().unwrap();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stdout).lines() {
                    if lines.send(line.unwrap()).is_err() {
                        break;
                    }
                }
            });
            let next = || heard.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| panic!("{way}, {scenario}: the server said nothing more"));
            let mut first = next();
            if scenario == "closed" {
                pid = first.strip_prefix("server ").unwrap_or_else(|| panic!("{way}, {scenario}: {first}")).to_string();
                first = next();
            }
            let port: u16 = first.strip_prefix("listening on port ").and_then(|port| port.parse().ok()).unwrap_or_else(|| panic!("{way}, {scenario}: {first}"));
            let mut said = vec![first];
            let pid = pid;
            let send = |event: &str| {
                let sent = std::process::Command::new(&sender).args([&pid[..], event]).creation_flags(CREATE_NO_WINDOW).status().unwrap();
                assert!(sent.success(), "{way}, {scenario}: the event could not be raised ({sent})");
            };
            let talk = |conn: &mut std::net::TcpStream, text: &str| {
                conn.write_all(text.as_bytes()).unwrap();
                let mut back = vec![0u8; text.len()];
                conn.read_exact(&mut back).unwrap();
                assert_eq!(back, text.as_bytes(), "{way}, {scenario}: the echo");
            };
            match scenario {
                "idle" => send(CTRL_C),
                "closed" => child.stdin.take().unwrap().write_all(b"close\n").unwrap(),
                "one open" => {
                    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    talk(&mut conn, "hello");
                    send(CTRL_C);
                    said.push(next());
                    talk(&mut conn, "still served");
                }
                _ => {
                    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    talk(&mut conn, "hello");
                    send(CTRL_BREAK);
                    said.push(next());
                    send(CTRL_BREAK);
                    said.push(next());
                    let mut rest = Vec::new();
                    conn.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
                    assert_eq!(conn.read_to_end(&mut rest).unwrap_or(0), 0, "{way}, {scenario}: the connection was not cut");
                }
            }
            // A server the event did not reach would hold the test: it is stopped after 30 s. What
            // it has loaded is said with it: a console program with `user32` is told of a closed
            // console otherwise than one without.
            let mut waited = 0;
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if waited == 300 {
                    let loaded = std::process::Command::new("tasklist").args(["/m", "/fi", &format!("PID eq {pid}")]).output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default();
                    let _ = child.kill();
                    panic!("{way}, {scenario}: the server did not end; it said {said:?}; it had loaded:\n{loaded}");
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                waited += 1;
            };
            said.extend(heard.iter());
            let mut errors = String::new();
            child.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
            let expected: &[&str] = match scenario {
                "idle" => &["Interrupt: no new connections, waiting for the open ones", "stopped cleanly after 0 connection(s)"],
                "closed" => &["Terminate: no new connections, waiting for the open ones", "stopped cleanly after 0 connection(s)"],
                "one open" => &["Interrupt: no new connections, waiting for the open ones", "stopped cleanly after 1 connection(s)"],
                _ => &[
                    "Interrupt: no new connections, waiting for the open ones",
                    "Interrupt again: cutting the open connections",
                    "a connection was cut",
                    "stopped cleanly after 1 connection(s)",
                ],
            };
            assert_eq!(&said[1..], expected, "{way}, {scenario}; standard error: {errors}");
            assert_eq!(status.code(), Some(0), "{way}, {scenario}: {errors}");
            assert!(errors.is_empty(), "{way}, {scenario}: {errors}");
        }
    }
}

#[cfg(unix)]
fn shutdown_on_signals_here() {
    use std::io::{BufRead, Read, Write};
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    const INTERRUPT: i32 = 2;
    const TERMINATE: i32 = 15;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = root.join("examples/shutdown");
    let work = root.join("target").join("shutdown");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    // How the server is started: interpreted, then compiled if there is a C compiler.
    let mut ways: Vec<(String, Vec<std::ffi::OsString>)> = vec![("interpreted".to_string(), vec![env!("CARGO_BIN_EXE_sg").into(), example.join("main.sg").into()])];
    if std::process::Command::new("cc").arg("--version").output().is_ok() {
        let sources = sg::load(&example, false).unwrap();
        let code = sg::emit_c_sources(&sources, true).unwrap();
        let c_file = work.join("shutdown.c");
        std::fs::write(&c_file, &code).unwrap();
        for (name, flags) in [("compiled", &["-O1"][..]), ("compiled under the thread sanitizer", &["-O1", "-g", "-fsanitize=thread"][..])] {
            let binary = work.join(name.replace(' ', "-"));
            let cc = std::process::Command::new("cc").arg("-std=c11").args(flags).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).args(sg::emit_c::link_flags(&code)).arg("-lm").arg("-pthread").output().unwrap();
            assert!(cc.status.success(), "the C compiler rejected examples/shutdown ({name}):\n{}", String::from_utf8_lossy(&cc.stderr));
            ways.push((name.to_string(), vec![binary.into()]));
        }
    } else {
        eprintln!("no C compiler (`cc`) found: examples/shutdown is not compiled");
    }

    for (way, command) in &ways {
        for scenario in ["idle", "one open", "cut"] {
            let mut child = std::process::Command::new(&command[0])
                .args(&command[1..])
                .arg("127.0.0.1:0")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let pid = child.id() as i32;
            let send = |signal: i32| {
                // SAFETY: the child has not been waited for, so the number is still its own.
                assert_eq!(unsafe { kill(pid, signal) }, 0, "{way}, {scenario}: the signal could not be sent");
            };
            // The lines come through a thread, so a server that says nothing fails the test
            // instead of holding it.
            let (lines, heard) = std::sync::mpsc::channel();
            let stdout = child.stdout.take().unwrap();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stdout).lines() {
                    if lines.send(line.unwrap()).is_err() {
                        break;
                    }
                }
            });
            let next = || heard.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| panic!("{way}, {scenario}: the server said nothing more"));
            let first = next();
            let port: u16 = first.strip_prefix("listening on port ").and_then(|port| port.parse().ok()).unwrap_or_else(|| panic!("{way}, {scenario}: {first}"));
            let mut said = vec![first];
            let talk = |conn: &mut std::net::TcpStream, text: &str| {
                conn.write_all(text.as_bytes()).unwrap();
                let mut back = vec![0u8; text.len()];
                conn.read_exact(&mut back).unwrap();
                assert_eq!(back, text.as_bytes(), "{way}, {scenario}: the echo");
            };
            match scenario {
                "idle" => send(INTERRUPT),
                "one open" => {
                    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    talk(&mut conn, "hello");
                    send(INTERRUPT);
                    said.push(next());
                    talk(&mut conn, "still served");
                }
                _ => {
                    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    talk(&mut conn, "hello");
                    send(TERMINATE);
                    said.push(next());
                    send(TERMINATE);
                    said.push(next());
                    let mut rest = Vec::new();
                    conn.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
                    assert_eq!(conn.read_to_end(&mut rest).unwrap(), 0, "{way}, {scenario}: the connection was not cut");
                }
            }
            let status = child.wait().unwrap();
            said.extend(heard.iter());
            let mut errors = String::new();
            child.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
            let expected: &[&str] = match scenario {
                "idle" => &["Interrupt: no new connections, waiting for the open ones", "stopped cleanly after 0 connection(s)"],
                "one open" => &["Interrupt: no new connections, waiting for the open ones", "stopped cleanly after 1 connection(s)"],
                _ => &[
                    "Terminate: no new connections, waiting for the open ones",
                    "Terminate again: cutting the open connections",
                    "a connection was cut",
                    "stopped cleanly after 1 connection(s)",
                ],
            };
            assert_eq!(&said[1..], expected, "{way}, {scenario}; standard error: {errors}");
            assert_eq!(status.code(), Some(0), "{way}, {scenario}: {errors}");
            assert!(errors.is_empty(), "{way}, {scenario}: {errors}");
        }
    }
}

/// A library built from SG and called from C (`sg build --library` and `--shared`): the
/// calculator of `examples/calclib`, with its program of C, prints `main.out` as a static
/// library, a shared one and a release build, under the sanitizers too, and leaves nothing
/// behind. Two libraries of SG live in one program, each with its runtime; C calls a library
/// from threads of its own, under the thread sanitizer; plain structs that point at each other
/// are declared in a header C compiles; a panic aborts the program that loaded it; and the
/// checker asks of a library what it gives C.
#[test]
fn libraries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sg_bin = env!("CARGO_BIN_EXE_sg");
    let work = root.join("target").join("libraries");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let example = root.join("examples/calclib");
    let expected = std::fs::read_to_string(example.join("main.out")).unwrap();
    // A program of C is linked as a program of SG is, with what this system needs after it.
    let system = system_libs(&work);
    let cc = |args: &[&std::ffi::OsStr]| {
        let made = c_command().args(["-std=c11"]).args(args).args(&system).output().unwrap();
        assert!(made.status.success(), "the C compiler rejected {args:?}:\n{}", String::from_utf8_lossy(&made.stderr));
    };
    // What a program that links the static library defines first on Windows (see the header).
    let static_define: &std::ffi::OsStr = if cfg!(windows) { "-DCALCLIB_STATIC".as_ref() } else { "-DCALCLIB_NOTHING".as_ref() };
    let sg = |args: &[&str], dir: &Path| {
        let made = std::process::Command::new(sg_bin).arg("build").args(args).current_dir(dir).output().unwrap();
        assert!(made.status.success(), "sg build {args:?}: {}{}", String::from_utf8_lossy(&made.stdout), String::from_utf8_lossy(&made.stderr));
        String::from_utf8_lossy(&made.stdout).into_owned()
    };
    let main_c = example.join("main.c");
    // What a program of C prints with `printf`: on Windows its standard output is text, and
    // C's library ends each line with `\r\n` there.
    let printed = |out: &[u8]| String::from_utf8_lossy(out).replace("\r\n", "\n");

    // The static library, debug and release, and the shared one.
    for (dir, flag, release) in [("static", "--library", false), ("release", "--library", true), ("shared", "--shared", false)] {
        let out = work.join(dir);
        std::fs::create_dir_all(&out).unwrap();
        let file = match flag {
            "--library" if cfg!(windows) => "calclib.lib".to_string(),
            "--library" => "libcalclib.a".to_string(),
            _ if cfg!(windows) => "calclib.dll".to_string(),
            _ if cfg!(target_os = "macos") => "libcalclib.dylib".to_string(),
            _ => "libcalclib.so".to_string(),
        };
        let mut args = vec![example.to_str().unwrap(), flag, "-o", file.as_str()];
        if release {
            args.push("--release");
        }
        let said = sg(&args, &out);
        assert!(said.starts_with(&format!("built {file}")) && said.contains(" and "), "{said}");
        let header = std::fs::read_to_string(out.join("calclib.h")).unwrap();
        assert!(header.contains("typedef struct Calculator Calculator;") && header.contains("CALCLIB_API int32_t calc_eval(Calculator *calc, const char *text, double *out);"), "{header}");
        let program = program_at(&out, "calc");
        let mut flags: Vec<std::ffi::OsString> = ["-Wall", "-Wextra", "-Werror", "-pedantic", "-o"].iter().map(Into::into).collect();
        flags.push(program.clone().into());
        flags.push("-I".into());
        flags.push(out.clone().into());
        flags.push(main_c.clone().into());
        match flag {
            "--library" => flags.extend([static_define.into(), out.join(&file).into()]),
            // The program lies beside the DLL, where Windows looks for it.
            _ if cfg!(windows) => flags.push(out.join(format!("{file}.lib")).into()),
            _ => flags.extend([format!("-L{}", out.display()).into(), "-lcalclib".into(), format!("-Wl,-rpath,{}", out.display()).into()]),
        }
        cc(&flags.iter().map(|flag| flag.as_os_str()).collect::<Vec<_>>());
        let ran = std::process::Command::new(&program).output().unwrap();
        assert_eq!(printed(&ran.stdout), expected, "{dir}: {}", String::from_utf8_lossy(&ran.stderr));
        assert!(ran.status.success(), "{dir}: {}", String::from_utf8_lossy(&ran.stderr));
        // Only the functions of the header are seen from outside.
        let defined = seen_from_outside(&out.join(&file), flag == "--shared");
        assert!(!defined.is_empty() && defined.iter().all(|name| name.starts_with("calc_")), "{dir} shows more than its functions: {defined:?}");
        if dir == "static" && cfg!(windows) {
            eprintln!("a library built from SG is run under the sanitizers on Linux and macOS, not on Windows");
        }
        if dir == "static" && std::env::var_os("SG_NO_SANITIZERS").is_none() && !cfg!(windows) {
            // The same C under the sanitizers, as one program, and looked at for leaks.
            let code = std::process::Command::new(sg_bin).args(["emit-c", example.to_str().unwrap(), "--library"]).output().unwrap();
            assert!(code.status.success());
            std::fs::write(out.join("calclib.c"), &code.stdout).unwrap();
            let sanitized = out.join("calc-san");
            cc(&["-O1".as_ref(), "-g".as_ref(), "-fsanitize=address,undefined".as_ref(), "-fno-sanitize-recover=all".as_ref(), "-I".as_ref(), out.as_os_str(), "-o".as_ref(), sanitized.as_os_str(), main_c.as_os_str(), out.join("calclib.c").as_os_str()]);
            let ran = std::process::Command::new(&sanitized).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&ran.stdout), expected, "under the sanitizers: {}", String::from_utf8_lossy(&ran.stderr));
            leak_check_sees_a_leak(&work);
            if let Some(report) = left_behind(&program, &sanitized, &[], Path::new("")) {
                panic!("the program of C with the library left memory behind:\n{report}");
            }
        }
    }

    // Two libraries of SG in one program: each has its runtime, and none of its names is seen.
    let other = work.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("words.sg"),
        "// Counts the words of a text with a map and a task, as the calculator uses both.\nint countIn(string text) {\n    var seen = HashSet<string>()\n    for word in text.split(\" \") {\n        if word.length() > 0 {\n            _ = seen.add(word.clone())\n        }\n    }\n    return (int)seen.length()\n}\n\nexport int words_distinct(read CString text) {\n    var copy = string.fromCString(text) ?? \"\"\n    var task = Task.run(countIn, copy)\n    return task.wait()\n}\n\n// C's `long` crosses as it is.\nexport CLong words_next(CLong at) {\n    return (CLong)((long)at + 1)\n}\n\n// An array of arrays as C has it (choice 2396).\npublic struct Grid : ICopyable {\n    int tag\n    int[2][3] cells\n}\n\nexport long words_grid(raw Grid g, raw int[3] rows, nint count) {\n    var grid = unsafe g[0]\n    long sum = grid.tag + grid.cells[1][2]\n    for i in 0..count {\n        var row = unsafe rows[i]\n        sum += row[0] + row[2]\n    }\n    return sum\n}\n",
    )
    .unwrap();
    std::fs::write(
        other.join("both.c"),
        "#include <stdio.h>\n#include \"calclib.h\"\n#include \"words.h\"\nint main(void) {\n    Calculator *calc = calc_new();\n    double value = 0;\n    calc_eval(calc, \"6 * 7\", &value);\n    Grid grid = { 7, { {1, 2, 3}, {4, 5, 6} } };\n    int32_t rows[2][3] = { {10, 0, 20}, {30, 0, 40} };\n    printf(\"%g %d %ld %lld\\n\", value, (int)words_distinct(\"to be or not to be\"), words_next(41L), (long long)words_grid(&grid, rows, 2));\n    calc_free(calc);\n    return 0;\n}\n",
    )
    .unwrap();
    let (calclib, words) = match cfg!(windows) {
        true => ("calclib.lib", "other.lib"),
        false => ("libcalclib.a", "libother.a"),
    };
    sg(&[example.to_str().unwrap(), "--library"], &other);
    sg(&["words.sg", "--library", "-o", words], &other);
    let header = std::fs::read_to_string(other.join("words.h")).unwrap();
    assert!(header.contains("long words_next(long at);"), "{header}");
    assert!(header.contains("int32_t cells[2][3];") && header.contains("int64_t words_grid(Grid *g, int32_t (*rows)[3], int64_t count);"), "{header}");
    let both = program_at(&other, "both");
    cc(&["-Wall".as_ref(), "-Werror".as_ref(), static_define, "-DWORDS_STATIC".as_ref(), "-I".as_ref(), other.as_os_str(), "-o".as_ref(), both.as_os_str(), other.join("both.c").as_os_str(), other.join(calclib).as_os_str(), other.join(words).as_os_str()]);
    let ran = std::process::Command::new(&both).output().unwrap();
    assert_eq!(printed(&ran.stdout), "42 4 42 113\n", "{}", String::from_utf8_lossy(&ran.stderr));

    // C calls the library from threads of its own, each with a calculator, under the thread
    // sanitizer: the runtime starts what it needs on first use, from any thread.
    let threads_c = work.join("threads.c");
    std::fs::write(
        &threads_c,
        "#include <stdio.h>\n#include \"calclib.h\"\nstatic long sum_of(void) {\n    Calculator *calc = calc_new();\n    double sum = 0, value = 0;\n    for (int i = 0; i < 20; i++) {\n        calc_set(calc, \"i\", i);\n        calc_eval(calc, \"x = i * 2\", &value);\n    }\n    calc_sum(calc, \"k + x\", \"k\", 1, 100, &sum);\n    calc_free(calc);\n    return (long)sum;\n}\n#ifdef _WIN32\n#include <windows.h>\nstatic long sums[4];\nstatic DWORD WINAPI work(void *arg) {\n    *(long *)arg = sum_of();\n    return 0;\n}\nint main(void) {\n    HANDLE threads[4];\n    for (int i = 0; i < 4; i++) threads[i] = CreateThread(NULL, 0, work, &sums[i], 0, NULL);\n    WaitForMultipleObjects(4, threads, TRUE, INFINITE);\n    long total = 0;\n    for (int i = 0; i < 4; i++) { CloseHandle(threads[i]); total += sums[i]; }\n    printf(\"%ld\\n\", total);\n    return 0;\n}\n#else\n#include <pthread.h>\nstatic void *work(void *arg) {\n    (void)arg;\n    return (void *)sum_of();\n}\nint main(void) {\n    pthread_t threads[4];\n    for (int i = 0; i < 4; i++) pthread_create(&threads[i], NULL, work, NULL);\n    long total = 0;\n    for (int i = 0; i < 4; i++) { void *got; pthread_join(threads[i], &got); total += (long)got; }\n    printf(\"%ld\\n\", total);\n    return 0;\n}\n#endif\n",
    )
    .unwrap();
    // Windows has no thread sanitizer: there the threads run the static library as it is.
    if cfg!(windows) {
        let threads = program_at(&work, "threads");
        let static_dir = work.join("static");
        cc(&[static_define, "-I".as_ref(), static_dir.as_os_str(), "-o".as_ref(), threads.as_os_str(), threads_c.as_os_str(), static_dir.join("calclib.lib").as_os_str()]);
        let ran = std::process::Command::new(&threads).output().unwrap();
        assert_eq!(printed(&ran.stdout), "35400\n", "{}", String::from_utf8_lossy(&ran.stderr));
        eprintln!("thread sanitizer: not on Windows; the threads of C ran the library without it");
    } else if std::env::var_os("SG_NO_SANITIZERS").is_none() {
        race_check_sees_a_race(&work);
        let racy = work.join("threads-tsan");
        let static_dir = work.join("static");
        cc(&["-O1".as_ref(), "-g".as_ref(), "-fsanitize=thread".as_ref(), "-I".as_ref(), static_dir.as_os_str(), "-o".as_ref(), racy.as_os_str(), threads_c.as_os_str(), static_dir.join("calclib.c").as_os_str()]);
        let ran = std::process::Command::new(&racy).output().unwrap();
        // Each thread: 5050 + 100 * 38.
        assert_eq!(printed(&ran.stdout), "35400\n", "{}", String::from_utf8_lossy(&ran.stderr));
        assert!(ran.status.success() && !String::from_utf8_lossy(&ran.stderr).contains("ThreadSanitizer"), "{}", String::from_utf8_lossy(&ran.stderr));
    }

    // A library that starts no task of its own is called from threads of C just the same: every
    // program with an `export` function is built for several threads (choice 1334), also one
    // whose C calls back from a thread of its own.
    let plain = work.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("describe.sg"), "// Writes a list into a text and gives its length; no task, no `unsafe`.\nexport long describe(int n) {\n    var items = List<int>()\n    for i in 0..(n % 200) {\n        items.add(i)\n    }\n    var text = $\"the items {items} of {n}\".toString()\n    return text.length()\n}\n").unwrap();
    std::fs::write(plain.join("callback.sg"), "export void tick(int n) {\n    print(n)\n}\n\nvoid main() {\n    tick(1)\n}\n").unwrap();
    for name in ["describe.sg", "callback.sg"] {
        let words: &[&str] = if name == "describe.sg" { &["emit-c", "describe.sg", "--library"] } else { &["emit-c", "callback.sg"] };
        let code = std::process::Command::new(sg_bin).args(words).current_dir(&plain).output().unwrap();
        assert!(code.status.success(), "{}", String::from_utf8_lossy(&code.stderr));
        let code = String::from_utf8_lossy(&code.stdout).into_owned();
        assert!(code.contains("#define SG_THREADS 1\n"), "{name} is not built for several threads");
        if name == "describe.sg" {
            std::fs::write(plain.join("describe.c"), code).unwrap();
        }
    }
    let said = sg(&["describe.sg", "--library", "-o", if cfg!(windows) { "describe.lib" } else { "libdescribe.a" }], &plain);
    assert!(said.starts_with("built "), "{said}");
    let plain_c = plain.join("threads.c");
    std::fs::write(
        &plain_c,
        "#include <stdio.h>\n#include \"describe.h\"\nstatic long sum_of(void) {\n    long total = 0;\n    for (int i = 0; i < 2000; i++) total += (long)describe(i);\n    return total;\n}\n#ifdef _WIN32\n#include <windows.h>\nstatic long sums[4];\nstatic DWORD WINAPI work(void *arg) {\n    *(long *)arg = sum_of();\n    return 0;\n}\nint main(void) {\n    HANDLE threads[4];\n    for (int i = 0; i < 4; i++) threads[i] = CreateThread(NULL, 0, work, &sums[i], 0, NULL);\n    WaitForMultipleObjects(4, threads, TRUE, INFINITE);\n    long total = 0;\n    for (int i = 0; i < 4; i++) { CloseHandle(threads[i]); total += sums[i]; }\n    printf(\"%ld\\n\", total);\n    return 0;\n}\n#else\n#include <pthread.h>\nstatic void *work(void *arg) {\n    (void)arg;\n    return (void *)sum_of();\n}\nint main(void) {\n    pthread_t threads[4];\n    for (int i = 0; i < 4; i++) pthread_create(&threads[i], NULL, work, NULL);\n    long total = 0;\n    for (int i = 0; i < 4; i++) { void *got; pthread_join(threads[i], &got); total += (long)got; }\n    printf(\"%ld\\n\", total);\n    return 0;\n}\n#endif\n",
    )
    .unwrap();
    if cfg!(windows) {
        let threads = program_at(&plain, "threads");
        cc(&["-DDESCRIBE_STATIC".as_ref(), "-I".as_ref(), plain.as_os_str(), "-o".as_ref(), threads.as_os_str(), plain_c.as_os_str(), plain.join("describe.lib").as_os_str()]);
        let ran = std::process::Command::new(&threads).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    } else if std::env::var_os("SG_NO_SANITIZERS").is_none() {
        let racy = plain.join("threads-tsan");
        cc(&["-O1".as_ref(), "-g".as_ref(), "-fsanitize=thread".as_ref(), "-I".as_ref(), plain.as_os_str(), "-o".as_ref(), racy.as_os_str(), plain_c.as_os_str(), plain.join("describe.c").as_os_str()]);
        let ran = std::process::Command::new(&racy).output().unwrap();
        assert!(ran.status.success() && !String::from_utf8_lossy(&ran.stderr).contains("ThreadSanitizer"), "{}", String::from_utf8_lossy(&ran.stderr));
    }

    // Plain structs that point at themselves and at each other, one held by value in the
    // other, and a pointer to a function that names both: the header names first those a
    // struct before them or the function points at, and C compiles it.
    let linked = work.join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(
        linked.join("nodes.sg"),
        "struct Node {\n    raw Node next\n    raw Owner owner\n    int value\n    CFunc<raw Node, raw Owner, int> visit\n}\n\nstruct Owner {\n    raw Node first\n    Node spare\n}\n\nunion Cell {\n    raw Cell next\n    int value\n}\n\n// Adds up the values of a list.\nexport int nodes_sum(raw Node list, Cell cell) {\n    var sum = 0\n    var at = list\n    while at != null {\n        sum += unsafe at[0].value\n        at = unsafe at[0].next\n    }\n    return sum\n}\n",
    )
    .unwrap();
    std::fs::write(
        linked.join("nodes.c"),
        "#include <stdio.h>\n#include \"nodes.h\"\nint main(void) {\n    Owner owner = {0};\n    Node last = { NULL, &owner, 2, NULL };\n    Node first = { &last, &owner, 40, NULL };\n    Cell cell = { NULL };\n    printf(\"%d\\n\", (int)nodes_sum(&first, cell));\n    return 0;\n}\n",
    )
    .unwrap();
    let nodes_lib = if cfg!(windows) { "nodes.lib" } else { "libnodes.a" };
    sg(&["nodes.sg", "--library", "-o", nodes_lib], &linked);
    let nodes = program_at(&linked, "nodes");
    let nodes_define: &std::ffi::OsStr = if cfg!(windows) { "-DNODES_STATIC".as_ref() } else { "-DNODES_NOTHING".as_ref() };
    cc(&["-Wall".as_ref(), "-Wextra".as_ref(), "-Werror".as_ref(), "-pedantic".as_ref(), nodes_define, "-I".as_ref(), linked.as_os_str(), "-o".as_ref(), nodes.as_os_str(), linked.join("nodes.c").as_os_str(), linked.join(nodes_lib).as_os_str()]);
    let ran = std::process::Command::new(&nodes).output().unwrap();
    assert_eq!(printed(&ran.stdout), "42\n", "{}", String::from_utf8_lossy(&ran.stderr));

    // A panic writes its message and aborts: other threads of the program may be running, so
    // C's `exit` and the program's `atexit` functions do not run.
    let panics_c = work.join("panics.c");
    std::fs::write(&panics_c, "#include <stdio.h>\n#include \"calclib.h\"\nint main(void) {\n    double value = 0;\n    printf(\"before\\n\");\n    fflush(stdout);\n    calc_eval(NULL, \"1\", &value);\n    printf(\"after\\n\");\n    return 0;\n}\n").unwrap();
    let panics = program_at(&work, "panics");
    let static_dir = work.join("static");
    cc(&[static_define, "-I".as_ref(), static_dir.as_os_str(), "-o".as_ref(), panics.as_os_str(), panics_c.as_os_str(), static_dir.join(if cfg!(windows) { "calclib.lib" } else { "libcalclib.a" }).as_os_str()]);
    let ran = std::process::Command::new(&panics).output().unwrap();
    assert_eq!(printed(&ran.stdout), "before\n");
    // The message goes through C's `stderr`, which the program of C keeps as text on Windows.
    let said = printed(&ran.stderr);
    assert!(said.starts_with("panic: C gave `null` to `calc_eval`, which takes a `ref Calculator`\n") && said.contains("api.sg:"), "{said}");
    // `abort`: the signal 6 on Linux and macOS; on Windows C's library ends the process at once
    // (`__fastfail`), with 0xC0000409, as a panic of Rust that aborts does.
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(ran.status.signal(), Some(6), "a panic in a library aborts: {:?}", ran.status);
    }
    #[cfg(windows)]
    assert_eq!(ran.status.code(), Some(0xC000_0409_u32 as i32), "a panic in a library aborts: {:?}", ran.status);

    // What the checker asks of a library.
    for (name, text, message) in [
        ("main.sg", "export int one() { return 1 }\nvoid main() { }\n", "error: a library has no `main`: C calls its `export` functions"),
        ("none.sg", "int one() { return 1 }\n", "error: a library gives C its `export` functions, and this one has none"),
        ("word.sg", "struct union {\n    List<int> items\n}\nexport union* make() { return new union { items = List<int>() } }\n", "is a word of C"),
        ("dir.sg", "struct DIR {\n    List<int> items\n}\nexport DIR* make() { return new DIR { items = List<int>() } }\n", "`DIR` is declared by a header of C's library or of the system"),
        ("under.sg", "distinct _Id = long\nexport _Id next(_Id id) { return id }\n", "C keeps the names that start with `_` for itself and the system"),
        ("far.sg", "struct Clip {\n    float near\n    float far\n}\nexport Clip clip() { return Clip { near = 1.0, far = 2.0 } }\n", "the field `near` of `Clip`, and `near` is a word of C on Windows"),
        ("plain.sg", "struct Point {\n    int x\n}\nexport Point* make() { return new Point { x = 1 } }\n", "error: C calls `make`, and cannot take a `Point*` from it"),
        ("borrow.sg", "struct Box {\n    List<int> items\n}\nexport read Box give(read Box b) from b { return b }\n", "give C the value itself: `Box*`"),
    ] {
        let file = work.join(name);
        std::fs::write(&file, text).unwrap();
        let made = std::process::Command::new(sg_bin).args(["build", name, "--library"]).current_dir(&work).output().unwrap();
        let said = String::from_utf8_lossy(&made.stderr);
        assert!(!made.status.success() && said.contains(message), "{name}: {said}");
    }
    let clash = work.join("clash");
    std::fs::create_dir_all(clash.join("a")).unwrap();
    std::fs::create_dir_all(clash.join("b")).unwrap();
    std::fs::write(clash.join("a/a.sg"), "public struct Item {\n    public List<int> items\n}\n").unwrap();
    std::fs::write(clash.join("b/b.sg"), "public enum Item {\n    One\n}\n").unwrap();
    std::fs::write(clash.join("lib.sg"), "use a\nuse b\nexport a.Item* first() { return new a.Item { items = List<int>() } }\nexport b.Item* second() { return new b.Item.One }\n").unwrap();
    let made = std::process::Command::new(sg_bin).args(["build", ".", "--library"]).current_dir(&clash).output().unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(!made.status.success() && said.contains("the header of the library would name two types `Item`"), "{said}");
}

/// The names a library built from SG lets others see: the functions it defines, by `nm`, or on
/// Windows by LLVM's `llvm-nm` for a static library (without what Microsoft's headers define
/// inline) and `llvm-readobj` for what a DLL exports.
fn seen_from_outside(file: &Path, shared: bool) -> Vec<String> {
    let tool = |name: &str| -> std::ffi::OsString {
        if !cfg!(windows) {
            return name.into();
        }
        let beside = sg::cc::compiler().ok().and_then(|cc| Path::new(&cc).parent().map(|dir| dir.join(format!("{name}.exe")))).filter(|path| path.exists());
        beside.map_or_else(|| name.into(), PathBuf::into_os_string)
    };
    if cfg!(windows) && shared {
        let read = std::process::Command::new(tool("llvm-readobj")).arg("--coff-exports").arg(file).output().unwrap();
        assert!(read.status.success(), "llvm-readobj: {}", String::from_utf8_lossy(&read.stderr));
        return String::from_utf8_lossy(&read.stdout).lines().filter_map(|line| line.trim().strip_prefix("Name: ")).map(str::to_string).collect();
    }
    let names = std::process::Command::new(tool(if cfg!(windows) { "llvm-nm" } else { "nm" })).arg("-g").arg(file).output().unwrap();
    assert!(names.status.success(), "nm: {}", String::from_utf8_lossy(&names.stderr));
    let listed = String::from_utf8_lossy(&names.stdout).into_owned();
    let defined = listed.lines().filter(|line| line.contains(" T ")).map(|line| line.rsplit(' ').next().unwrap().trim_start_matches('_').to_string());
    // Microsoft's headers of C define `printf` and its kin inline, and every object that calls
    // one carries them, each once in the program however many objects do: not names of SG.
    let microsofts = |name: &String| cfg!(windows) && (name.contains("printf") || name.contains("scanf") || name.starts_with("local_stdio"));
    defined.filter(|name| !microsofts(name)).collect()
}

/// The interpreter keeps the values it gave C by their address, and checks what C gives back:
/// an address it did not give, one of another type, one given back already, one lent in a way
/// the rules of borrowing forbid, and `null` where none is taken are panics. Compiled code
/// checks `null` only.
#[test]
fn handles_misused() {
    const PROGRAM: &str = r#"
extern "./native.c" {
    void misuse(int how)
}

struct Tally {
    List<int> seen
}

struct Other {
    List<int> seen
}

export Tally* tally_new() {
    return new Tally { seen = List<int>() }
}

export Other* other_new() {
    return new Other { seen = List<int>() }
}

export void tally_add(ref Tally tally, int n) {
    tally.seen.add(n)
}

export nint tally_count(read Tally tally) {
    return tally.seen.length()
}

// Calls C back while it changes the tally.
export void tally_each(ref Tally tally, CFunc<raw void, void> visit, raw void data) {
    tally.seen.add(0)
    unsafe visit(data)
}

export void tally_free(Tally* tally) {
    _ = tally
}

export nint text_length(read CString text) {
    var made = string.fromCString(text) ?? ""
    return made.length()
}

void main(List<string> args) {
    unsafe misuse(int.parse(args[0]) ?? 0)
    print("no panic")
}
"#;
    const NATIVE: &str = r#"
#include <stddef.h>
static void *kept = NULL;
static void reads(void *tally) { (void)tally_count(tally); }
static void frees(void *tally) { tally_free(tally); }
static void misuse(int32_t how) {
    void *tally = tally_new();
    int local = 0;
    switch (how) {
    case 0: tally_add(tally, 1); tally_free(tally); break;
    case 1: tally_free(tally); tally_add(tally, 1); break;
    case 2: tally_add(&local, 1); break;
    case 3: tally_add(other_new(), 1); break;
    case 4: tally_each(tally, reads, tally); break;
    case 5: kept = tally; tally_each(tally, frees, tally); break;
    case 6: tally_free(NULL); break;
    case 7: (void)text_length(NULL); break;
    }
}
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("handles-misused");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("main.sg"), PROGRAM).unwrap();
    std::fs::write(work.join("native.c"), NATIVE).unwrap();
    let cases: [(&str, &str); 8] = [
        ("0", "no panic\n"),
        ("1", "panic: C gave `tally_add` an address that holds no `Tally`\n"),
        ("2", "panic: C gave `tally_add` an address that holds no `Tally`\n"),
        ("3", "panic: C gave `tally_add` an `Other` where it takes a `Tally`\n"),
        ("4", "panic: C gave `tally_count` a `Tally` that a call of `tally_each` in progress changes\n"),
        ("5", "panic: C gave `tally_free` a `Tally` that a call of `tally_each` in progress changes\n"),
        ("6", "panic: C gave `null` to `tally_free`, which takes a `Tally*`\n"),
        ("7", "panic: C gave `null` to `text_length`, which takes a `read CString`\n"),
    ];
    for (how, said) in cases {
        let ran = std::process::Command::new(env!("CARGO_BIN_EXE_sg")).args(["main.sg", how]).current_dir(&work).output().unwrap();
        let all = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        assert!(all.starts_with(said), "case {how}: {all}");
        assert_eq!(ran.status.code(), Some(if how == "0" { 0 } else { 1 }), "case {how}: {all}");
    }
    // Compiled, the program checks `null` alone, with the same message and its hint.
    let sources = sg::load(&work.join("main.sg"), false).unwrap();
    let (c_file, binary) = (work.join("out.c"), program_at(&work, "out"));
    std::fs::write(&c_file, sg::emit_c_sources(&sources, true).unwrap()).unwrap();
    let cc = c_command().args(["-std=c11", "-O1"]).args(warnings("")).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    for (how, said) in [cases[0], cases[6], cases[7]] {
        let ran = std::process::Command::new(&binary).arg(how).output().unwrap();
        let all = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        assert!(all.starts_with(said), "compiled case {how}: {all}");
        if how == "6" {
            assert!(all.contains("hint: a parameter C may give `null` is written `Tally*?`"), "{all}");
        }
    }
}

/// `-L folder`: the libraries of the `extern` blocks are looked for there when a program is
/// linked and when it starts, by the interpreter, a built program and the program of tests; of
/// the names a block gives, the first found is linked. A folder that is not there, or that
/// others may write into, is an error. The program of tests starts itself again for each test
/// from the path the system gives, also when it was started by a name found on `PATH`.
#[test]
fn library_folders() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sg_bin = env!("CARGO_BIN_EXE_sg");
    let work = root.join("target").join("library-folders");
    let _ = std::fs::remove_dir_all(&work);
    let lib = work.join("lib");
    let bin = work.join("bin");
    let elsewhere = work.join("elsewhere");
    for dir in [&lib, &bin, &elsewhere] {
        std::fs::create_dir_all(dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    std::fs::write(lib.join("folder.c"), "#ifdef _WIN32\n__declspec(dllexport)\n#endif\nint sgfolder_twice(int n) { return n * 2; }\n").unwrap();
    // On Windows a DLL, `sgfolder.dll`, and the import library a program links, `sgfolder.lib`.
    let file = if cfg!(windows) {
        "sgfolder.dll"
    } else if cfg!(target_os = "macos") {
        "libsgfolder.dylib"
    } else {
        "libsgfolder.so"
    };
    let mut cc = c_command();
    cc.arg("-shared");
    if !cfg!(windows) {
        cc.arg("-fPIC");
    }
    cc.arg("-o").arg(lib.join(file)).arg(lib.join("folder.c"));
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-install_name,@rpath/libsgfolder.dylib");
    }
    let made = cc.output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let block = "extern \"sgfolder_none\", \"sgfolder\" {\n    int sgfolder_twice(int n)\n}\n";
    std::fs::write(work.join("p.sg"), format!("{block}\nvoid main() {{\n    print(unsafe sgfolder_twice(21))\n}}\n")).unwrap();
    std::fs::write(work.join("t.sg"), format!("{block}\ntest \"twice\" {{\n    assert(unsafe sgfolder_twice(21) == 42)\n}}\n")).unwrap();
    let sg = |args: &[&str]| std::process::Command::new(sg_bin).args(args).current_dir(&work).env_remove("LD_LIBRARY_PATH").env_remove("DYLD_LIBRARY_PATH").output().unwrap();
    let said = |run: &std::process::Output| format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));

    // The interpreter, both ways of writing it.
    for args in [&["-L", "lib", "p.sg"][..], &["-Llib", "p.sg"][..]] {
        let run = sg(args);
        assert_eq!(said(&run), "42\n", "sg {args:?}");
    }
    // A built program finds the library where it starts, without `LD_LIBRARY_PATH`; on Windows,
    // which has no `rpath`, the DLL is copied beside it.
    let run = sg(&["build", "p.sg", "-L", "lib", "-o", "bin/p"]);
    assert!(run.status.success(), "{}", said(&run));
    if cfg!(windows) {
        assert!(said(&run).contains("sgfolder.dll beside the program") && bin.join("sgfolder.dll").exists(), "{}", said(&run));
        let again = sg(&["build", "p.sg", "-L", "lib", "-o", "bin/p"]);
        assert!(again.status.success() && !said(&again).contains("copied"), "the same DLL is not copied twice: {}", said(&again));
    }
    let run = std::process::Command::new(program_at(&bin, "p")).current_dir(&elsewhere).env_remove("LD_LIBRARY_PATH").env_remove("DYLD_LIBRARY_PATH").output().unwrap();
    assert_eq!(said(&run), "42\n");
    // The tests, interpreted and compiled.
    for args in [&["test", "-L", "lib", "t.sg"][..], &["test", "t.sg", "--compiled", "-L", "lib"][..]] {
        let run = sg(args);
        assert!(run.status.success() && said(&run).contains("ok    twice"), "sg {args:?}: {}", said(&run));
    }
    // The program of tests started by a name found on `PATH`, from another folder.
    let run = sg(&["build", "t.sg", "--test", "-L", "lib", "-o", "bin/tests-of-folders"]);
    assert!(run.status.success(), "{}", said(&run));
    let run = std::process::Command::new("tests-of-folders").current_dir(&elsewhere).env("PATH", &bin).output().unwrap();
    // How it ended is told too: once, on a loaded macOS, it failed and had said nothing.
    assert!(run.status.success() && said(&run).contains("ok    twice"), "{:?}: {}", run.status, said(&run));

    // Without the folder neither name is found, and the error says so at the block.
    let run = sg(&["p.sg"]);
    assert!(said(&run).contains("none of the libraries this `extern` block names was found: `sgfolder_none`, `sgfolder`"), "{}", said(&run));
    let run = sg(&["build", "p.sg", "-o", "bin/q"]);
    assert!(!run.status.success() && said(&run).contains("none of the libraries"), "{}", said(&run));
    // A folder that is not there, and on Linux and macOS one others may write into.
    let run = sg(&["-L", "nowhere", "p.sg"]);
    assert_eq!((run.status.code(), said(&run)), (Some(2), "error: -L nowhere: no such folder\n".to_string()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let open = work.join("open");
        std::fs::create_dir_all(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        let run = sg(&["build", "p.sg", "-L", "open", "-o", "bin/q"]);
        assert!(run.status.code() == Some(2) && said(&run).contains("-L open: others may write into this folder"), "{}", said(&run));
    }
    // `emit-c` links nothing, but says on its first line which of the names it found there.
    let run = sg(&["emit-c", "p.sg", "-L", "lib"]);
    let first = String::from_utf8_lossy(&run.stdout).lines().next().unwrap_or_default().to_string();
    assert!(run.status.success() && first.contains("-lsgfolder") && !first.contains("sgfolder_none"), "{first}{}", said(&run));
    let run = sg(&["emit-c", "p.sg"]);
    assert!(!run.status.success() && said(&run).contains("none of the libraries"), "{}", said(&run));
}

/// The count of blocks a debug build keeps, tried on programs made to leak: a block taken and
/// never given back, one given back that was not taken, and a block a test leaves. A count that
/// does not see them must not let the programs pass. A release build has no count.
#[test]
fn block_count_sees_a_leak() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("block-count");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let program = "void main() {\n    var words = List<string>()\n    words.add(\"one\".repeat(3))\n    print(words.length())\n}\n";
    let tests = "test \"a test\" {\n    var words = List<string>()\n    words.add(\"one\".repeat(3))\n    assert(words.length() == 1)\n}\n";
    let check = "#if SG_COUNT\n    if (sg_blocks_left(\"the program\", 0)) return 1;";
    let cases = [
        ("taken", program, false, check, format!("    (void)malloc(24);\n{check}"), "leak: the program ended with 1 block of memory never given back"),
        ("given", program, false, check, format!("    free((malloc)(24));\n{check}"), "leak: the program gave back 1 block of memory more than it took"),
        ("test", tests, true, "    test->run();\n", "    test->run();\n    (void)malloc(24);\n".to_string(), "leak: the test ended with 1 block of memory never given back"),
    ];
    for (name, source, tests, find, put, report) in cases {
        let sources = sg::Sources::single(source, &format!("{name}.sg"));
        let code = match tests {
            true => sg::emit_c_tests(&sources, true),
            false => sg::emit_c_sources(&sources, true),
        }
        .unwrap();
        assert!(code.contains(find), "{name}: the place to leak at is not in the C");
        let c_file = work.join(format!("{name}.c"));
        std::fs::write(&c_file, code.replacen(find, &put, 1)).unwrap();
        let binary = program_at(&work, name);
        let cc = c_command().args(["-std=c11", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(cc.status.success(), "{name}: {}", String::from_utf8_lossy(&cc.stderr));
        let run = std::process::Command::new(&binary).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(!run.status.success() && said.contains(report) && said.contains("note: safe SG gives back every block it takes, so this is a mistake in sg"), "{name}: the count of blocks does not see a leak that is there, so it cannot be trusted:\n{said}");
    }
    let release = sg::emit_c_sources(&sg::Sources::single(program, "release.sg"), false).unwrap();
    assert!(release.contains("#define SG_COUNT 0\n"));
}

/// A `CancellationSource` set to cancel itself later and then let go is seen by nobody, so the
/// clock does not keep it until its time: a server that sets one for each connection to a minute
/// would otherwise hold every connection's source, and its place on the clock, for that minute
/// (a million of them took 470 MB). The C of the program is made to fail when the clock still
/// holds more than the one source the program keeps.
#[test]
fn a_source_let_go_leaves_the_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("source-let-go");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = "async Result<void, IoError> main() {\n    var outer = CancellationSource()\n    var kept = CancellationSource()\n    kept.cancelAfter(60000)\n    for _ in 0..1000 {\n        var s = CancellationSource()\n        s.cancelAfter(60000)\n        var l = CancellationSource.linked(read outer.token())\n        l.cancelAfter(60000)\n    }\n    var short = CancellationSource()\n    short.cancelAfter(5)\n    _ = await Task.delay(1000, read short.token())\n    print(\"done\")\n    print(kept.isCancelled())\n    return Ok()\n}\n";
    let code = sg::emit_c_sources(&sg::Sources::single(source, "let_go.sg"), false).unwrap();
    let find = "sg_out_put(\"done\\n\", 5);";
    assert!(code.contains(find), "the place to look at the clock is not in the C");
    let put = format!("if (sg_heap_len != 1) {{ fprintf(stderr, \"the clock holds %d\\n\", (int)sg_heap_len); exit(3); }} {find}");
    let c_file = work.join("let_go.c");
    std::fs::write(&c_file, code.replacen(find, &put, 1)).unwrap();
    let binary = program_at(&work, "let_go");
    let cc = c_command().args(["-std=c11", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&binary).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success() && said == "done\nfalse\n", "{said}");
}

/// A const calls no function (choice 1606), so one that would never end is refused at once,
/// at its call, before anything runs: it once ran until a budget of steps was spent.
#[test]
fn const_that_would_spin_is_refused() {
    let source = "int spin() {\n    var n = 0\n    while n >= 0 {\n        n = n + 1 - 1\n    }\n    return n\n}\n\nconst int Spun = spin()\n\nvoid main() {\n    print(Spun)\n}\n";
    let started = std::time::Instant::now();
    let error = sg::emit_c(source, "spin.sg", true).expect_err("a const that calls is refused");
    let error = error.first();
    assert_eq!(error.msg, "a const calls no function");
    assert_eq!(&source[error.span.start..error.span.end], "spin");
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "refusing it took {:?}", started.elapsed());
}

/// A program nests at most 1000 deep (choice 1342), and one nested far deeper is that error,
/// found quickly and in little memory: without the bound the parser, the checker or the reading
/// of the module names (`a.b.b...`) overflowed the stack, took minutes or gigabytes.
#[test]
fn deep_sources_are_errors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("deep-sources");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let n = 100_000;
    let sources = [
        ("parens", format!("void main() {{\n    var x = {}1{}\n    print(x)\n}}\n", "(".repeat(n), ")".repeat(n))),
        ("unary", format!("void main() {{\n    var x = {}1\n    print(x)\n}}\n", "-".repeat(n))),
        ("blocks", format!("void main() {{\n{}{}}}\n", "if true {\n".repeat(n), "}\n".repeat(n))),
        ("chain", format!("void main() {{\n    var x = 1{}\n    print(x)\n}}\n", " + 1".repeat(n))),
        ("calls", format!("int f(int x) {{\n    return x\n}}\n\nvoid main() {{\n    var x = {}1{}\n    print(x)\n}}\n", "f(".repeat(n), ")".repeat(n))),
        ("types", format!("void main() {{\n    {}int{} x = null\n}}\n", "List<".repeat(n), ">".repeat(n))),
        ("members", format!("void main() {{\n    var x = a{}\n}}\n", ".b".repeat(n))),
    ];
    for (name, source) in sources {
        let path = work.join(format!("{name}.sg"));
        std::fs::write(&path, &source).unwrap();
        let started = std::time::Instant::now();
        let loaded = sg::load(&path, false).unwrap();
        let error = sg::emit_c_sources(&loaded, true).expect_err("a program nested 100 000 deep is refused");
        assert_eq!(error.first().msg, "this is nested more than 1000 deep", "{name}");
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{name}: refusing it took {:?}", started.elapsed());
    }
}

/// A function whose values take more than the stack of its thread (choices 1344 and 1345) ends
/// at the guard page below the stack. Without the touching of `sg_probe_stack` its frame was
/// made all at once below the guard, and `smash` wrote into memory that is not this thread's,
/// and the program went on: on Linux the stacks of threads lie next to each other. The large
/// array is in a branch that never runs; C makes the whole frame when the function starts.
#[test]
fn large_frames_touch_their_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("large-frames");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    // `first` starts on a thread of its own, then `second` on the next, whose stack lies below.
    // `second` keeps an array on its stack while `first` calls `victim`.
    let source = "long smash() {\n    var marks = long[8192](4702111234474983745)\n    long sum = 0\n    for m in read marks {\n        sum += m % 7\n    }\n    return sum\n}\n\nlong victim(bool never, int at) {\n    var sum = smash()\n    if never {\n        var big = byte[SIZE]\n        big[at] = 1\n        sum += (long)big[at / 2]\n    }\n    return sum\n}\n\nlong first(Channel<int> go, Sender<int> done, bool never, int at) {\n    _ = go.receive()\n    var result = victim(never, at)\n    _ = done.send(1)\n    return result\n}\n\nlong second(Sender<int> go, Channel<int> done) {\n    var mine = long[400000](1)\n    _ = go.send(1)\n    _ = done.receive()\n    long sum = 0\n    for m in read mine {\n        sum += m\n    }\n    return sum\n}\n\nvoid main(List<string> args) {\n    var go = Channel<int>(1)\n    var done = Channel<int>(1)\n    var goSender = go.sender()\n    var doneSender = done.sender()\n    var a = Task.run(first, go, doneSender, args.length() > 5, (int)args.length() + 100)\n    var b = Task.run(second, goSender, done)\n    var damaged = b.wait()\n    _ = a.wait()\n    print($\"400000 expected, {damaged} found\")\n}\n";
    for (size, ends) in [("16", true), ("10000000", false)] {
        let code = sg::emit_c_sources(&sg::Sources::single(&source.replace("SIZE", size), "frames.sg"), false).unwrap();
        let c_file = work.join(format!("frames{size}.c"));
        std::fs::write(&c_file, code).unwrap();
        let binary = program_at(&work, &format!("frames{size}"));
        // Each task's stack is 8 MB here, as it was before stacks of 1 GB (choice 1821): no frame
        // may be larger than 256 MB (choice 1346), so only a small stack can be jumped over.
        let cc = c_command().args(["-std=c11", "-O2", "-DSG_THREAD_STACK=((size_t)8<<20)", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
        assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
        let run = std::process::Command::new(&binary).output().unwrap();
        let said = String::from_utf8_lossy(&run.stdout).into_owned();
        match ends {
            true => assert!(run.status.success() && said.trim() == "400000 expected, 400000 found", "a small frame: {said}{}", String::from_utf8_lossy(&run.stderr)),
            false => assert!(!run.status.success() && said.is_empty(), "a frame of 10 MB on a stack of 8 MB went on: {said}"),
        }
    }
}

/// A value nested a million deep, of each kind of type that holds itself (a list in an enum, a
/// tree of two links, a chain whose link is its first field, `shared`, a map, a `List?`, an
/// array, a `Result`, a chain owned through an interface), is dropped on a stack of 1 MB (choice
/// 2692): past 256 calls of its drops,
/// from a list on the heap. By the recursion alone each of them ended at the guard of the stack.
#[test]
fn deep_values_are_dropped_on_a_small_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("deep-drop");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = std::fs::read_to_string(root.join("tests/deep/drop.sg")).unwrap();
    let c_file = work.join("drop.c");
    std::fs::write(&c_file, sg::emit_c(&source, "drop.sg", false).unwrap()).unwrap();
    let binary = program_at(&work, "drop");
    let small = ["-DSG_MAIN_STACK=((size_t)1<<20)", "-DSG_THREAD_STACK=((size_t)1<<20)"];
    let cc = c_command().args(["-std=c11", "-O2"]).args(small).arg("-o").arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    let run = output_within(&mut std::process::Command::new(&binary), "drop");
    let said = String::from_utf8_lossy(&run.stdout).into_owned();
    let expected = "a list in an enum\ntwo links\ndispose 0\ndispose 250000\ndispose 500000\ndispose 750000\na link first\nshared\na map\nan optional list\nan array\na result\ntold 750001\ntold 500001\ntold 250001\ntold 1\nthrough an interface\n";
    assert!(run.status.success() && said == expected, "{said}{}", String::from_utf8_lossy(&run.stderr));
}

/// A frame above the mark of its thread is not touched (choice 1836), and one below it still is: a
/// recursion whose function holds 100 KB in a branch that never runs goes down a stack of 8 MB
/// untouched, and is touched near the bottom, where it ends at the guard and is told as a stack
/// that overflowed. Compiled without `-fstack-clash-protection`, so that only `sg_probe_stack`
/// touches the frames.
#[test]
fn large_frames_are_touched_near_the_bottom() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("large-frames-deep");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    // The work after the call keeps the C compiler from making the recursion a loop.
    let source = "long deep(bool never, int at, int n) {\n    if n == 2000000000 {\n        return 0\n    }\n    long sum = deep(never, at, n + 1)\n    if never {\n        var big = byte[100000]\n        big[at] = 1\n        sum += (long)big[at / 2]\n    }\n    return sum + (long)n\n}\n\nvoid main(List<string> args) {\n    var task = Task.run(deep, args.length() > 5, (int)args.length() + 100, 0)\n    print(task.wait())\n}\n";
    let code = sg::emit_c_sources(&sg::Sources::single(source, "deep.sg"), false).unwrap();
    let c_file = work.join("deep.c");
    std::fs::write(&c_file, code).unwrap();
    let binary = program_at(&work, "deep");
    let cc = c_command().args(["-std=c11", "-O2", "-DSG_THREAD_STACK=((size_t)8<<20)", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&binary).output().unwrap();
    let said = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(!run.status.success() && run.stdout.is_empty(), "a recursion of 100 KB frames on 8 MB ended: {said}");
    assert!(said.contains("panic: stack overflow"), "the overflow was not told: {said}");
}

/// A delay waits about as long as it was asked for, also a short one: fifty delays of one
/// millisecond end well within half a second. A clock that wakes only at the ticks of the
/// system's timer (about 16 ms on Windows, where `Task.delay` takes a timer of high resolution)
/// would take some 800 ms. Each delay waits at least its millisecond.
#[test]
fn short_delays_are_short() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("short-delays");
    std::fs::create_dir_all(&work).unwrap();
    let source = "async void main() {\n    var start = Instant.now()\n    for _ in 0..50 {\n        await Task.delay(1)\n    }\n    var waited = start.elapsed()\n    print(waited)\n    print(waited >= Duration.fromMilliseconds(50))\n    print(waited < Duration.fromMilliseconds(500))\n}\n";
    let code = sg::emit_c_sources(&sg::Sources::single(source, "delays.sg"), false).unwrap();
    let c_file = work.join("delays.c");
    std::fs::write(&c_file, code).unwrap();
    let binary = program_at(&work, "delays");
    let cc = c_command().args(["-std=c11", "-O1", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    let run = std::process::Command::new(&binary).output().unwrap();
    let said = String::from_utf8_lossy(&run.stdout).into_owned();
    let lines: Vec<&str> = said.lines().collect();
    assert!(run.status.success() && lines.len() == 3, "{said}{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(lines[1], "true", "fifty delays of 1 ms took {}, less than 50 ms", lines[0]);
    assert_eq!(lines[2], "true", "fifty delays of 1 ms took {}: the clock of delays wakes late", lines[0]);
}

/// On Windows a listener and a datagram socket hold their port alone (`SO_EXCLUSIVEADDRUSE`): one
/// bound to every address of the machine (`":0"`) does not have the port of `127.0.0.1` taken by
/// another socket that asks to share it (`SO_REUSEADDR`), which Windows would otherwise let take it
/// and receive what is sent there, whether the program is interpreted or compiled.
#[cfg(windows)]
#[test]
fn ports_are_held_alone() {
    use std::io::{BufRead, Write};

    #[link(name = "ws2_32")]
    extern "system" {
        fn socket(family: i32, kind: i32, protocol: i32) -> usize;
        fn setsockopt(s: usize, level: i32, name: i32, value: *const u8, len: i32) -> i32;
        fn bind(s: usize, name: *const u8, len: i32) -> i32;
        fn closesocket(s: usize) -> i32;
    }
    // Whether a socket that asks to share the port (`SO_REUSEADDR`) may bind 127.0.0.1:`port`, while
    // another socket has the port on every address.
    let shared_bind = |kind: i32, port: u16| -> bool {
        // Winsock is started by std's first socket.
        drop(std::net::UdpSocket::bind("127.0.0.1:0").unwrap());
        // SAFETY: plain calls of Winsock on a socket made and closed here.
        unsafe {
            let s = socket(2, kind, 0);
            assert_ne!(s, !0, "no socket");
            let one: i32 = 1;
            setsockopt(s, 0xffff, 4, (&one as *const i32).cast(), 4);
            let mut at = [0u8; 16];
            at[0] = 2;
            at[2..4].copy_from_slice(&port.to_be_bytes());
            at[4..8].copy_from_slice(&[127, 0, 0, 1]);
            let bound = bind(s, at.as_ptr(), 16) == 0;
            closesocket(s);
            bound
        }
    };
    // What the check sees: a socket of std, which does not hold its port alone, is taken.
    let plain = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    assert!(shared_bind(2, plain.local_addr().unwrap().port()), "a socket that asks to share the port should take one not held alone");
    drop(plain);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("ports-alone");
    std::fs::create_dir_all(&work).unwrap();
    let source = "Result<void, IoError> main() {\n    var listener = try TcpListener.bind(\":0\")\n    var datagrams = try UdpSocket.bind(\":0\")\n    print(listener.port())\n    print(datagrams.port())\n    try Stdout.flush()\n    var line = \"\"\n    _ = try Stdin.readLine(ref line)\n    return Ok()\n}\n";
    let file = work.join("ports.sg");
    std::fs::write(&file, source).unwrap();
    let code = sg::emit_c_sources(&sg::Sources::single(source, "ports.sg"), false).unwrap();
    let c_file = work.join("ports.c");
    std::fs::write(&c_file, code).unwrap();
    let binary = program_at(&work, "ports");
    let cc = c_command().args(["-std=c11", "-O1", "-o"]).arg(&binary).args(c_input(&c_file)).args(system_libs(&work)).output().unwrap();
    assert!(cc.status.success(), "{}", String::from_utf8_lossy(&cc.stderr));
    let ways = [("interpreted", std::process::Command::new(env!("CARGO_BIN_EXE_sg")).arg(&file).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap()),
        ("compiled", std::process::Command::new(&binary).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap())];
    for (how, mut child) in ways {
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut port = |what: &str| -> u16 {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            line.trim().parse().unwrap_or_else(|_| panic!("{how}: no port of the {what}: {line:?}"))
        };
        let (listener, datagrams) = (port("listener"), port("datagram socket"));
        assert!(!shared_bind(1, listener), "{how}: another socket took the port of the listener");
        assert!(!shared_bind(2, datagrams), "{how}: another socket took the port of the datagram socket");
        child.stdin.take().unwrap().write_all(b"\n").unwrap();
        assert!(child.wait().unwrap().success(), "{how}: the program failed");
    }
}

/// `Log` colours the word of the level only when the standard error is a terminal, and not with
/// `NO_COLOR` set or `TERM=dumb` (choice 1455); into a pipe it never does (the golden files). The
/// terminal is a pseudo terminal on Linux and macOS, and a pseudo console on Windows, made by
/// `tests/sender.c show`, which shows what the console shows: there the console writes the
/// colours again in codes of its own, so only that the colour is there is looked at.
#[test]
fn log_colours() {
    const SOURCE: &str = "void main() {\n    Log.info(\"green\")\n    Log.error(\"red\")\n}\n";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("target").join("log-colours");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("colours.sg");
    std::fs::write(&source, SOURCE).unwrap();
    let binary = build_compiled(SOURCE, "log-colours");
    let terminal = Terminal::new(&work);
    let ways: Vec<(&str, Vec<std::ffi::OsString>)> = vec![("interpreted", vec![env!("CARGO_BIN_EXE_sg").into(), source.into()]), ("compiled", vec![binary.into()])];
    let mut failures = Vec::new();
    for (way, command) in &ways {
        for (setting, coloured) in [(None, true), (Some(("NO_COLOR", "1")), false), (Some(("TERM", "dumb")), false)] {
            let shown = terminal.run(command, setting);
            let seen = coloured_level(&shown, "INFO", "32m") && coloured_level(&shown, "ERROR", "31m");
            let plain = shown.contains("INFO  green") && shown.contains("ERROR red");
            if seen != coloured || (!coloured && !plain) {
                failures.push(format!("{way} with {setting:?}: {shown:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The line of `level` has a colour that ends in `colour` before the word.
fn coloured_level(shown: &str, level: &str, colour: &str) -> bool {
    shown.split(['\r', '\n']).any(|line| line.find(level).is_some_and(|at| line[..at].contains(colour)))
}

#[cfg(unix)]
struct Terminal;

#[cfg(unix)]
impl Terminal {
    fn new(_work: &Path) -> Self {
        Terminal
    }

    /// What `command` wrote to its standard error, a pseudo terminal.
    fn run(&self, command: &[std::ffi::OsString], setting: Option<(&str, &str)>) -> String {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        extern "C" {
            fn posix_openpt(flags: i32) -> i32;
            fn grantpt(fd: i32) -> i32;
            fn unlockpt(fd: i32) -> i32;
            fn ptsname(fd: i32) -> *const std::ffi::c_char;
            fn fcntl(fd: i32, command: i32, ...) -> i32;
        }
        const O_RDWR: i32 = 2;
        const F_SETFL: i32 = 4;
        #[cfg(target_os = "macos")]
        const O_NONBLOCK: i32 = 4;
        #[cfg(not(target_os = "macos"))]
        const O_NONBLOCK: i32 = 0o4000;
        // SAFETY: a new pseudo terminal, whose name is copied at once; the descriptor is owned by
        // the `File` from then on.
        let (mut master, name) = unsafe {
            let fd = posix_openpt(O_RDWR);
            assert!(fd >= 0 && grantpt(fd) == 0 && unlockpt(fd) == 0, "no pseudo terminal");
            let name = std::ffi::CStr::from_ptr(ptsname(fd)).to_str().unwrap().to_string();
            (std::fs::File::from_raw_fd(fd), name)
        };
        let slave = std::fs::OpenOptions::new().read(true).write(true).open(&name).unwrap();
        // Kept open until what was written is read: a terminal whose last end closes may drop
        // what it still holds (macOS).
        let kept = slave.try_clone().unwrap();
        let mut run = std::process::Command::new(&command[0]);
        run.args(&command[1..]).env_remove("NO_COLOR").env("TERM", "xterm");
        if let Some((name, value)) = setting {
            run.env(name, value);
        }
        run.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(slave);
        let mut child = run.spawn().unwrap();
        drop(run);
        // The few lines fit in what the terminal holds: they are read after the program ends.
        child.wait().unwrap();
        // SAFETY: the descriptor of `master`, open.
        unsafe { fcntl(std::os::fd::AsRawFd::as_raw_fd(&master), F_SETFL, O_NONBLOCK) };
        let mut shown = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(n @ 1..) = master.read(&mut buffer) {
            shown.extend_from_slice(&buffer[..n]);
        }
        drop(kept);
        String::from_utf8_lossy(&shown).into_owned()
    }
}

#[cfg(windows)]
struct Terminal {
    sender: PathBuf,
}

#[cfg(windows)]
impl Terminal {
    fn new(work: &Path) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let sender = program_at(work, "sender");
        let cc = c_command().arg("-o").arg(&sender).arg(root.join("tests/sender.c")).args(system_libs(work)).output().unwrap();
        assert!(cc.status.success(), "the C compiler rejected the sender:\n{}", String::from_utf8_lossy(&cc.stderr));
        Terminal { sender }
    }

    /// What the pseudo console showed while `command` wrote to it.
    fn run(&self, command: &[std::ffi::OsString], setting: Option<(&str, &str)>) -> String {
        let mut line = std::ffi::OsString::new();
        for part in command {
            line.push("\"");
            line.push(part);
            line.push("\" ");
        }
        let mut run = std::process::Command::new(&self.sender);
        run.arg("show").arg(line).env_remove("NO_COLOR").env_remove("TERM");
        if let Some((name, value)) = setting {
            run.env(name, value);
        }
        let output = run.stdin(std::process::Stdio::null()).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

/// The official packages (choices 2266-2275): the table of the compiler that says which package a
/// type is in (`OFFICIAL_PACKAGES`, for the hint of 2273) names each package of `packages/` and
/// exactly the public types of its root files; each has the `package` line of its address; and none
/// writes `unsafe`, so that a program takes them without allowing it, but `netoptions`, which calls
/// the system's functions of sockets on a socket's handle (choice 2323) and whose tests allow it.
#[test]
fn official_packages_are_as_the_compiler_says() {
    let root = packages_root();
    let mut folders: Vec<String> = std::fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir()).map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    folders.sort();
    let mut listed: Vec<String> = sg::source::OFFICIAL_PACKAGES.iter().map(|(name, _)| name.to_string()).collect();
    listed.sort();
    assert_eq!(folders, listed, "the folders of `packages/` and `OFFICIAL_PACKAGES`");
    for (name, types) in sg::source::OFFICIAL_PACKAGES {
        let folder = root.join(name);
        let project = std::fs::read_to_string(folder.join("sg.project")).unwrap();
        assert!(project.lines().any(|line| line == format!("package sg-lang.org/{name}")), "{name}: {project}");
        let mut public = Vec::new();
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "sg") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let writes_unsafe = text.split(|c: char| !c.is_alphanumeric()).any(|word| word == "unsafe");
            assert_eq!(writes_unsafe, *name == "netoptions", "{} writes `unsafe`: {writes_unsafe}", path.display());
            for line in text.lines() {
                let Some(rest) = line.strip_prefix("public struct ").or_else(|| line.strip_prefix("public enum ")).or_else(|| line.strip_prefix("public union ")) else { continue };
                public.push(rest.split(|c: char| !c.is_alphanumeric()).next().unwrap().to_string());
            }
        }
        if *name == "netoptions" {
            let tests = std::fs::read_to_string(folder.join("tests/sg.project")).unwrap();
            assert!(tests.lines().any(|line| line == "require netoptions sg-lang.org/netoptions 0.1.0 unsafe"), "{tests}");
        }
        public.sort();
        let mut types: Vec<String> = types.iter().map(|ty| ty.to_string()).collect();
        types.sort();
        assert_eq!(public, types, "the public types of the package `{name}`");
    }
}
