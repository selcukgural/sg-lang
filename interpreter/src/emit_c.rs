//! The first back end: writes a checked program as C.
//!
//! The checker has already done the work that makes a program safe; what is left to run time
//! are the same data-dependent failures the interpreter reports, with the same messages:
//! overflow, a shift count outside the bits of the type, division by zero, a cast that does
//! not fit (from a fractional number too), a code that is no character, `assert` and `panic`.
//! A panic of a cast or of an overflow names the method that does not panic, as the
//! interpreter's does.
//!
//! Only a part of the language is compiled so far: integers, `float` and `double` (with their
//! constants, `parse`, the conversions that do not panic, the math of `<math.h>`, and printed with
//! the fewest digits by Dragonbox, `shortest.rs`), `bool`, `char` (with the Unicode tables of
//! `unicode.rs` in a program that tests or changes the case of a character or a text),
//! text (with `trim`, the searches, the iterators `chars`, `split`, `splitWhitespace` and `lines`,
//! `replaceAll` and `repeat`, `write` and `clear`, which add to a text where it is, as `f.write` does, and the width and the
//! letter after a value in `$"..."`), functions, structs,
//! enums with methods, `match` and `is` (with patterns inside patterns, `or`, ranges, `null`, `true` and
//! `false`, and on text, a `bool` and a `T?`; the names of `is` reach along `&&`, those of `is not` along `||`
//! and past an `if` that leaves), `Result` and `try`, `List`, `HashMap` and `HashSet`, arrays and
//! slices, numbers read out of bytes and written into them (`fromLittleEndian`, `toBigEndian`), function values, `T*` and `new`, `T?`, `read` and `ref`, `print` and `printError`, files
//! read and written whole or piece by piece, as text or as bytes (`StreamReader`, `StreamWriter`,
//! `File.openAppend`, and `Stdin`, `Stdout` and `Stderr` as such streams), the command line and `exit` (see `IO_RUNTIME`),
//! `shared`, `weak` and `shared checked` values with the `as` blocks, `this` with a type and the leak
//! report (see `SHARED_RUNTIME`), tasks, `locked` values and the `lock` block, async functions,
//! `await`, `Task.delay`, cancellation and lists of tasks with `Task.whenAll` and `Task.whenAny` (see
//! `TASK_RUNTIME`), input and output the async way (see `ASYNC_IO_RUNTIME`), and the network,
//! `TcpListener` and `TcpStream`, without async (see `NET_RUNTIME`) and with it, on a loop of epoll or
//! kqueue that each socket goes on once, or of AFD on a completion port on Windows (see
//! `NET_ASYNC_RUNTIME`), and the reader of a connection, a `StreamReader` that borrows it
//! (see `sg_reader` in `IO_RUNTIME`), and raw memory: a `raw T` is a `T*`, an item of it is reached
//! where it is with nothing checked, and `Memory.allocate` is `calloc` behind the tests of its count
//! (see `RAW_RUNTIME`), and the functions of C an `extern` block declares, called directly through an
//! inline adapter, with `CString` and `buffer.pointer()` (see `FFI_RUNTIME` and `foreign_func`), and
//! structs of plain data by value, and types of C declared and never defined, only pointed at. A
//! `IDisposable` struct has a byte that a move sets, and its drop calls its `dispose` first when the
//! byte is not set (see `struct_decl`). The clock is the language's own module, written in SG and
//! compiled as a module of the program is; only its two readings are C (see `CLOCK_RUNTIME`). So are
//! random numbers; only the random bytes of the system are C (`sg_entropy`, which the key of a hash
//! table is drawn with too). So are folders, paths and the environment (`Directory`, `FileInfo`,
//! `Path`, `Environment`); the calls of the system under them, and `File.delete`, `File.move`,
//! `File.replace` and `File.copy`, are C (see `FILES_RUNTIME`), and so is the running of another
//! program under `Command` and `Process` (see `PROCESS_RUNTIME`, with the reader of a pipe in
//! `PROCESS_PIPES_RUNTIME` and the async wait in `PROCESS_ASYNC_RUNTIME`), and so are the datagrams
//! of `UdpSocket` and the addresses of `SocketAddress`, whose sockets are C (see `UDP_RUNTIME`, the
//! async calls on the loop of the network in `NET_ASYNC_RUNTIME`, and a lookup on a thread in
//! `UDP_ASYNC_RUNTIME`). An async method is
//! an async function with `this` in front of its parameters. A function of the module takes the
//! place of its call as one more parameter, so a panic inside it is shown at the program's line
//! (see `Emitter::tracked`). A type
//! alias is the type it names. Anything else is an error
//! that names what is missing, so nothing is compiled wrongly in silence.
//!
//! The runtime's C, the part that is the same in every program that uses it, is in files of its
//! own, `src/runtime/*.c` (choice 2589), one for each constant named here (`RUNTIME` is `core.c`,
//! `IO_RUNTIME` is `io.c`), taken in with `include_str!`; `src/runtime/README.md` says what each
//! holds and when a program carries it. What is written for each program, its types, functions and
//! the glue between them, is made here.
//!
//! How values are represented: the integer types are fixed-size C integers (`int8_t` to `uint64_t`), and
//! `float` and `double` are C's, computed with no fused multiply-add (see `RUNTIME`); a
//! struct is a C struct passed by value; `read T` / `ref T` are pointers; a `string` is its
//! bytes, a length and a capacity, and a `read string` is a pointer and a length. A `char` is a
//! `uint32_t`, and what goes over a text is a small struct (`sg_iter`) whose parts are `read string`s
//! into the text. A `T*` is a
//! pointer to one `malloc`ed `T`. A `T*?` is the same pointer, where `NULL` is `null`: it
//! costs nothing. Any other `T?` is the value and a flag beside it. An enum is a tag and,
//! beside it, room for the largest variant (a C union); a `match` is a chain of tests on the tag.
//! An arm with patterns inside tests the tags and the values it names, joined by `&&`; an arm
//! on text is a test of the length and of the bytes (`sg_eq`). A range is two comparisons and a
//! `or` is `||`; an `or` with names is opened into one pattern for each way to match, and the way
//! that matched sets the names (`take_apart_choices`).
//! A `shared T` and a `weak T` are a pointer to the value, with the counts in front of it (see
//! `SHARED_RUNTIME`), so what a `shared T` holds is reached as through a `T*`; `share`, `weak`
//! and the end of an owner change the counts. Where the checker opened a `shared checked` value
//! (`Open`), the access is checked against the borrows of it in progress; a borrow that lasts
//! (`sg_guard`) is declared at the start of the function and let go where the checker said it
//! ends (`Within`, the end of the statement) and on every way out (it is a `Local` with a drop
//! line). The receiver of a method that changes it is lent in two steps: the receiver and the
//! arguments are computed into variables, then it is lent to change (`reserved`).
//! A task is a thread of the system: `Task.run` calls the starter of the function's type
//! (`task_starter`), which puts the function and its arguments into one block with the thread and
//! the place for what it returns, and a `Task<R>` points to that block; `wait` joins the thread. A
//! `shared locked T` is a `shared T` with a mutex in front of its counts; `lock` takes the values
//! in the order of their addresses and gives them back on every way out of the block (a `Local`
//! whose drop line does it). Only a program with tasks or `locked` values has `SG_THREADS`, and
//! with it a panic that holds the output, one print block for each thread, standard streams that
//! several tasks can use, and a lock on the list of the leak report.
//! An async function is a machine (`async_func`): its parameters, variables and temporaries live in a
//! frame, its body comes back to where it stopped with a jump, and it gives `true` when it has ended
//! and `false` when it has to wait. `await f()` runs `f` in a frame inside the caller's; a call
//! without `await` is a task, one block with the frame inside, that the pool of `TASK_RUNTIME` runs.
//! `await File.readTextAsync(path)` puts the work into the frame and hands it to a thread of input
//! and output, which wakes the task when it is done (`await_io`); what the block of a reader or a
//! writer can do is done in place (`await_writer`). A writer an async task drops goes on the task's
//! list, and the function awaits its closing on such a thread where it was dropped (`closing_line`).
//! A `Result<T, E>` is such an enum with the variants `Ok(T value)` and `Error(E cause)`; `try`
//! is one test on the tag and, on an error, a `return`. A `List<T>` is a pointer to its items,
//! a length and a capacity; `xs[i]` is the item where it is, behind a check of the index, and
//! `addAll` is one test for room and a `memcpy` (the items are `ICopyable`). In a checked build an
//! index or an end of a range written `a + c` is tested for overflow with the place: the sum wraps,
//! and an overflow is told only where the check of the place fails (`index_sum`, `sg_sum`).
//! A sum kept in a loop (`sum += b`) runs without its overflow test for as many rounds as it
//! has room for: the loop is written twice, and the second copy, with the test, takes over
//! (`counted_loop`, `sums.rs`).
//! An assignment computes its right side first (into a C variable when the place is more than a
//! variable), then takes the address of the place, so an item is found after the right side has
//! grown its list.
//!
//! An array `T[N]` is a C array inside a struct, so that it is passed, returned and copied by
//! value like any other value: it lies where its variable or its field lies, and nothing is
//! allocated for it. A slice (`read T[]`, `ref T[]`) is a window: a pointer to the first item
//! and a count, whatever the items are kept in. A range `xs[a..b]` checks its two ends once and
//! gives such a window; an index into a window is checked against the count. `sort` and
//! `reverse` on a window move the items where they are, with the list's merge sort.
//!
//! A value of an interface of the program's own (choices 2915-2929): `read IShape`, `ref IShape`
//! and `IShape*` are one C type, two words passed by value as a window is: where the value lies
//! and the table of its type for the interface (`sg_I_...`, `need`). The table is one static
//! block for each pair of a type and an interface the code makes a value of (`table`): the size
//! and the alignment of the type, what drops a value of it, its name, one address for each
//! method in the order `InterfaceDecl::table` gives, and the addresses of the tables of the same
//! type for the interfaces under that one, so a value of an interface becomes one of an
//! interface under it by one load. A call goes through a small function of the interface
//! (`sg_ic_...`) that loads the address and calls it; what it reaches is a function made for
//! the method of the type (`sg_tm_...`), which takes the value where it lies, so that every
//! call is of a C type that matches. An `IShape*` owns the value: its drop runs the drop of
//! the type behind it and frees the block, counting how deep it is as the drop of a type that
//! holds itself does. An `IShape*?` is those two words and a flag. The table types and the
//! tables are written once every body is (`interfaces_written`).
//!
//! Writing and comparing: for each struct, enum and list that is written or compared, one
//! helper is made that writes it into a text (`sg_show_...`) and one that tells whether two
//! are equal (`sg_same_...`). They call the `format`, `equals` and `compare` a struct or an
//! enum wrote.
//!
//! Borrows inside values: a field that borrows is the same pointer a borrowed variable is,
//! and a function value is the address of the function.
//!
//! Hash tables: a `HashMap` and a `HashSet` keep their entries one after the other and, beside
//! them, the slots that find an entry from the hash of its key (see `TABLE`). The hash has a
//! key drawn when the program starts.
//!
//! Who frees: the checker has decided who owns each value, so the back end only follows it.
//! An owned value is dropped where its variable ends. A use that moves the value (marked by
//! the checker) empties the place it came from, so the later drop finds nothing to free.
//!
//! Order: `try`, `??` and `replace` are written as GNU statement expressions (clang and gcc
//! both have them), so they run where they stand, between what is written before and after.
//!
//! Leaving from inside an expression: `try` and `?? return` can leave the function in the
//! middle of a statement. They are compiled where nothing that would have to be freed has been
//! computed before them in that statement (see `Emitter::head`); elsewhere they are an error
//! that asks for a name.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::source::Sources;
use crate::sums;
use crate::types::{FloatTy, IntTy, Net, TextIter, Ty};

type Res<T> = Result<T, Diag>;

/// The helpers of the runtime that write a fractional number as text (`sg_shortest`): a
/// program that calls none of them has no tables of powers of ten.
const FLOAT_WRITERS: [&str; 7] =
    ["sg_shortest", "sg_put_double", "sg_put_float", "sg_fixed", "sg_fcast_", "sg_assert_fail_d", "sg_assert_fail_f"];

/// What a program built without an operating system (`sg build --freestanding`) has in place of
/// the headers of the C library: only the headers C promises there, and the little of the C
/// library the runtime uses, written here. What the runtime writes to the standard error is the
/// text of a panic, gathered into one buffer for the program's `onPanic`; what it would write
/// to the output goes nowhere (the checker refuses `print`). `malloc` and the others go to the
/// program's `allocate` and `release` (see `FREESTANDING_RUNTIME`). `memcpy`, `memmove`,
/// `memset` and `memcmp` are the compiler's builtins, which inline what they can and otherwise
/// call the functions of those names, as a C compiler does on its own for a copy of a struct.
const FREESTANDING_PRELUDE: &str = include_str!("runtime/freestanding_prelude.c");

/// The C a program built without an operating system has in place of the headers of the C
/// library, for the test that holds its `vsnprintf` to the C library's.
pub fn freestanding_prelude() -> &'static str {
    FREESTANDING_PRELUDE
}

/// What a program built without an operating system has after the runtime: the end of a panic,
/// which hands its text to the program's `onPanic`, and the functions of memory a C compiler
/// calls, weak so that those of the machine's own code take their place.
const FREESTANDING_RUNTIME: &str = concat!("\n", include_str!("runtime/freestanding.c"));

/// The division of 128 bits, as the C compiler's library has it, for a program without an
/// operating system: written after `FREESTANDING_RUNTIME`.
const FREESTANDING_DIVISION: &str = concat!("\n", include_str!("runtime/freestanding_division.c"));

/// The functions of the standard headers of C the runtime includes (`<math.h>`, `<stdio.h>`,
/// `<stdlib.h>`, `<string.h>`, `<time.h>` and the others C11 names), whether the runtime calls
/// them or not: an `export` function of one of these names would clash with its declaration or
/// take its place in the whole program.
const C_LIBRARY: &[&str] = &[
    // <math.h>
    "acos", "asin", "atan", "atan2", "cos", "sin", "tan", "acosh", "asinh", "atanh", "cosh", "sinh", "tanh", "exp", "exp2", "expm1",
    "frexp", "ilogb", "ldexp", "log", "log10", "log1p", "log2", "logb", "modf", "scalbn", "scalbln", "cbrt", "fabs", "hypot", "pow",
    "sqrt", "erf", "erfc", "lgamma", "tgamma", "ceil", "floor", "nearbyint", "rint", "lrint", "llrint", "round", "lround", "llround",
    "trunc", "fmod", "remainder", "remquo", "copysign", "nan", "nextafter", "nexttoward", "fdim", "fmax", "fmin", "fma",
    // <stdio.h>
    "remove", "rename", "tmpfile", "tmpnam", "fclose", "fflush", "fopen", "freopen", "setbuf", "setvbuf", "fprintf", "fscanf", "printf",
    "scanf", "snprintf", "sprintf", "sscanf", "vfprintf", "vfscanf", "vprintf", "vscanf", "vsnprintf", "vsprintf", "vsscanf", "fgetc",
    "fgets", "fputc", "fputs", "getc", "getchar", "gets", "putc", "putchar", "puts", "ungetc", "fread", "fwrite", "fgetpos", "fseek",
    "fsetpos", "ftell", "rewind", "clearerr", "feof", "ferror", "perror", "fileno", "flockfile", "funlockfile", "fdopen",
    // <stdlib.h>
    "atof", "atoi", "atol", "atoll", "strtod", "strtof", "strtold", "strtol", "strtoll", "strtoul", "strtoull", "rand", "srand",
    "aligned_alloc", "calloc", "free", "malloc", "realloc", "abort", "atexit", "at_quick_exit", "exit", "_Exit", "getenv",
    "quick_exit", "system", "bsearch", "qsort", "abs", "labs", "llabs", "div", "ldiv", "lldiv", "mblen", "mbtowc", "wctomb",
    "mbstowcs", "wcstombs", "posix_memalign", "setenv", "unsetenv", "mkstemp", "realpath",
    // <string.h>
    "memcpy", "memmove", "strcpy", "strncpy", "strcat", "strncat", "memcmp", "strcmp", "strcoll", "strncmp", "strxfrm", "memchr",
    "strchr", "strcspn", "strpbrk", "strrchr", "strspn", "strstr", "strtok", "memset", "strerror", "strlen", "strdup", "strndup",
    // <time.h>, <signal.h>, <setjmp.h>, <locale.h>, <ctype.h>
    "clock", "difftime", "mktime", "time", "asctime", "ctime", "gmtime", "localtime", "strftime", "timespec_get", "signal", "raise",
    "setjmp", "longjmp", "setlocale", "localeconv", "isalnum", "isalpha", "isblank", "iscntrl", "isdigit", "isgraph", "islower",
    "isprint", "ispunct", "isspace", "isupper", "isxdigit", "tolower", "toupper",
];

/// The runtime's C, every part of it, as `c_names_taken` reads it.
const RUNTIME_PARTS: &[&str] = &[
    FREESTANDING_PRELUDE, FREESTANDING_RUNTIME, FREESTANDING_DIVISION, RUNTIME, RAW_RUNTIME, CLOCK_RUNTIME, FFI_RUNTIME, TABLE,
    STATIC_RUNTIME, TEST_SUPPORT, SHARED_RUNTIME, TASK_RUNTIME, WHEN_TOLD_RUNTIME, CHAN_RUNTIME, SELECT_RUNTIME, NET_RUNTIME, UDP_RUNTIME, SIGNALS_RUNTIME,
    UDP_ASYNC_RUNTIME, NET_ASYNC_RUNTIME, PROCESS_PIPES_RUNTIME, PROCESS_ASYNC_RUNTIME, PROCESS_RUNTIME, FILES_RUNTIME, ROOT_RUNTIME, IO_RUNTIME,
    ASYNC_IO_RUNTIME, TEST_RUNNER, LEAKS,
];

/// Whether an `export` function, or a type the header of a library names (choice 2801), may not
/// be named `name` in C, and why: a name the code SG writes uses for its own (its prefixes); a name C keeps for itself and the system, one that
/// starts with `_` (choice 2799); a function of C's library or of the system that the runtime
/// calls, which a function of that name would clash with or replace in the whole program
/// (choice 1334); or a name a header the runtime includes declares or defines, on any of the
/// systems SG builds for (choices 2794, 2798), so that a library written on one builds on
/// all. The names the runtime calls are read from its C, so the list keeps up with it; those of
/// the headers are in `src/c_system_names.txt`, which the test `system_names.rs` checks on each
/// system and can write.
pub fn c_name_taken(name: &str) -> Option<String> {
    static CALLED: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    if let Some(prefix) = ["sg_", "SG_", "f_", "S_", "E_", "v_"].into_iter().find(|prefix| name.starts_with(prefix)) {
        return Some(format!("the names that start with `{prefix}` belong to the code SG writes"));
    }
    if name.starts_with('_') {
        return Some("C keeps the names that start with `_` for itself and the system".to_string());
    }
    let called = CALLED.get_or_init(|| RUNTIME_PARTS.iter().flat_map(|part| called_in(part)).collect());
    if C_LIBRARY.contains(&name) || called.contains(name) {
        return Some(format!("`{name}` is a function of C's library or of the system, which the code SG writes uses"));
    }
    match system_name(name) {
        true => Some(format!("`{name}` is declared by a header of C's library or of the system that the code SG writes includes, on Linux, macOS or Windows")),
        false => None,
    }
}

/// Whether `name` is one of `src/c_system_names.txt`, read back from what `build.rs` makes of
/// it into one block of bytes, in their order, and found by halves: no name is allocated alone.
fn system_name(name: &str) -> bool {
    /// The names one after the other, and where each starts and ends.
    type Names = (Vec<u8>, Vec<(u32, u32)>);
    static NAMES: std::sync::OnceLock<Names> = std::sync::OnceLock::new();
    let (text, at) = NAMES.get_or_init(|| {
        let bytes: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/c_system_names.bin"));
        let (mut text, mut places) = (Vec::with_capacity(bytes.len() * 2), Vec::new());
        let (mut before, mut at) = (0..0, 0);
        // A count, which may be any byte, then the rest up to the line end.
        while at < bytes.len() {
            let end = at + 1 + bytes[at + 1..].iter().position(|b| *b == b'\n').expect("each name ends a line");
            let start = text.len();
            text.extend_from_within(before.start..before.start + bytes[at] as usize);
            text.extend_from_slice(&bytes[at + 1..end]);
            before = start..text.len();
            places.push((start as u32, text.len() as u32));
            at = end + 1;
        }
        (text, places)
    });
    at.binary_search_by(|(start, end)| text[*start as usize..*end as usize].cmp(name.as_bytes())).is_ok()
}

/// The names in a piece of C that come right before a `(`: the functions and the macros it
/// calls or defines. Comments, texts and characters are left out, and so are the members called
/// through a pointer (`task->run(task)`).
fn called_in(code: &str) -> Vec<String> {
    let mut names = Vec::new();
    let bytes = code.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"/*") {
            at = code[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
        } else if bytes[at..].starts_with(b"//") {
            at = code[at..].find('\n').map_or(bytes.len(), |end| at + end);
        } else if bytes[at] == b'"' || bytes[at] == b'\'' {
            let quote = bytes[at];
            at += 1;
            while at < bytes.len() && bytes[at] != quote {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at += 1;
        } else if bytes[at].is_ascii_alphabetic() || bytes[at] == b'_' {
            let start = at;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            let member = code[..start].ends_with('.') || code[..start].ends_with("->");
            if bytes.get(at) == Some(&b'(') && !member {
                names.push(code[start..at].to_string());
            }
        } else if bytes[at].is_ascii_digit() {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    names
}

/// The functions of `FREESTANDING_DIVISION`, for a test that holds them to the C compiler's.
pub fn freestanding_division() -> &'static str {
    FREESTANDING_DIVISION
}

/// What every compiled program starts with: the checks, written once.
const RUNTIME: &str = include_str!("runtime/core.c");

/// Raw memory: `Memory.allocate<T>(n)` is zeroed memory from `calloc`, behind the tests the
/// interpreter makes too; nothing about raw memory is checked after that, since it is written
/// inside `unsafe` (the interpreter checks reads and writes against its blocks, compiled code
/// leaves them to the sanitizers).
const RAW_RUNTIME: &str = concat!("\n", include_str!("runtime/raw.c"));

/// `Task.processorCount()` (1856): how many processors the program may run on, at least 1, as
/// Rust's `available_parallelism` counts them so the interpreter gives the same. On Linux the
/// processors of its affinity, no more than the quota of its cgroup (`cpu.max` of cgroup v2, under
/// `/sys/fs/cgroup`, at its own level and each above it); on macOS those on line; on Windows the
/// processors of its affinity, or every active one of every group where it has the whole system's.
const PROCESSORS_RUNTIME: &str = concat!("\n", include_str!("runtime/processors.c"));

/// The two clocks the language's own module reads (`Clock.monotonic()`, `Clock.wall()`): the
/// nanoseconds of the monotonic clock, and of the clock of the system since 1970.
const CLOCK_RUNTIME: &str = concat!("\n", include_str!("runtime/clock.c"));

/// The processor's own instructions for CRC-32 and SHA-256 (choices 1656, 1657): ARMv8's `crc32`
/// and SHA2, x86-64's PCLMULQDQ and SHA-NI, each used only when the processor says it has them,
/// asked once (`sysctlbyname` on macOS, `getauxval` on Linux, `IsProcessorFeaturePresent` on
/// Windows, `cpuid` on x86-64). Where it has none, or when the program runs without an operating
/// system, `sg_crc32_hw` gives -1 and `sg_sha256_hw` false, and `std` works the sums out in SG:
/// the same bytes either way, which the tests hold the two to.
const HARDWARE_HASH_RUNTIME: &str = concat!("\n", include_str!("runtime/hardware_hash.c"));

/// What a program that calls C needs: the name a C function has for the linker, written as
/// a label of its declaration so that it clashes with no header the runtime includes (see
/// `foreign_func`), and `CString`, the bytes of a text and a zero byte, from `malloc`.
const FFI_RUNTIME: &str = concat!("\n", include_str!("runtime/ffi.c"));

/// The libraries the C compiler links a program with: the line `emit` writes first.
pub fn link_flags(code: &str) -> Vec<String> {
    match code.lines().next().and_then(|line| line.strip_prefix("/* sg-link:")) {
        Some(rest) => rest.trim_end_matches("*/").split_whitespace().map(str::to_string).collect(),
        None => Vec::new(),
    }
}

/// Where the program first holds a `vector`, if it does: the line `emit` writes after the
/// libraries (choice 2417).
pub fn vector_site(code: &str) -> Option<String> {
    code.lines().take(2).find_map(|line| line.strip_prefix("/* sg-vector: ")).map(|rest| rest.trim_end_matches(" */").to_string())
}

/// The hash table behind a `HashMap` or a `HashSet`, written once for each type of table.
/// The entries lie one after the other in `entries`, in the order they were added; the slots
/// find them as Rust's hashbrown finds its own (choice 1882): `ctrl` holds a byte for each slot,
/// the top seven bits of the hash of the key of the entry there or a mark for a slot free, with a
/// copy of the first eight at the end, and `index` the entry's place. A search reads eight bytes
/// of `ctrl` at once and compares the key only of an entry whose seven bits agree, so it seldom
/// turns at a branch it did not expect. `room` is how many slots never used may still be taken
/// before the slots are made anew from the entries. An entry that is removed is replaced by the
/// last one. `@N` is the name of the type,
/// `@K` the key, `@P` the key as it is given to look something up; the lines between `@V{`
/// and `@V}` are for a map only.
const TABLE: &str = concat!("\n", include_str!("runtime/table.c"));

/// What a program with a type that holds values of its own type needs: the list on the heap that
/// drops such a value past `SG_DEEP` calls of its drops (choice 2692, see `Emitter::deep`).
const DEEP_RUNTIME: &str = concat!("\n", include_str!("runtime/deep.c"));

/// What a program with a static found where it is first used needs. `state` is 0 before, 1
/// while a thread finds the value, 2 after; once a thread reads 2 with an acquire load, the
/// value is there, so a static found already costs a load and a branch. A thread that finds
/// the value being found by another waits for it: what finds a value never waits itself (the
/// checker sees to it), so the wait ends. One that finds it being found by itself, or by a
/// thread that waits for a static this thread is finding, would wait for ever, and panics: a
/// circle the checker cannot see, through a function value. Without other threads, being
/// found is being found by this one; without an operating system the core spins, since there
/// is no lock to wait on.
const STATIC_RUNTIME: &str = concat!("\n", include_str!("runtime/static.c"));

/// What a debug build has before the runtime (choice 2493): the one function every panic calls
/// before anything else, so that a breakpoint on it stops a program in a debugger where it
/// panics, with the frames of the program above it. It is never put inside its caller, and the
/// empty assembly keeps a C compiler that optimises from dropping the call.
const PANIC_STOP: &str = "/* Every panic calls this first: `break sg_panic_stop` stops a program where it panics. */\n__attribute__((noinline, unused)) static void sg_panic_stop(void) { __asm__(\"\"); }\n";

/// The three ways a panic starts (a machine without a system, a program with threads, any
/// other), each calling `sg_panic_stop` first in a debug build. A release build has the text
/// as it is.
const PANIC_STARTS: [&str; 3] = [
    "#define SG_PANIC_START() sg_fs_panic_start()\n",
    "#define SG_PANIC_START() sg_panic_start()\n",
    "#define SG_PANIC_START() (sg_out_end(), fflush(stdout))\n",
];

fn stopping(runtime: &'static str, debug: bool) -> std::borrow::Cow<'static, str> {
    if !debug {
        return std::borrow::Cow::Borrowed(runtime);
    }
    let mut text = runtime.to_string();
    for start in PANIC_STARTS {
        let call = start.trim_end().strip_prefix("#define SG_PANIC_START() ").expect("a way a panic starts");
        text = text.replace(start, &format!("#define SG_PANIC_START() (sg_panic_stop(), {call})\n"));
    }
    std::borrow::Cow::Owned(text)
}

/// What a debug build has before its types (choices 2490 and 2495). A `char` under a name of
/// its own. How the tag of an enum is an enum of C of one byte: `packed` makes it the smallest
/// integer its words fit; MSVC makes every enum an `int` whatever `packed` says, and Clang with
/// it on Windows, so there the integer is written as the enum's type, which C has from C23 and
/// Clang takes as Microsoft's extension, with its warning of `-pedantic` put down for that
/// declaration alone. Each tag is asserted to be one byte. And the tag of every `Result`.
const DEBUG_NAMES: &str = "/* A debug build: the names a debugger shows. */
typedef uint32_t sg_char;
#if defined(_MSC_VER)
#define SG_TAG(name, type) enum name : type
#define SG_TAG_BEGIN _Pragma(\"clang diagnostic push\") _Pragma(\"clang diagnostic ignored \\\"-Wmicrosoft-fixed-enum\\\"\")
#define SG_TAG_END _Pragma(\"clang diagnostic pop\")
#else
#define SG_TAG(name, type) enum __attribute__((packed)) name
#define SG_TAG_BEGIN
#define SG_TAG_END
#endif
SG_TAG_BEGIN typedef SG_TAG(sg_result_tag, uint8_t) { sg_Ok = 0, sg_Error = 1, sg_result_moved = 255 } sg_result_tag; SG_TAG_END
_Static_assert(sizeof(sg_result_tag) == 1, \"the tag of a Result is one byte\");
";

/// What the `test` blocks of a program call: it stands before them.
const TEST_SUPPORT: &str = concat!("\n", include_str!("runtime/test_support.c"));

/// The program's `main` runs on a thread of a stack of 1 GB, taken as it is used (choice 1821).
const MAIN_ON_STACK: &str = "int main(int argc, char** argv) {\n    return sg_main_on_stack(sg_main, argc, argv);\n}\n";

/// What a program with `shared` values needs. The value lies on the heap, and in front of it
/// the count of its owners and the count of its `weak` lookers (the owners together count as
/// one of those, as in Rust's `Arc`); a `shared checked` value has the borrows of it in
/// progress in front of the counts, a `shared locked` value its mutex, and a debug build
/// (`SG_TRACK`) keeps every value that is alive in a list, in the order they were made, for the
/// leak report. A `shared T` and a `weak T` are pointers to the value, so what a `shared T`
/// holds is reached as through a `T*`. What is in front is told by `how`: 0 for a plain value,
/// 1 for a `checked` one, 2 for a `locked` one. The counts are atomic, as the design asks
/// ("Shared ownership"), and so is the list where several threads run (`SG_THREADS`); the
/// borrows of a `checked` value are not, since such a value stays in one task (the thread rule).
const SHARED_RUNTIME: &str = concat!("\n", include_str!("runtime/shared.c"));

/// What a program that starts tasks needs (the type `sg_task` is in `RUNTIME`, where a panic
/// reads it). A task of `Task.run` runs on a thread of its own, whose stack is 8 MB on every
/// system, as `main`'s is; a system that refuses the thread is a panic at the line that starts
/// the task. The thread knows its task (`sg_task_now`), so that a panic in it names that line,
/// and has a block of its own to write printed values in (`sg_scratch`). `wait` joins the thread.
///
/// An async function is a machine (its frame and its `poll` function, see `Emitter::async_func`).
/// Called without `await`, it becomes a task: one block, its frame inside, that runs on the
/// caller's thread until it first has to wait. Whatever it waits for wakes it, and a pool of
/// threads, one for each core and started as they are needed, runs it on from there. Delays are
/// kept by one more thread, the clock, in a heap ordered by when they are over; a cancellation
/// source is a count of owners, a flag, and the delays that look at it.
const TASK_RUNTIME: &str = concat!("\n", include_str!("runtime/task.c"));

/// `lock (read token) ... when` (2386): after `TASK_RUNTIME`, which has the token and the clock, and
/// `SHARED_RUNTIME`, which has the waits of `lock ... when`.
const WHEN_TOLD_RUNTIME: &str = concat!("\n", include_str!("runtime/when_told.c"));

/// Channels: a `Channel<T>` and its `Sender<T>`s point at one block, a header and then a ring
/// of `cap` items, copied in and out as bytes. Everything is changed under the channel's mutex;
/// whoever waits there is in one of its two lists, a thread asleep on its own condition or an
/// async task woken through the pool, and is taken out of the list, and woken, under the mutex,
/// so the wait in the frame of a task, or on the stack of a thread, is never touched after its
/// waiter has gone on. A token's cancel only marks the wait and wakes it, under the clock's
/// lock: the mutex comes first where both are held. After `TASK_RUNTIME`.
const CHAN_RUNTIME: &str = concat!("\n", include_str!("runtime/chan.c"));

/// `select` in compiled code (1994): one waiter on several channels. Each arm with a channel
/// has a wait of its own (in the order the arms are written), all of one thread or one async
/// task; only the first carries the token. A round takes every wait out of the list it is in,
/// tries the arms in a random order (1988), and, when none can go on, puts each back in the
/// list of its channel, trying it once more under its mutex as it does. One mutex is held at a
/// time. A wait that a waker took out while another arm was chosen passes the wake on, so the
/// item or the room that woke it does not wait for a waiter that is not woken. After
/// `CHAN_RUNTIME`.
const SELECT_RUNTIME: &str = concat!("\n", include_str!("runtime/select.c"));

/// What a program that uses the network needs: the sockets of the system, which never block,
/// and the calls of `TcpListener` and `TcpStream` for code that is not async, which wait for a
/// socket with `poll`. Added only to such a program, after `IO_RUNTIME`.
const NET_RUNTIME: &str = concat!("\n", include_str!("runtime/net.c"));

/// The calls of the system under `UdpSocket` and `SocketAddress` that are not async: binding,
/// connecting, a send and a receive that block, the addresses of a socket, and a lookup of a
/// name. After `NET_RUNTIME`.
const UDP_RUNTIME: &str = concat!("\n", include_str!("runtime/udp.c"));

/// `Signals.listen` and a `SignalListener`: a handler that only writes the kind of the signal into
/// a pipe, which a handler may do, and a thread, started by the first listener, that waits for the
/// pipe and hands each signal to the listeners of its kind; `raise` hands on the pipe itself. A listener keeps the kinds that came once
/// each, in the order they came; `next` waits on its condition, and an awaiting task (with
/// `SG_SIGNALS_ASYNC`) is woken as one waiting for a thread is. A kind whose last listener ends does
/// what it did before the first. Added after the async runtimes.
const SIGNALS_RUNTIME: &str = concat!("\n", include_str!("runtime/signals.c"));

/// `Directory.watch`, `Directory.watchAll` and a `DirectoryWatcher` (choices 2056-2065): each
/// watcher has a queue of changes, each a kind (0 made, 1 deleted, 2 changed, 3 lost) and the
/// bytes of a name under the folder, which the side of the system fills: on Linux a thread of its
/// own that reads inotify, with a watch of each folder; on macOS FSEvents on a dispatch queue of
/// its own, its functions taken from CoreServices at the first watch (2286); on Windows a thread of
/// its own that waits for `ReadDirectoryChangesExW`. `next` waits on the condition of the
/// watcher, and an awaiting task (with `SG_WATCH_ASYNC`) is woken as one waiting for a signal is.
/// What every system is made to agree on is said in `watch.rs`, which does the same for the
/// interpreter. After the signals.
const WATCH_RUNTIME: &str = concat!("\n", include_str!("runtime/watch.c"));

/// `System.lookupAsync`: the name is looked up on a thread of input and output, as for
/// `connectAsync`, and a cancel leaves it to the thread. After `NET_ASYNC_RUNTIME`.
const UDP_ASYNC_RUNTIME: &str = concat!("\n", include_str!("runtime/udp_async.c"));

/// The network for async tasks: each thread of the pool has a loop, epoll (Linux), kqueue (macOS)
/// or AFD on an I/O completion port (Windows), waits on it when it has nothing to do, and wakes the
/// tasks of its sockets when they are ready (choices 1708-1713). A socket goes on the loop of the
/// thread with the fewest once, the first time a task waits for it, and stays there; a wait after
/// is no call of the system: the loop writes what is ready into
/// the slot of the socket, where its tasks wait. On Windows the driver is asked again each time a
/// task finds the socket not ready. A cancel takes the task out of the slot and wakes it. A name is looked up on a thread of
/// input and output, which a cancel leaves. After `ASYNC_IO_RUNTIME`.
const NET_ASYNC_RUNTIME: &str = concat!("\n", include_str!("runtime/net_async.c"));

/// The reader of a pipe from another program: a reader of a connection that owns its socket and
/// has no longest line, so that it reads, waits and is cancelled as one. After `NET_RUNTIME`.
const PROCESS_PIPES_RUNTIME: &str = concat!("\n", include_str!("runtime/process_pipes.c"));

/// `System.waitAsync`: the end of the program is waited for on the loop of the network, as a socket
/// is: its pidfd on Linux (`pidfd_open`, 5.3 and later), kqueue's `EVFILT_PROC` on macOS. Neither
/// takes the program away, so its number names no other program until it is waited for; the task
/// takes it away once the loop has woken it. Where Linux has no pidfd, a thread of input and output
/// waits instead (`waitid` with `WNOWAIT`). After `NET_ASYNC_RUNTIME`.
const PROCESS_ASYNC_RUNTIME: &str = concat!("\n", include_str!("runtime/process_async.c"));

/// Other programs under `Command`, `Process` and `Pipeline`, and the terminal (`Terminal`, a
/// pseudo-terminal): starting a program (`posix_spawn` on Linux and macOS, `CreateProcessW` on
/// Windows), its pipes, waiting for it and taking it away, its signals, and the raw mode and size of
/// a terminal. Added only to such a program, after `FILES_RUNTIME` and `ROOT_RUNTIME`.
const PROCESS_RUNTIME: &str = concat!("\n", include_str!("runtime/process.c"));

/// The calls of the file system beyond reading and writing a file (`File.delete`, `File.move`,
/// `Directory.list` and the others), and the variables of the environment. Added only to such a
/// program, after `IO_RUNTIME`.
const FILES_RUNTIME: &str = concat!("\n", include_str!("runtime/files.c"));

/// `DirectoryRoot` (choices 2066 to 2071): a folder held open, and paths found under it so that
/// none leads out. After `FILES_RUNTIME`; the interpreter does the same in `root.rs`.
const ROOT_RUNTIME: &str = concat!("\n", include_str!("runtime/root.c"));

/// What a program that reads or writes files, or reads its input, needs: the calls of the
/// system (`open`, `read`, `write`) and the input in blocks of its own. Added only to such a
/// program.
const IO_RUNTIME: &str = concat!("\n", include_str!("runtime/io.c"));

/// What a program with async input and output needs besides `IO_RUNTIME`: the threads that do
/// work which may block for an async task. The task puts the work, its arguments and the room for
/// what it gives into its frame (`sg_io`), hands it to these threads and waits; the thread that
/// takes it does the work as code that is not async would, marks it done and wakes the task. A
/// file cannot be waited for any other way (it is always ready), and the input is read the same way,
/// so a task that waits for a line holds no thread of the pool. Threads are started as work comes
/// and none is free, up to 512; one that has had nothing to do for 10 seconds ends (the numbers of
/// Tokio's threads for blocking work). A read of a reader that the block it keeps can answer is
/// done in place, without a thread (`sg_reader_try` and the `_n` functions of the glue).
const ASYNC_IO_RUNTIME: &str = concat!("\n", include_str!("runtime/async_io.c"));

/// What a program of tests ends with: each `test` block runs in a process of its own, so a
/// panic ends that test and not the ones after it. The program starts itself again for each
/// test with `--only N`, on every system (Windows has no `fork`): with it, the program runs that
/// one test and ends with 0 if it passed, which is also how a test is looked at on its own (for
/// leaks, in a debugger). What the test writes to the standard error as it stops (the panic, or
/// the error a `try` met) is caught and written under its `FAIL` line; its output and its input
/// are the program's.
const TEST_RUNNER: &str = concat!("\n", include_str!("runtime/test_runner.c"));

/// Whether a panic under a `TaskGroup` ends its task alone on the system `sg` runs on: everywhere
/// but Windows on Arm (choice 2631), in the interpreter as in compiled code.
pub const PANIC_ISOLATES: bool = !cfg!(all(windows, target_arch = "aarch64"));

/// Whether the program unwinds a panic (see `Emitter::unwinds`): it has a `TaskGroup`, and an
/// operating system. Not on Windows on Arm, where Clang cannot write the tables of a large
/// function compiled with `-fasync-exceptions` ("fixup value out of range"), so that a program
/// does not end a task alone in one build and the process in another (choice 2631): there a
/// panic ends the process, as `PANIC_ISOLATES` says to the interpreter.
fn unwinds(prog: &Program, tests: bool) -> bool {
    let mut found = false;
    if !prog.freestanding && PANIC_ISOLATES {
        crate::ffi::each_expr(prog, tests, &mut |expr| found |= expr.ty == Ty::Group);
    }
    found
}

/// Whether the C of a program unwinds a panic, and is compiled so (`cc::compile_flags`).
pub fn unwinds_in(code: &str) -> bool {
    code.contains("\n#define SG_UNWIND 1\n")
}

/// Writes the program as C. A panic message names the file its line is in. `checked`: a
/// debug build, where `+`, `-`, `*` and unary `-` panic on overflow; without it, a release
/// build, where they wrap. `tests`: the program that runs the `test` blocks instead of `main`.
pub fn emit(prog: &mut Program, sources: &Sources, checked: bool, tests: bool) -> Res<String> {
    // A tuple is a struct of C (see `tuples`).
    crate::tuples::lower(prog);
    // A function nothing calls is not written (see `reach`).
    prog.left_out = crate::reach::left_out(prog, tests);
    let prog: &Program = prog;
    let structs = prog.structs.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let enums = prog.enums.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let mut emitter = Emitter {
        sources,
        left_out: &prog.left_out,
        files: &prog.files,
        structs,
        tuple_structs: &prog.tuple_structs,
        type_args: &prog.type_args,
        instances: &prog.instances,
        enums,
        aliases: prog.aliases.iter().map(|alias| (alias.name.as_str(), alias)).collect(),
        checked,
        debug: checked,
        tag_words: HashSet::new(),
        locs: Vec::new(),
        loc_hints: HashMap::new(),
        widened: Vec::new(),
        sums: Vec::new(),
        temps: 0,
        unwinds: unwinds(prog, tests),
        grouping: None,
        frame_drops: std::cell::RefCell::new(Vec::new()),
        asked: std::cell::RefCell::new(HashMap::new()),
        cleaned: HashSet::new(),
        layouts: &prog.value_layouts,
        frame: 0,
        scopes: Vec::new(),
        loops: Vec::new(),
        loop_names: Vec::new(),
        pre: Vec::new(),
        post: Vec::new(),
        types: String::new(),
        glue_protos: String::new(),
        glue: String::new(),
        made: HashSet::new(),
        sigs: HashMap::new(),
        ret: Ty::Void,
        maybe: 0,
        late: None,
        kept_lines: HashMap::new(),
        kept_places: HashMap::new(),
        unwind: false,
        head: false,
        hoist: None,
        exits: 0,
        ways_out: 0,
        in_test: false,
        late_types: String::new(),
        unchecked: Vec::new(),
        break_to: None,
        guards: Vec::new(),
        stmt_scope: None,
        in_arm: 0,
        guard_decls: Vec::new(),
        reserving: None,
        sites: Vec::new(),
        funcs: prog.funcs.iter().filter(|func| !func.is_async && func.foreign.is_none() && !prog.left_out.contains(&func.name)).map(|func| func.name.as_str()).collect(),
        asyncs: prog.funcs.iter().filter(|func| func.is_async).map(|func| func.name.as_str()).collect(),
        foreign: prog.funcs.iter().filter_map(|func| func.foreign.as_ref().map(|foreign| (func.name.as_str(), foreign))).collect(),
        addressed: std::collections::BTreeSet::new(),
        quiet: crate::quiet::Quiet::find(prog),
        vectors: None,
        clean: false,
        renamed: None,
        variadic: Default::default(),
        async_methods: HashSet::new(),
        awaits: None,
        iter_funcs: HashMap::new(),
        iter_sites: 0,
        body_fns: Vec::new(),
        copy: None,
        copy_passes: false,
        copies: Vec::new(),
        copies_asked: HashSet::new(),
        iter_site: None,
        side_protos: String::new(),
        side_bodies: String::new(),
        bodies_leave: HashSet::new(),
        body_names: HashMap::new(),
        written_in: String::new(),
        exit_blocks: Vec::new(),
        frames: Vec::new(),
        closing: None,
        tracked: HashSet::new(),
        at: false,
        site: None,
        written_stmts: prog.freestanding.then(Vec::new),
        in_func: String::new(),
        func_bodies: Vec::new(),
        newlines: sources.text.match_indices('\n').map(|(at, _)| at).collect(),
        consts: &prog.const_values,
        consts_used: std::collections::BTreeSet::new(),
        sizes: &prog.sizes,
        windows: &prog.windows,
        hints: &prog.hints,
        windows_kept: prog.windows.iter().flat_map(|(key, checks)| std::iter::once(*key).chain(checks.iter().map(|check| check.other))).collect(),
        windowing: HashSet::new(),
        window_temps: HashMap::new(),
        statics: prog.statics.iter().map(|decl| (decl.name.as_str(), decl)).collect(),
        statics_used: std::collections::BTreeSet::new(),
        interfaces: prog.interfaces.iter().map(|decl| (decl.name.as_str(), decl)).collect(),
        implementors: &prog.implementors,
        dyns: Vec::new(),
        tables: Vec::new(),
    };
    // Every struct and enum is named first, so that a type can point at itself or at a later
    // one. Then the types themselves, each after the types it holds by value.
    for decl in &prog.structs {
        let kind = if decl.layout.union { "union" } else { "struct" };
        let _ = writeln!(emitter.types, "typedef {kind} S_{0} S_{0};", cname(&decl.name));
    }
    for decl in &prog.enums {
        let _ = writeln!(emitter.types, "typedef struct E_{0} E_{0};", cname(&decl.name));
    }
    let mut done: Vec<&str> = Vec::new();
    for decl in &prog.structs {
        emitter.struct_decl(decl, &mut done)?;
    }
    for decl in &prog.enums {
        emitter.enum_decl(decl, &mut done)?;
    }

    // What a call through an interface takes: the parameters the interface declares. An
    // interface that is asked of type parameters only may name types no value has (`Self`).
    for decl in &prog.interfaces {
        for (of, place) in &decl.table {
            let method = &emitter.interfaces[of.as_str()].methods[*place];
            if let Ok(params) = method.params.iter().map(|param| emitter.written(&param.ty)).collect::<Res<Vec<Ty>>>() {
                emitter.sigs.insert(interface_caller(&decl.name, &method.name), params);
            }
        }
    }
    // What each function takes: an argument is shaped for the parameter it goes to. An async
    // function is given its arguments by what puts them in its frame, or in the frame of a task.
    for func in &prog.funcs {
        let params = func.params.iter().map(|param| emitter.written(&param.ty)).collect::<Res<Vec<Ty>>>()?;
        let name = cname(&func.name);
        if func.foreign.is_some() {
            emitter.sigs.insert(format!("sg_x_{name}"), params);
            if func.variadic {
                let calls: Vec<(String, Vec<Ty>)> = crate::ffi::adapter_calls(prog, tests).into_iter().filter(|(_, (called, _))| *called == func.name).map(|(key, (_, params))| (key, params)).collect();
                for (key, params) in calls {
                    let number = emitter.variadic.len();
                    emitter.sigs.insert(format!("sg_x_{name}_v{number}"), params.clone());
                    emitter.variadic.insert(key, (func.name.clone(), number, params));
                }
            }
        } else if func.is_async && prog.left_out.contains(&func.name) {
            // Left out of the C: no tasks for it.
        } else if func.is_async {
            let _ = writeln!(emitter.types, "typedef struct F_{name} F_{name};");
            emitter.made.insert("tasks".to_string());
            if tracks(sources, &func.name, None) {
                emitter.tracked.extend([format!("a_init_{name}"), format!("a_start_{name}")]);
            }
            emitter.sigs.insert(format!("a_init_{name}"), params.clone());
            emitter.sigs.insert(format!("a_start_{name}"), params);
        } else {
            if tracks(sources, &func.name, None) {
                emitter.tracked.insert(format!("f_{name}"));
            }
            emitter.sigs.insert(format!("f_{name}"), params);
        }
    }
    let typed = || {
        let structs = prog.structs.iter().map(|decl| (&decl.name, &decl.methods));
        structs.chain(prog.enums.iter().map(|decl| (&decl.name, &decl.methods)))
    };
    for (owner, methods) in typed() {
        for method in methods {
            let params = method.params.iter().map(|param| emitter.written(&param.ty)).collect::<Res<Vec<Ty>>>()?;
            // An async method is called as an async function is, with `this` in front.
            if method.is_async && prog.left_out.contains(&format!("{owner}.{}", method.name)) {
                continue;
            }
            if method.is_async {
                let name = cname(&format!("{owner}.{}", method.name));
                let _ = writeln!(emitter.types, "typedef struct F_{name} F_{name};");
                emitter.made.insert("tasks".to_string());
                emitter.async_methods.insert(format!("{owner}.{}", method.name));
                if tracks(sources, &method.name, Some(owner)) {
                    emitter.tracked.extend([format!("a_init_{name}"), format!("a_start_{name}")]);
                }
                emitter.sigs.insert(format!("a_init_{name}"), params.clone());
                emitter.sigs.insert(format!("a_start_{name}"), params);
                continue;
            }
            if tracks(sources, &method.name, Some(owner)) {
                emitter.tracked.insert(method_cname(owner, &method.name));
            }
            emitter.sigs.insert(method_cname(owner, &method.name), params);
        }
    }

    let mut protos = String::new();
    let mut bodies = String::new();
    for (owner, methods) in typed() {
        for method in methods.iter().filter(|method| method.yields) {
            emitter.iter_funcs.insert(method_cname(owner, &method.name), (method, Some(owner)));
        }
    }
    // Known before any body is written: a call tells by them whether it is the one a loop goes over.
    for func in prog.funcs.iter().filter(|func| func.yields && func.foreign.is_none() && !prog.left_out.contains(&func.name)) {
        emitter.iter_funcs.insert(format!("f_{}", cname(&func.name)), (func, None));
    }
    // The functions and the variables of C the program uses, the libraries it links and the C
    // files it takes in. What a C file gives is reached through functions written after it.
    let used = crate::ffi::used(prog, tests);
    emitter.addressed = crate::ffi::c_values(prog, tests).addressed;
    let (blocks, c_files) = crate::ffi::links(prog, &used);
    let mut libs = crate::link::choose(prog, &blocks)?;
    let mut after_c = String::new();
    for var in &prog.cvars {
        if used.contains(&var.name) {
            emitter.foreign_var(var, prog, &mut protos, &mut after_c)?;
        }
    }
    for func in &prog.funcs {
        if func.foreign.is_some() {
            if used.contains(&func.name) {
                emitter.foreign_func(func, prog, &mut protos, &mut after_c)?;
            }
            continue;
        }
        // Without an operating system, what of the language's own module needs one is left out.
        if prog.left_out.contains(&func.name) {
            continue;
        }
        // An iterator function is written for each loop that goes over it, after the loops.
        if func.yields {
            continue;
        }
        match func.is_async {
            true => emitter.async_func(func, None, &mut protos, &mut bodies)?,
            false => emitter.func(func, None, &mut protos, &mut bodies)?,
        }
        if func.export {
            emitter.export_func(func, prog, &mut protos, &mut bodies)?;
        }
    }
    for (owner, methods) in typed() {
        for method in methods {
            if prog.left_out.contains(&format!("{owner}.{}", method.name)) {
                continue;
            }
            if method.yields {
                continue;
            }
            match method.is_async {
                true => emitter.async_func(method, Some(owner), &mut protos, &mut bodies)?,
                false => emitter.func(method, Some(owner), &mut protos, &mut bodies)?,
            }
        }
    }

    // The `test` blocks, each a function, and the list the runner goes through. A test of a
    // module has its module in front of its name.
    let mut listed = String::new();
    if tests {
        for (number, test) in prog.tests.iter().enumerate() {
            emitter.test(test, number, &mut protos, &mut bodies)?;
            let name = match sources.file_at(test.name_span.start).module.as_str() {
                "" => test.name.clone(),
                module => format!("{module}: {}", test.name),
            };
            let _ = writeln!(listed, "    {{ {}, t_{number} }},", c_string(&name));
        }
    }

    // The copies of the iterator functions, one for each loop that goes over one; a copy may
    // hold such a loop itself, and ask for more.
    while let Some((name, id)) = emitter.copies.pop() {
        let (func, owner) = emitter.iter_funcs[&name];
        emitter.copy = Some(id);
        let written = emitter.func(func, owner, &mut protos, &mut bodies);
        emitter.copy = None;
        written?;
    }
    // The tables of the interfaces the code holds values of, and what calls through them.
    emitter.interfaces_written()?;
    // What a body reaches is declared before the copies that are given it.
    protos.insert_str(0, &std::mem::take(&mut emitter.side_protos));
    bodies.push_str(&std::mem::take(&mut emitter.side_bodies));

    // The consts the code reads, each defined once, in the data the program only reads.
    let mut const_defs = String::new();
    // Two consts of the same bytes (`embed` of one file twice) are one array in the program (#45).
    let mut bytes_defined: Vec<(&Ty, &std::sync::Arc<[u8]>, String)> = Vec::new();
    for name in std::mem::take(&mut emitter.consts_used) {
        let (ty, value) = &prog.const_values[&name];
        if let ConstVal::Bytes(bytes) = value {
            if let Some((_, _, first)) = bytes_defined.iter().find(|(seen, held, _)| *seen == ty && held[..] == bytes[..]) {
                let _ = writeln!(const_defs, "#define {} {first}", const_cname(&name));
                continue;
            }
            bytes_defined.push((ty, bytes, const_cname(&name)));
        }
        let ctype = emitter.ctype(ty, Span::new(0, 0))?;
        // An array of zeros is a variable C fills with zeros, which is not in the file of the
        // program: written as a `const` with its zeros, it is, in a build that is not optimised
        // (choice 2655). Nothing the language lets a program write changes it.
        if zero_data(ty, value) {
            let _ = writeln!(const_defs, "static {ctype} {};", const_cname(&name));
            continue;
        }
        let init = emitter.const_init(ty, value)?;
        let _ = writeln!(const_defs, "static const {ctype} {} = {init};", const_cname(&name));
    }
    // A `const assert` that measures a type is checked again by the compiler of C, for the
    // machine the program is compiled for, which may not be the one the checker ran on.
    let mut asserts = String::new();
    for decl in prog.consts.iter().filter(|decl| decl.assert.is_some() && crate::check::measures_type(&decl.init)) {
        let cond = emitter.assert_c(&decl.init, &prog.const_values)?;
        let file = sources.file_at(decl.init.span.start);
        let line = sources.text[file.start..decl.init.span.start].matches('\n').count() + 1;
        let at = format!("{}:{line}", file.path);
        let message = match decl.assert.as_ref().and_then(|assert| assert.message.as_deref()) {
            Some(message) => format!("{at}: const assert failed: {message}"),
            None => format!("{at}: const assert failed: {}", &sources.text[decl.init.span.start..decl.init.span.end]),
        };
        let _ = writeln!(asserts, "_Static_assert({cond}, {});", c_string(&message));
    }
    // The statics the code reads, each defined once; a debug build lets go of what they hold
    // before it counts what is left (`sg_statics_end`).
    let mut static_defs = String::new();
    let mut static_drops = String::new();
    for name in std::mem::take(&mut emitter.statics_used) {
        static_defs.push_str(&emitter.static_def(&name, &mut static_drops)?);
    }
    if !static_drops.is_empty() {
        let _ = writeln!(static_defs, "#define SG_STATICS 1\nstatic void sg_statics_end(void) {{\n{static_drops}}}");
    }
    // C may call an `export` function from threads of its own: a library from a program of C
    // with threads, a function of a program from a thread a library of C started (a callback).
    // The runtime is then built for several threads, its lists of values and its scratch shared
    // under locks, and a static found first by one of them (choice 1334). Without an operating
    // system there are no threads.
    if !prog.freestanding && prog.funcs.iter().any(|func| func.export) {
        emitter.made.insert("threads".to_string());
    }

    // Where the program starts. An error that `main` ends with is written out, and the
    // program ends with the exit code 1.
    let main = prog.funcs.iter().find(|func| func.name == "main");
    let start = match main {
        _ if tests => format!(
            "static const sg_test sg_tests[] = {{\n{listed}    {{ NULL, NULL }}\n}};\nstatic int sg_main(int argc, char** argv) {{\n    sg_start(&argc, &argv);\n    SG_LIVE_MAIN();\n    return sg_run_tests(sg_tests, {}, argc, argv);\n}}\n{MAIN_ON_STACK}",
            prog.tests.len()
        ),
        // A library starts when it is loaded: C's constructor, which every compiler the
        // language uses knows, Clang on Windows too. A DLL holds itself loaded until the
        // process ends (`GET_MODULE_HANDLE_EX_FLAG_PIN`): the threads of its tasks would run on
        // in code that is gone; in a program the call does nothing.
        None if prog.library => "#if defined(SG_LEAKS) || SG_COUNT\nstatic void sg_library_end(void) {\n#ifdef SG_STATICS\n    sg_statics_end();\n#endif\n#ifdef SG_LEAKS\n    if (sg_leaks(\"the library\")) return;\n#endif\n#if SG_COUNT\n    (void)sg_blocks_left(\"the library\", 0);\n#endif\n}\n#endif\n\
             __attribute__((constructor)) static void sg_library_start(void) {\n#if defined(_WIN32)\n    HMODULE self;\n    (void)GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, (LPCWSTR)(void*)&sg_library_start, &self);\n#endif\n#if defined(SG_LEAKS) || SG_COUNT\n    atexit(sg_library_end);\n#endif\n}\n"
            .to_string(),
        // Without an operating system, the code that starts the machine calls the `export`
        // functions.
        None if prog.freestanding => String::new(),
        None => unreachable!("the checker asks for `main`"),
        Some(main) => emitter.start(main)?,
    };

    // A program with a hash table draws the key of its hash before anything else runs.
    let start = match emitter.made.contains("tables") {
        true if prog.library => start.replacen("(void) {\n", "(void) {\n    sg_seed_init();\n", 1),
        true => start.replacen(") {\n", ") {\n    sg_seed_init();\n", 1),
        false => start,
    };

    // A task started through a function value is named by the function's address.
    if emitter.made.contains("tasks") {
        let mut tests = String::new();
        for name in &emitter.funcs {
            let _ = write!(tests, " if (f == (void (*)(void))f_{}) return {};", cname(name), c_string(short_name(name)));
        }
        let _ = writeln!(emitter.glue_protos, "static const char* sg_func_name(void (*f)(void));");
        let _ = writeln!(emitter.glue, "static const char* sg_func_name(void (*f)(void)) {{ (void)f;{tests} return \"?\"; }}");
    }
    // A program with tasks or `locked` values runs on several threads. The clock of delays
    // reads the monotonic clock (`sg_clock`).
    let threads = emitter.made.contains("tasks") || emitter.made.contains("threads");
    if emitter.made.contains("tasks") {
        emitter.made.insert("clock".to_string());
    }
    // Threads and locks are reached through one layer (`sg_mtx`, `sg_thread_start`): for the
    // program's threads, and for those of the runtime that write the input of another program
    // and hand on signals.
    let sync = threads || emitter.made.contains("process") || emitter.made.contains("signals") || emitter.made.contains("watch");
    // glibc keeps `flockfile`, `clock_gettime`, `O_CLOEXEC` and `readlink` (which the program of
    // tests finds itself with) out of strict C11 unless POSIX is asked for.
    let mut out = match threads || tests || emitter.made.contains("clock") || emitter.made.contains("io") {
        true => "#if defined(__linux__) && !defined(_POSIX_C_SOURCE)\n#define _POSIX_C_SOURCE 200809L\n#endif\n".to_string(),
        false => String::new(),
    };
    let _ = writeln!(out, "#define SG_THREADS {}", u8::from(threads));
    if emitter.unwinds {
        out.push_str("#define SG_UNWIND 1\n");
    }
    let _ = writeln!(out, "#define SG_SYNC {}", u8::from(sync));
    // A debug build counts the blocks of its values; without an operating system nothing ends
    // to report them.
    let _ = writeln!(out, "#define SG_COUNT {}", u8::from(checked && !prog.freestanding));
    if prog.library {
        out.push_str("#define SG_LIBRARY 1\n");
    }
    // `accept4` and the flags of `socket` are GNU's on Linux, and so are `renameat2`, `d_type`
    // and `mkdtemp` in strict C11; and every program with a system finds its stack's guard with
    // `pthread_getattr_np` and has a stack for signals (`sigaltstack`, choice 1815).
    if !prog.freestanding || emitter.made.contains("net") || emitter.made.contains("files") || emitter.made.contains("signals") {
        out.insert_str(0, "#if defined(__linux__) && !defined(_GNU_SOURCE)\n#define _GNU_SOURCE\n#endif\n");
    }
    // An async function that may drop a writer has it closed on a thread (`sg_closing_put`).
    let _ = writeln!(out, "#define SG_CLOSING {}", u8::from(emitter.made.contains("closing")));
    // `lock ... when`: a list of waiters in front of each `locked` value (see `sg_when_on`).
    let _ = writeln!(out, "#define SG_WHEN {}", u8::from(emitter.made.contains("when")));
    // `wait` and the notifies of an atomic value: a table of waiters by address (2385).
    let _ = writeln!(out, "#define SG_ATOMIC_WAIT {}", u8::from(emitter.made.contains("atomic wait")));
    // The reader of a connection is read the async way on the loop of the network.
    if emitter.made.contains("net") && emitter.made.contains("async io") {
        emitter.made.insert("net async".to_string());
    }
    let _ = writeln!(out, "#define SG_NET {}", u8::from(emitter.made.contains("net")));
    // The tables of powers of ten are only in a program that writes a fractional number: one
    // whose code calls a helper that does.
    let floats = [&emitter.types, &emitter.late_types, &emitter.glue, &bodies, &start]
        .iter()
        .any(|text| FLOAT_WRITERS.iter().any(|name| text.contains(name)));
    let _ = writeln!(out, "#define SG_FLOATS {}", u8::from(floats));
    if checked {
        out.push_str(PANIC_STOP);
    }
    if prog.freestanding {
        let heap = prog.funcs.iter().any(|func| func.name == "allocate" && func.foreign.is_none());
        let runtime = [RUNTIME, crate::unicode::c_runtime(), RAW_RUNTIME, FFI_RUNTIME, SHARED_RUNTIME, &emitter.glue, &emitter.types, &emitter.late_types];
        freestanding_heap(heap, &runtime, emitter.written_stmts.as_deref().unwrap_or_default(), &emitter.func_bodies)?;
        let _ = writeln!(out, "#define SG_FREESTANDING 1\n#define SG_HEAP {}", u8::from(heap));
        out.push_str(&stopping(FREESTANDING_PRELUDE, checked));
    }
    out.push_str(&stopping(RUNTIME, checked));
    if emitter.made.contains("unicode") {
        out.push_str(crate::unicode::c_runtime());
    }
    if emitter.made.contains("raw") {
        out.push_str(RAW_RUNTIME);
    }
    if emitter.made.contains("ffi") {
        out.push_str(FFI_RUNTIME);
    }
    if emitter.made.contains("clock") {
        out.push_str(CLOCK_RUNTIME);
    }
    if emitter.made.contains("processors") {
        out.push_str(PROCESSORS_RUNTIME);
    }
    if emitter.made.contains("hardware hash") {
        out.push_str(HARDWARE_HASH_RUNTIME);
    }
    if floats {
        out.push_str(crate::shortest::tables());
        out.push_str(crate::shortest::DRAGONBOX);
    }
    if emitter.made.contains("tasks") {
        out.push_str(TASK_RUNTIME);
    }
    if emitter.made.contains("chan") {
        out.push_str(CHAN_RUNTIME);
    }
    if emitter.made.contains("select") {
        out.push_str(SELECT_RUNTIME);
    }
    if emitter.made.contains("statics") {
        out.push_str(STATIC_RUNTIME);
    }
    if emitter.made.contains("io") {
        out.push_str(IO_RUNTIME);
    }
    if emitter.made.contains("files") {
        out.push_str(FILES_RUNTIME);
    }
    if emitter.made.contains("root") {
        out.push_str(ROOT_RUNTIME);
    }
    if emitter.made.contains("process") {
        out.push_str(PROCESS_RUNTIME);
    }
    if emitter.made.contains("net") {
        out.push_str(NET_RUNTIME);
    }
    if emitter.made.contains("udp") {
        out.push_str(UDP_RUNTIME);
    }
    if emitter.made.contains("process pipes") {
        out.push_str(PROCESS_PIPES_RUNTIME);
    }
    if emitter.made.contains("async io") {
        out.push_str(ASYNC_IO_RUNTIME);
    }
    if emitter.made.contains("net async") {
        out.push_str(NET_ASYNC_RUNTIME);
    }
    if emitter.made.contains("process async") {
        out.push_str(PROCESS_ASYNC_RUNTIME);
    }
    if emitter.made.contains("udp async") {
        out.push_str(UDP_ASYNC_RUNTIME);
    }
    if emitter.made.contains("signals") {
        let _ = writeln!(out, "\n#define SG_SIGNALS_ASYNC {}", u8::from(emitter.made.contains("signals async")));
        out.push_str(SIGNALS_RUNTIME);
    }
    if emitter.made.contains("watch") {
        let _ = writeln!(out, "\n#define SG_FW_ASYNC {}", u8::from(emitter.made.contains("watch async")));
        out.push_str(WATCH_RUNTIME);
    }
    if tests {
        out.push_str(TEST_SUPPORT);
    }
    if prog.freestanding {
        out.push_str(FREESTANDING_RUNTIME);
        out.push_str(FREESTANDING_DIVISION);
    }
    if emitter.made.contains("shared") {
        // Without an operating system no program ends to report what it left.
        let _ = write!(out, "\n#define SG_TRACK {}", u8::from(checked && !prog.freestanding));
        out.push_str(SHARED_RUNTIME);
    }
    if emitter.made.contains("when told") {
        out.push_str(WHEN_TOLD_RUNTIME);
    }
    if emitter.made.contains("deep") {
        out.push_str(DEEP_RUNTIME);
    }
    out.push('\n');
    if checked {
        out.push_str(DEBUG_NAMES);
    }
    out.push_str(&emitter.types);
    out.push_str(&emitter.late_types);
    out.push_str(&emitter.frame_types());
    out.push('\n');
    out.push_str(&asserts);
    out.push_str(&const_defs);
    out.push_str(&emitter.glue_protos);
    out.push('\n');
    // The helpers call the methods a type wrote itself (`format`, `equals`, `compare`).
    out.push_str(&protos);
    out.push('\n');
    out.push_str(&static_defs);
    out.push_str(&emitter.glue);
    // The byte after the terminating zero says whether the place is a call of the module (see `sg_called`).
    for (number, (text, called)) in emitter.locs.iter().enumerate() {
        match emitter.loc_hints.get(&number) {
            Some(hint) => {
                let _ = writeln!(out, "static const char sg_loc_{number}[] = {} \"\\0\\2\" {};", c_string(text), c_string(hint));
            }
            None => {
                let _ = writeln!(out, "static const char sg_loc_{number}[] = {} \"\\0\\{}\";", c_string(text), *called as u8);
            }
        }
    }
    for (number, sum) in emitter.sums.iter().enumerate() {
        let _ = writeln!(out, "static const sg_sum sg_sum_{number} = {sum};");
    }
    for (number, site) in emitter.sites.iter().enumerate() {
        let _ = writeln!(out, "static const sg_site sg_site_{number} = {site};");
    }
    out.push('\n');
    out.push_str(&bodies);
    if tests {
        out.push_str(TEST_RUNNER);
    }
    out.push_str(&start);
    // The C files last, so that what they define touches none of the program.
    if !c_files.is_empty() {
        out.push_str("\n/* The C files of the program, which take and give back with C's own functions. */\n#ifdef SG_SELF_QUIET\n#pragma GCC diagnostic pop\n#endif\n#ifdef SG_NAN_QUIET\n#pragma clang diagnostic pop\n#endif\n#if SG_COUNT\n#undef malloc\n#undef calloc\n#undef aligned_alloc\n#undef realloc\n#undef free\n#endif\n");
        for file in &c_files {
            out.push_str(&crate::ffi::include_line(file));
        }
        out.push_str(&after_c);
        // They see every function of the system's headers, as the interpreter's wrappers do.
        out.insert_str(0, "#if defined(__linux__) && !defined(_GNU_SOURCE)\n#define _GNU_SOURCE\n#endif\n");
    }
    // Where the program holds a vector, on the line after the libraries, where `vector_site`
    // reads it.
    if let Some(span) = emitter.vectors {
        let file = sources.file_at(span.start);
        let before = &sources.text[file.start..span.start.max(file.start)];
        let line = before.matches('\n').count() + 1;
        let column = before.rfind('\n').map_or_else(|| before.chars().count(), |at| before[at + 1..].chars().count()) + 1;
        out.insert_str(0, &format!("/* sg-vector: {}:{line}:{column} */\n", file.path.replace("*/", "* /")));
    }
    // The libraries to link, on the first line, where `link_flags` reads them.
    // `-lm` is given to every program already.
    libs.remove("m");
    // A program that watches folders on macOS takes FSEvents by name when it first watches
    // (`WATCH_RUNTIME`, choice 2286): no framework is linked.
    let frameworks: &[&str] = &[];
    if !libs.is_empty() || !frameworks.is_empty() {
        let mut flags: Vec<String> = libs.iter().map(|lib| format!("-l{lib}")).collect();
        flags.extend(frameworks.iter().map(|word| word.to_string()));
        out.insert_str(0, &format!("/* sg-link: {} */\n", flags.join(" ")));
    }
    Ok(place_lines(&out, sources))
}

/// A path as `#line` takes it: a string in which C reads no number of a byte (`\\303`), so the
/// letters that are not ASCII stand as their bytes of UTF-8, and only `\\`, `\"` and `\?` (a
/// trigraph) are written with a backslash. A character below a space, which no such string can
/// hold, is written `_`: a debugger does not find that file, and nothing else changes.
fn line_file(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '?' => out.push_str("\\?"),
            c if (c as u32) < 32 || c as u32 == 127 => out.push('_'),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The marks of lines made while the C was written, made `#line`s: a file of SG named by its
/// number gets its path, absolute, since the C compiler runs in a folder of its own that is gone
/// when the debugger reads the program (choice 1944); a file of the language's own module keeps
/// the name messages give it (1947). The end of the lines of SG gives the C after it its own
/// lines again, in the file of the C that `sg build` writes (1945).
fn place_lines(code: &str, sources: &Sources) -> String {
    let paths: Vec<String> = sources
        .files
        .iter()
        .map(|file| {
            let path = std::path::Path::new(&file.path);
            let shown = match file.path.starts_with("<built-in>") {
                true => file.path.clone(),
                false => std::path::absolute(path).map_or_else(|_| file.path.clone(), |path| path.to_string_lossy().into_owned()),
            };
            line_file(&shown)
        })
        .collect();
    let c_file = line_file(&format!("{}.c", sources.name));
    let mut out = String::with_capacity(code.len() + code.len() / 4);
    // The line of SG the C lines stand for now, and whether the line after the `#line` that
    // gave it is still to come: `#line N` numbers the lines after it N, N + 1 and on, and every
    // line of C a statement takes is its one line, so each line after the first is given it
    // again. Not after a line that goes on (`\` at its end), nor before a line of the
    // preprocessor.
    let mut current: Option<&str> = None;
    let mut fresh = false;
    let mut physical = 0usize;
    for line in code.split_inclusive('\n') {
        physical += 1;
        let Some(mark) = line.strip_prefix("#line ") else {
            if let Some(number) = current.filter(|_| !fresh && !line.trim_start().starts_with('#') && !out.trim_end_matches('\n').ends_with('\\')) {
                let _ = writeln!(out, "#line {number}");
                physical += 1;
            }
            fresh = false;
            out.push_str(line);
            continue;
        };
        let mark = mark.trim_end_matches('\n');
        if mark == "@c" {
            // `#line N` names the line after it.
            let _ = writeln!(out, "#line {} {c_file}", physical + 1);
            current = None;
        } else if let Some((number, path)) = mark.split_once(" @").and_then(|(number, file)| Some((number, paths.get(file.parse::<usize>().ok()?)?))) {
            let _ = writeln!(out, "#line {number} {path}");
            current = Some(number);
            fresh = true;
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The functions of a text of C, each with the names its body uses: a definition is a name, its
/// parameters in parentheses and a body in braces, outside any braces. Comments, strings, the
/// characters and the lines of the preprocessor are passed over.
fn c_functions(text: &str) -> Vec<(String, HashSet<String>)> {
    let bytes = text.as_bytes();
    let mut found: Vec<(String, HashSet<String>)> = Vec::new();
    let (mut at, mut braces, mut parens) = (0, 0usize, 0usize);
    // The name in front of the first `(` outside braces, and whether the `)` that closes it
    // came last.
    let (mut named, mut closed): (Option<String>, bool) = (None, false);
    let mut last_name: Option<String> = None;
    let mut line_start = true;
    while at < bytes.len() {
        let c = bytes[at];
        if line_start && c == b'#' {
            // A line of the preprocessor, with the lines it goes on to.
            while at < bytes.len() && !(bytes[at] == b'\n' && bytes[at - 1] != b'\\') {
                at += 1;
            }
            continue;
        }
        if c == b'\n' {
            line_start = true;
            at += 1;
            continue;
        }
        if !c.is_ascii_whitespace() {
            line_start = false;
        }
        match c {
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = text[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = text[at..].find('\n').map_or(bytes.len(), |end| at + end);
                continue;
            }
            b'"' | b'\'' => {
                at += 1;
                while at < bytes.len() && bytes[at] != c {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
                closed = false;
                continue;
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let start = at;
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                let name = &text[start..at];
                if braces > 0 {
                    if let Some((_, uses)) = found.last_mut() {
                        uses.insert(name.to_string());
                    }
                }
                last_name = Some(name.to_string());
                closed = false;
                continue;
            }
            b'(' => {
                if braces == 0 && parens == 0 {
                    named = last_name.take();
                }
                parens += 1;
            }
            b')' => {
                parens = parens.saturating_sub(1);
                closed = braces == 0 && parens == 0;
                at += 1;
                continue;
            }
            b'{' => {
                if braces == 0 && closed {
                    if let Some(name) = named.take() {
                        found.push((name, HashSet::new()));
                    }
                }
                braces += 1;
            }
            b'}' => braces = braces.saturating_sub(1),
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            closed = false;
            if c != b'(' {
                last_name = None;
            }
        }
        at += 1;
    }
    found
}

/// The names a piece of C uses.
fn c_names(text: &str) -> HashSet<String> {
    let mut wrapped = String::from("void sg_piece(void) {\n");
    wrapped.push_str(text);
    wrapped.push_str("\n}\n");
    c_functions(&wrapped).into_iter().next().map(|(_, uses)| uses).unwrap_or_default()
}

/// Without an operating system memory comes only from the program's `allocate`: a program
/// without one allocates nothing, and `allocate` and `release` themselves allocate nothing
/// either, which would call `allocate` again. What allocates is found in the C: the functions
/// of the runtime and the helpers that call `malloc` or another of its kind, directly or
/// through each other; the functions of the language's own module that call them; then each
/// statement of the program that calls one, or, inside `allocate` and `release`, a function of
/// the program that does.
fn freestanding_heap(heap: bool, runtime: &[&str], stmts: &[(Span, String, String)], bodies: &[(String, String, String)]) -> Res<()> {
    let mut uses: HashMap<String, HashSet<String>> = HashMap::new();
    for text in runtime {
        uses.extend(c_functions(text));
    }
    let mut shown: HashMap<&str, &str> = HashMap::new();
    for (cname, name, body) in bodies {
        uses.insert(cname.clone(), c_names(body));
        shown.insert(cname, name);
    }
    // With the names raw memory calls them by (`sg_libc_calloc`), which are macros: the scan does
    // not read the lines of the preprocessor.
    let mut allocating: HashSet<String> =
        ["malloc", "calloc", "realloc", "aligned_alloc", "sg_libc_calloc", "sg_libc_realloc", "sg_libc_aligned_alloc"].iter().map(|name| name.to_string()).collect();
    loop {
        let more: Vec<String> = uses
            .iter()
            .filter(|(name, used)| !allocating.contains(*name) && used.iter().any(|used| allocating.contains(used)))
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        allocating.extend(more);
    }
    let note = "a program built with `--freestanding` takes memory from its `allocate` and gives it back through its `release`: a text that is made, a `List`, `new`, a `shared` value, `Memory.allocate` and `Memory.reallocate`, and what writes a struct into a text take some";
    let mut first: Option<(Span, &str, Option<&str>)> = None;
    for (span, func, text) in stmts {
        let in_own = shown.get(func.as_str()).is_some_and(|name| !name.starts_with("std:"));
        let in_heap = matches!(shown.get(func.as_str()), Some(&"allocate" | &"release"));
        if !in_own || (heap && !in_heap) {
            continue;
        }
        let names = c_names(text);
        // What the statement calls that allocates: a function of the program counts only
        // inside `allocate` and `release`, where the whole chain matters.
        let hit = names.iter().filter(|name| allocating.contains(*name)).find(|name| heap || shown.get(name.as_str()).is_none_or(|shown| shown.starts_with("std:")));
        if let Some(hit) = hit {
            if first.is_none_or(|(at, ..)| span.start < at.start) {
                first = Some((*span, func, shown.get(hit.as_str()).copied()));
            }
        }
    }
    let Some((span, func, callee)) = first else { return Ok(()) };
    let callee = callee.map(|name| name.trim_start_matches("std:"));
    Err(match heap {
        false => {
            let diag = match callee {
                Some(callee) => Diag::error(span, format!("`{callee}` allocates memory, and this program has no `allocate`")),
                None => Diag::error(span, "this allocates memory, and this program has no `allocate`"),
            };
            diag.note(note).hint("`raw byte allocate(nuint size, nuint align)` and `void release(raw byte block, nuint size, nuint align)` give it memory")
        }
        true => {
            let name = shown.get(func).copied().unwrap_or("allocate");
            let diag = match callee {
                Some(callee) => Diag::error(span, format!("`{name}` calls `{callee}`, which allocates memory, and memory comes from `allocate`")),
                None => Diag::error(span, format!("`{name}` allocates memory here, and memory comes from `allocate`")),
            };
            diag.note("`allocate` and `release` are where every block of the program comes from and goes back to: inside them the program takes memory only from where they keep it")
        }
    })
}

fn not_yet(span: Span, what: &str) -> Diag {
    Diag::error(span, format!("{what} is not in the C back end yet"))
        .note("the back end compiles integers, `bool`, text, functions, structs, enums and `match`, `Result` and `try`, the collections, arrays and slices, function values, `T*`, `T?`, `read` and `ref`, `shared` values, tasks, async functions and cancellation, the network, raw memory and calls of C, and `print`")
}

/// The type a borrow reaches, also inside: what a value of this type can get at.
fn reached(ty: &Ty) -> Ty {
    match ty {
        Ty::Read(inner) | Ty::Ref(inner) | Ty::Slice(inner) => reached(inner),
        Ty::Weak(inner, checked) => Ty::Shared(Box::new(reached(inner)), *checked),
        Ty::Nullable(inner) => Ty::Nullable(Box::new(reached(inner))),
        other => other.clone(),
    }
}

/// `Stdin`, `Stdout` and `Stderr`: every function has them, as `ref` parameters the program
/// gives, which are the streams of the runtime.
fn streams() -> Vec<Local> {
    [("Stdin", "sg_stdin", Ty::Reader(false)), ("Stdout", "sg_stdout", Ty::Writer), ("Stderr", "sg_stderr", Ty::Writer)]
        .into_iter()
        .map(|(name, global, ty)| Local { name: name.to_string(), cname: format!("(&{global})"), ty: Ty::Ref(Box::new(ty)), gone: false, drop: None })
        .collect()
}

/// The runtime function that moves an iterator over a text on.
fn next_of(kind: TextIter) -> &'static str {
    match kind {
        TextIter::Chars => "sg_chars_next",
        TextIter::Split => "sg_split_next",
        TextIter::SplitWhitespace => "sg_words_next",
        TextIter::Lines => "sg_lines_next",
        TextIter::ReadLines => "sg_read_lines_next",
    }
}

/// Whether a function takes where it was called from (see `Emitter::tracked`): every function
/// of the language's own module and of a package (choice 2285) but the methods the runtime calls
/// with no place to give
/// (`format` when a value is written, `equals`, `compare` and `hash` in a collection,
/// `dispose` when a value ends).
fn tracks(sources: &Sources, name: &str, owner: Option<&str>) -> bool {
    sources.is_library(module_of(owner.unwrap_or(name))) && !(owner.is_some() && RUNTIME_METHODS.contains(&name))
}

/// The methods the runtime calls on its own (see `tracks`); the interpreter shows a panic in
/// one of the module's at its own line too.
pub const RUNTIME_METHODS: [&str; 5] = ["format", "equals", "compare", "hash", "dispose"];

/// `(void)v;` for the variable of a `for` written `_`, which the body cannot use: SG reads
/// every other name it declares, so C is not told that one is used.
fn unnamed(name: &str, cname: &str) -> String {
    match name {
        "_" => format!(" (void){cname};"),
        _ => String::new(),
    }
}

/// Whether the C code names `name` as a whole word.
fn mentions(code: &str, name: &str) -> bool {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    code.match_indices(name).any(|(at, _)| {
        let before = code.as_bytes()[..at].last().is_none_or(|&byte| !word(byte));
        let after = code.as_bytes().get(at + name.len()).is_none_or(|&byte| !word(byte));
        before && after
    })
}

/// The C code with each `name` that stands as a whole word of its own replaced by `with`: a
/// variable of a function, in the body of a loop written as a function of its own, where it
/// is reached by its address. A name inside a text or a character of C, after a `.` or `->`
/// (a field of that name), or in a line for the preprocessor is left as it is.
fn reaching(code: &str, name: &str, with: &str) -> String {
    let bytes = code.as_bytes();
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut out = String::with_capacity(code.len() + 64);
    let mut at = 0;
    let mut line_start = true;
    while at < bytes.len() {
        let byte = bytes[at];
        // A line of the preprocessor, to its end.
        if line_start && byte == b'#' {
            let end = code[at..].find('\n').map_or(bytes.len(), |end| at + end);
            out.push_str(&code[at..end]);
            at = end;
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != byte {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let end = (end + 1).min(bytes.len());
            out.push_str(&code[at..end]);
            at = end;
            line_start = false;
            continue;
        }
        if code[at..].starts_with(name) {
            let before = at.checked_sub(1).map(|prev| bytes[prev]);
            let field = before == Some(b'.') || (before == Some(b'>') && at >= 2 && bytes[at - 2] == b'-');
            let whole = before.is_none_or(|prev| !word(prev)) && bytes.get(at + name.len()).is_none_or(|&next| !word(next));
            // A name that starts with a bracket or a star is no field of anything.
            if whole && (!field || !name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')) {
                out.push_str(with);
                at += name.len();
                line_start = false;
                continue;
            }
        }
        line_start = byte == b'\n' || (line_start && (byte == b' ' || byte == b'\t'));
        let width = code[at..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&code[at..at + width]);
        at += width;
    }
    out
}

/// The C of a function of a debug build with `SG_NODEBUG` after the name of each temporary
/// (`sg_t5`, and those named after one, `sg_t5n`) where it is declared (choices 2575, 2576). clang writes for a block that declares a
/// variable a block of the debug information, and lldb sets a breakpoint once in each block a
/// line has code in: the line of SG whose C holds a temporary in a `{ }` of its own was stopped
/// on twice. A variable clang writes no debug information for makes no block, and the
/// temporaries are names SG does not show.
///
/// C declares a name before it uses it, so the first place a temporary is named is where it is
/// declared. The mark is put there only when the name stands after a type, alone or with `*`,
/// and before `=`, `;`, `,` or its `[...]`: what is not sure is left as it is, where the
/// worst is the line stopped on twice. Text in quotes and comments is not looked at.
fn nodebug_temps(code: &str) -> String {
    const MARK: &str = " SG_NODEBUG";
    let bytes = code.as_bytes();
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut seen = HashSet::new();
    let mut out = String::with_capacity(code.len() + 256);
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => {
                at += 1;
                while at < bytes.len() && bytes[at] != quote && bytes[at] != b'\n' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = code[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = code[at..].find('\n').map_or(bytes.len(), |end| at + end);
            }
            byte if word(byte) => {
                let start = at;
                while at < bytes.len() && word(bytes[at]) {
                    at += 1;
                }
                let name = &code[start..at];
                // `sg_t5`, and the names made from one (`sg_t5n`, `sg_t5at`).
                let rest = name.strip_prefix("sg_t").unwrap_or_default();
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 || !rest.bytes().skip(digits).all(|b| b.is_ascii_lowercase()) {
                    continue;
                }
                // A field of a frame (`sg_f->sg_u.sg_t5`) is not a declaration.
                if (start > 0 && matches!(bytes[start - 1], b'.' | b'>')) || !seen.insert(name) {
                    continue;
                }
                if !after_a_type(&code[..start]) {
                    continue;
                }
                // The end of the declarator: after `[...]` for an array.
                let mut end = at;
                if bytes.get(end) == Some(&b'[') {
                    match code[end..].find(']') {
                        Some(close) => end += close + 1,
                        None => continue,
                    }
                }
                let next = code[end..].trim_start_matches(' ').bytes().next();
                if matches!(next, Some(b'=' | b';' | b',')) && code[end..].trim_start_matches(' ').get(..2) != Some("==") {
                    out.push_str(&code[copied..end]);
                    out.push_str(MARK);
                    copied = end;
                }
                at = end;
            }
            _ => at += 1,
        }
    }
    out.push_str(&code[copied..]);
    out
}

/// The calls of the pieces of `print` a function may make before it calls the twins of them
/// that are never put in place (choice 2595): 256 are about thirty lines of four values.
const FAR_OUTPUT: usize = 256;

/// The C of a function whose lines of `print` call more than `FAR_OUTPUT` pieces, with each of
/// them calling its twin `_far` (`sg_out_put_far`), which the C compiler does not put in the
/// place of the call (choice 2595). Put in place, a function of a thousand lines of four values
/// took clang 14 s at `-O2` and GCC 24 s, which the twins make 1.8 s; a function with fewer is
/// left as it is, the same byte for byte. Text in quotes and comments is not looked at.
fn far_output(code: &str) -> Option<String> {
    const PIECES: [&str; 6] = ["sg_out_begin", "sg_out_said", "sg_out_put", "sg_out_str", "sg_out_int", "sg_out_uint"];
    let bytes = code.as_bytes();
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut calls = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => {
                at += 1;
                while at < bytes.len() && bytes[at] != quote && bytes[at] != b'\n' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = code[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = code[at..].find('\n').map_or(bytes.len(), |end| at + end);
            }
            byte if word(byte) => {
                let start = at;
                while at < bytes.len() && word(bytes[at]) {
                    at += 1;
                }
                if bytes.get(at) == Some(&b'(') && PIECES.contains(&&code[start..at]) {
                    calls.push(at);
                }
            }
            _ => at += 1,
        }
    }
    if calls.len() <= FAR_OUTPUT {
        return None;
    }
    let mut out = String::with_capacity(code.len() + calls.len() * 4);
    let mut copied = 0;
    for end in calls {
        out.push_str(&code[copied..end]);
        out.push_str("_far");
        copied = end;
    }
    out.push_str(&code[copied..]);
    Some(out)
}

/// Whether C code ends with a type a declared name may follow: `int64_t `, `sg_L_int* `,
/// `const char *`. A word C uses before a value (`return`, `else`, `case`) is no type.
fn after_a_type(before: &str) -> bool {
    let before = before.trim_end_matches(' ');
    let before = before.trim_end_matches('*').trim_end_matches(' ');
    let start = before.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |at| at + 1);
    let last = &before[start..];
    let keyword = matches!(last, "return" | "else" | "case" | "goto" | "sizeof" | "do" | "_Alignof" | "__typeof__" | "typeof");
    !last.is_empty() && !last.as_bytes()[0].is_ascii_digit() && !keyword
}

/// The variable a place is in: `name`, `p.name`, `names[i]`, `read p.name`. `None` for a value
/// that is not in a variable of the function (a call, a static).
fn root_variable(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Var(name) => Some(name),
        ExprKind::Field { recv, .. } | ExprKind::Index { recv, .. } | ExprKind::Borrow { expr: recv, .. } | ExprKind::Load(recv) | ExprKind::Unbox(recv) => root_variable(recv),
        _ => None,
    }
}

/// Whether the expression names the variable anywhere in it.
fn names_variable(expr: &Expr, name: &str) -> bool {
    let mut found = false;
    crate::waits::walk_expr(expr, &mut |inner| found |= matches!(&inner.kind, ExprKind::Var(var) if var == name), &mut |_| {});
    found
}

/// Where the way out of a `try` or `?? return` written in its turn drops the values kept before
/// it (see `Emitter::leave_in_turn`).
const UNWIND: &str = "/*sg_unwind*/";

/// The methods of `char` (and the ASCII ones of `byte`) that the back end writes inline.
fn is_char_method(name: &str) -> bool {
    name.starts_with("isAscii")
        || matches!(
            name,
            "toAsciiUpper" | "toAsciiLower" | "isWhitespace" | "utf8Length" | "tryToChar" | "isLetter" | "isNumeric" | "isAlphanumeric" | "isUpper" | "isLower" | "isControl" | "toUpper" | "toLower" | "foldCase"
        )
}

/// What a `T*` or a `shared T` points at: what is reached through it as through a `T*`.
fn pointee(ty: &Ty) -> Option<&Ty> {
    match ty {
        // An `IShape*` is a value of its own, two words: nothing is reached along it.
        Ty::Ptr(inner) if matches!(**inner, Ty::Interface(_)) => None,
        Ty::Ptr(inner) | Ty::Shared(inner, _) => Some(inner),
        _ => None,
    }
}

/// Whether a value of this type is written by the helper of its type: a struct, an enum
/// or a collection, also behind a borrow or a pointer.
fn has_helper(ty: &Ty) -> bool {
    let mut core = ty.strip_borrow();
    while let Some(inner) = pointee(core) {
        core = inner;
    }
    matches!(core, Ty::Struct(_) | Ty::Enum(_) | Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Array(..) | Ty::Slice(_))
}

/// The C statement that adds this text to what `out` is writing.
fn put_text(text: &str) -> String {
    format!("sg_put(out, {}, {});", c_string(text), text.len())
}

/// The parts of a line made only of texts, each as an `sg_str`, when its format holds nothing but
/// its words and `%.*s` (each with its length and its bytes among the values); `None` when it
/// writes a number, a `bool` or a width, which `sg_format` writes.
fn concatenated(format: &str, values: &[String]) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut words = String::new();
    let mut taken = 0;
    let mut rest = format;
    while let Some(at) = rest.find('%') {
        words.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("%%") {
            words.push('%');
            rest = after;
        } else {
            rest = rest.strip_prefix("%.*s")?;
            if !words.is_empty() {
                parts.push(format!("SG_STR({}, {})", c_string(&words), words.len()));
                words.clear();
            }
            let (len, ptr) = (values.get(taken)?, values.get(taken + 1)?);
            parts.push(format!("{{ (const uint8_t*)({ptr}), (int64_t)({len}) }}"));
            taken += 2;
        }
    }
    words.push_str(rest);
    if !words.is_empty() {
        parts.push(format!("SG_STR({}, {})", c_string(&words), words.len()));
    }
    (taken == values.len() && !parts.is_empty()).then_some(parts)
}

/// A C string literal for any text.
fn c_string(text: &str) -> String {
    let mut out = String::from("\"");
    for byte in text.bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            // `??` followed by some characters is a trigraph in C.
            b'?' => out.push_str("\\?"),
            32..=126 => out.push(byte as char),
            // Three octal digits: nothing after them can be read as part of the escape.
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push('"');
    out
}

fn int_name(ty: IntTy) -> &'static str {
    ty.name()
}

/// The member of C's `offsetof` for the path of `Memory.offsetOf`: `m_header.m_length`.
fn offset_member(path: &[FieldStep]) -> String {
    path.iter().map(|step| format!("m_{}", step.name)).collect::<Vec<_>>().join(".")
}

fn int_ctype(ty: IntTy) -> &'static str {
    match ty {
        IntTy::Sbyte => "int8_t",
        IntTy::Byte => "uint8_t",
        IntTy::Short => "int16_t",
        IntTy::Ushort => "uint16_t",
        IntTy::Int => "int32_t",
        IntTy::Uint => "uint32_t",
        IntTy::Long | IntTy::Nint => "int64_t",
        IntTy::Ulong | IntTy::Nuint => "uint64_t",
        IntTy::CLong => "long",
        IntTy::CULong => "unsigned long",
    }
}

/// A number in C, in its type. The least `long` cannot be written as a C constant, since
/// `9223372036854775808` alone is too large; a number past every `long` is unsigned.
fn int_literal(value: i128, ty: IntTy) -> String {
    let ctype = int_ctype(ty);
    match value {
        v if v == i64::MIN as i128 => format!("(({ctype})(-9223372036854775807LL - 1))"),
        v if v > i64::MAX as i128 => format!("(({ctype}){v}ULL)"),
        v => format!("(({ctype}){v}LL)"),
    }
}

fn float_ctype(ty: FloatTy) -> &'static str {
    match ty {
        FloatTy::Float => "float",
        FloatTy::Double => "double",
    }
}

/// A fractional number in C, in its type: `1.5`, `1e9`, `2.0f`. A whole number made
/// fractional by the checker gets its point.
fn float_literal(text: &str, ty: FloatTy) -> String {
    let point = if text.contains(['.', 'e']) { "" } else { ".0" };
    let suffix = if ty == FloatTy::Float { "f" } else { "" };
    format!("({text}{point}{suffix})")
}

/// The C name of a static: `sg_s_` and its full name.
fn static_cname(full: &str) -> String {
    format!("sg_s_{}", cname(full))
}

/// The C name of the function that gives the value of a static (`StaticDecl::init`).
fn cname_of_init(init: &str) -> String {
    cname(init)
}

/// A local as C can name it: the name `a?.b` binds has a `?`, which C does not take.
fn local_cname(name: &str) -> String {
    // The variable `var (q, r) = e` takes apart is named by what its parentheses hold.
    if name.starts_with('(') {
        let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|word| !word.is_empty()).collect();
        return format!("tuple_{}", words.join("_"));
    }
    name.replace(OR_NULL, "held")
}

/// The C name of a const: `sg_k_` and its full name, one of a block with where it is written.
fn const_cname(full: &str) -> String {
    format!("sg_k_{}", cname(full).replace('#', "_at"))
}

/// A const of a number, a `bool` or a `char` in C, as a constant expression. A fractional
/// number is written with the fewest digits that give it back.
/// The least bytes of zeros behind a lock that are set up where the static is first used
/// (`Emitter::set_up_late`): a page.
const LATE_BYTES: u64 = 4096;

/// Whether a const or a static of this type and value is an array of zeros, which is written as
/// no data: `{ 0 }` where a value is asked for, and on its own a variable C fills with zeros,
/// which takes no room in the file of the program (choice 2655). An array of no items has
/// nothing to write a zero for.
fn zero_data(ty: &Ty, value: &ConstVal) -> bool {
    matches!(ty, Ty::Array(_, length) if *length > 0) && value.is_zero()
}

/// The bytes of an array as a text of C, which fills the array to its last byte: a file of
/// `embed` may be 64 MB, and a C compiler takes a list of numbers that long in a hundred times
/// the memory (#45). A printable byte stands as it is, any other as three octal digits, which
/// no digit after them can lengthen; `?` is escaped, against trigraphs.
fn bytes_init(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3 + bytes.len() / 24 + 8);
    out.push_str("{ \"");
    for (at, byte) in bytes.iter().enumerate() {
        if at > 0 && at % 96 == 0 {
            out.push_str("\"\n\"");
        }
        match byte {
            b'"' | b'\\' | b'?' => {
                out.push('\\');
                out.push(*byte as char);
            }
            b' '..=b'~' => out.push(*byte as char),
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push_str("\" }");
    out
}

fn const_scalar(value: &ConstVal) -> String {
    match value {
        ConstVal::Int(ty, value) => int_literal(*value, *ty),
        ConstVal::Bool(value) => value.to_string(),
        ConstVal::Char(value) => format!("((uint32_t){}u)", *value as u32),
        ConstVal::Float(ty, value) => {
            let ctype = float_ctype(*ty);
            match ty {
                _ if value.is_nan() => format!("(({ctype})NAN)"),
                _ if value.is_infinite() => format!("(({ctype}){}INFINITY)", if *value < 0.0 { "-" } else { "" }),
                FloatTy::Float => format!("({:e}f)", *value as f32),
                FloatTy::Double => format!("({value:e})"),
            }
        }
        _ => unreachable!("an array, a struct or an enum is defined outside the functions"),
    }
}

/// `int.MaxValue`, `double.NaN`, `float.Pi` in C. A fractional constant is written with the
/// fewest digits that give it back.
fn constant(ty: &Ty, name: &str) -> String {
    match ty {
        // `CancellationToken.None`: a token of no source.
        Ty::Token => "((sg_cancel*)NULL)".to_string(),
        Ty::Int(ty) => int_literal(if name == "MinValue" { ty.min() } else { ty.max() }, *ty),
        Ty::Float(ty) => {
            let ctype = float_ctype(*ty);
            let (single, double) = match name {
                "NaN" => return format!("(({ctype})NAN)"),
                "Infinity" => return format!("(({ctype})INFINITY)"),
                "MinValue" => (f32::MIN, f64::MIN),
                "MaxValue" => (f32::MAX, f64::MAX),
                "Pi" => (std::f32::consts::PI, std::f64::consts::PI),
                _ => (std::f32::consts::E, std::f64::consts::E),
            };
            match ty {
                FloatTy::Float => format!("({single:e}f)"),
                FloatTy::Double => format!("({double:e})"),
            }
        }
        _ => unreachable!("the checker gives constants to number types only"),
    }
}

/// The C function that writes a fractional number into a text.
fn float_put(ty: FloatTy) -> &'static str {
    match ty {
        FloatTy::Float => "sg_put_float",
        FloatTy::Double => "sg_put_double",
    }
}

/// The C name of a math function on the type: `sqrt`, `sqrtf`.
fn float_fn(name: &str, ty: FloatTy) -> String {
    let base = match name {
        "abs" => "fabs",
        "truncate" => "trunc",
        "fusedMultiplyAdd" => "fma",
        "expMinusOne" => "expm1",
        "logOnePlus" => "log1p",
        "gamma" => "tgamma",
        "logGamma" => "sg_lgamma",
        "fraction" => "sg_fraction",
        "nextUp" => "sg_next_up",
        "nextDown" => "sg_next_down",
        "roundToEven" => "rint",
        "ieeeRemainder" => "remainder",
        // The bits of the sign moved over, which the C compiler does without the library.
        "copySign" => "__builtin_copysign",
        "scaleByPowerOfTwo" => "scalbn",
        other => other,
    };
    if ty == FloatTy::Float { format!("{base}f") } else { base.to_string() }
}

/// How `printf` and the writing helpers take a number of this type: as it is, signed or not.
fn int_shown(ty: IntTy) -> (&'static str, &'static str, &'static str) {
    if ty.signed() {
        ("%lld", "long long", "sg_put_int")
    } else {
        ("%llu", "unsigned long long", "sg_put_uint")
    }
}

/// A piece of a line whose format has no width, as `sg_vlines` would write it (choice 1544):
/// bytes, a text (its length and its bytes), a word of C (`true`, `false`), a number with a sign
/// and one without, each with the least count of its digits (`{n:D4}`, 1 when none is asked;
/// choice 1673).
enum Step {
    Bytes(String),
    Text(String, String),
    Word(String),
    Int(String, usize),
    Uint(String, usize),
    /// The value, the least count of digits, and whether the letters are upper case.
    Hex(String, usize, bool),
}

/// The pieces of a format of `sg_vlines` and its values, when each is written as it is: then
/// the line is written where it is made, and nothing reads its format while it runs. `None`
/// where something has a width or more than 20 digits, which `sg_vlines` writes.
fn steps(format: &str, values: &[String]) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    let mut bytes = String::new();
    let mut values = values.iter();
    let mut rest = format;
    while let Some(at) = rest.find('%') {
        bytes.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            bytes.push('%');
            rest = after;
            continue;
        }
        let (step, after) = if let Some(after) = rest.strip_prefix(".*s") {
            (Step::Text(values.next()?.clone(), values.next()?.clone()), after)
        } else if let Some(after) = rest.strip_prefix("lld") {
            (Step::Int(values.next()?.clone(), 1), after)
        } else if let Some(after) = rest.strip_prefix("llu") {
            (Step::Uint(values.next()?.clone(), 1), after)
        } else if let Some(after) = rest.strip_prefix("llx") {
            (Step::Hex(values.next()?.clone(), 1, false), after)
        } else if let Some(after) = rest.strip_prefix("llX") {
            (Step::Hex(values.next()?.clone(), 1, true), after)
        } else if let Some((least, after)) = least_digits(rest) {
            // `%.4lld`, `{n:D4}`, `{n:x4}`: the zeros written before the digits here too.
            if let Some(after) = after.strip_prefix("lld") {
                (Step::Int(values.next()?.clone(), least), after)
            } else if let Some(after) = after.strip_prefix("llu") {
                (Step::Uint(values.next()?.clone(), least), after)
            } else if let Some(after) = after.strip_prefix("llx") {
                (Step::Hex(values.next()?.clone(), least, false), after)
            } else {
                (Step::Hex(values.next()?.clone(), least, true), after.strip_prefix("llX")?)
            }
        } else {
            (Step::Word(values.next()?.clone()), rest.strip_prefix('s')?)
        };
        if !bytes.is_empty() {
            steps.push(Step::Bytes(std::mem::take(&mut bytes)));
        }
        steps.push(step);
        rest = after;
    }
    bytes.push_str(rest);
    if !bytes.is_empty() {
        steps.push(Step::Bytes(bytes));
    }
    match values.next() {
        Some(_) => None,
        None => Some(steps),
    }
}

/// The least count of digits of `.4lld` or `.4llu` at the start of `rest`, 1 to 20, and what
/// follows the count.
fn least_digits(rest: &str) -> Option<(usize, &str)> {
    let digits = rest.strip_prefix('.')?;
    let end = digits.find(|c: char| !c.is_ascii_digit())?;
    let least: usize = digits[..end].parse().ok()?;
    let after = &digits[end..];
    ((1..=20).contains(&least) && ["lld", "llu", "llx", "llX"].iter().any(|kind| after.starts_with(kind))).then_some((least, after))
}

/// The width after `,` (`{n,8}`, `{name,-10}`) put on the value just added to a format of
/// `sg_vlines`, which counts it in characters: `%8lld`, `%-10.*s`.
fn widen(format: &mut String, width: i32) {
    if width == 0 {
        return;
    }
    let at = format.rfind('%').expect("a value was just added") + 1;
    format.insert_str(at, &width.to_string());
}

/// A borrow of a borrow is the inner borrow: looking at a field that itself borrows gives
/// the pointer the field holds.
fn flat(mut ty: &Ty) -> &Ty {
    while let Ty::Read(inner) | Ty::Ref(inner) = ty {
        if !inner.is_borrow() {
            break;
        }
        ty = inner;
    }
    ty
}

/// The C place of the value behind the borrows and pointers at `place`, and its type.
fn behind<'t>(place: &str, ty: &'t Ty) -> (String, &'t Ty) {
    let (mut at, mut ty) = (place.to_string(), flat(ty));
    while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) | Ty::Shared(inner, _) = ty {
        if matches!(**inner, Ty::Interface(_)) {
            break;
        }
        (at, ty) = (format!("(*{at})"), flat(inner));
    }
    (at, ty)
}

/// `read string`: the one borrow that is not a plain pointer.
fn is_text_view(ty: &Ty) -> bool {
    matches!(flat(ty), Ty::Read(inner) if **inner == Ty::Str)
}

/// `read T[]` and `ref T[]`: a window onto items, kept as where they are and how many. Like
/// `read string`, it is a value of its own and not a pointer to one.
fn is_window(ty: &Ty) -> bool {
    matches!(flat(ty), Ty::Read(inner) | Ty::Ref(inner) if matches!(**inner, Ty::Slice(_)))
}

/// `read IShape` and `ref IShape`: where a value lies and the table of its type for the
/// interface (choice 2928). Like a window, it is a value of its own and not a pointer to one.
fn is_dyn(ty: &Ty) -> bool {
    matches!(flat(ty), Ty::Read(inner) | Ty::Ref(inner) if matches!(**inner, Ty::Interface(_)))
}

/// A borrow that is a value of its own, wider than a pointer: a window, or a value of an
/// interface.
fn is_wide(ty: &Ty) -> bool {
    is_window(ty) || is_dyn(ty)
}

/// The array or the slice a value is or leads to, behind borrows and pointers.
fn items_behind(ty: &Ty) -> Option<&Ty> {
    let mut ty = ty.strip_borrow();
    while let Some(inner) = pointee(ty) {
        ty = inner;
    }
    matches!(ty, Ty::Array(..) | Ty::Slice(_)).then_some(ty)
}

fn is_text(ty: &Ty) -> bool {
    *ty.strip_borrow() == Ty::Str
}

/// Whether this is text on the heap: `string*`, or a borrow of one.
fn is_text_behind_pointer(ty: &Ty) -> bool {
    let mut ty = ty.strip_borrow();
    let mut behind = false;
    while let Some(inner) = pointee(ty) {
        (ty, behind) = (inner, true);
    }
    behind && *ty == Ty::Str
}

/// A `List<Task<R>>`.
fn is_task_list(ty: &Ty) -> bool {
    matches!(ty, Ty::List(item) if matches!(**item, Ty::Task(_)))
}

/// Whether the items of the list behind this type are borrows that C keeps as pointers
/// (1732): not a `read string` or a window, which are values of their own.
fn lent_item(ty: &Ty) -> bool {
    match list_behind(ty) {
        Some((Ty::List(item), _)) => matches!(**item, Ty::Read(_)) && !is_text_view(item) && !is_window(item),
        _ => false,
    }
}

/// The name a type has inside the names of its helpers: `sg_drop_P_S_Node`. `None` for a type
/// the back end does not hold in a `T*` or a `T?` yet.
fn mangle(ty: &Ty) -> Option<String> {
    Some(match ty {
        Ty::Int(ty) => ty.name().to_string(),
        Ty::Float(ty) => ty.name().to_string(),
        Ty::Bool => "bool".to_string(),
        Ty::Char => "char".to_string(),
        Ty::Str => "string".to_string(),
        Ty::Reader(_) => "reader".to_string(),
        Ty::Writer => "writer".to_string(),
        Ty::Source => "source".to_string(),
        Ty::Token => "token".to_string(),
        Ty::Group => "tgroup".to_string(),
        Ty::Listener(Net::Tcp) => "listener".to_string(),
        Ty::Listener(Net::Unix) => "unix_listener".to_string(),
        // A connection of either kind is the same socket of the system.
        Ty::Socket(_) => "socket".to_string(),
        Ty::CString => "cstring".to_string(),
        Ty::Struct(name) => format!("S_{}", cname(name)),
        Ty::Enum(name) => format!("E_{}", cname(name)),
        // A value of an interface: `sg_I_...` is its two words, lent or owned.
        Ty::Interface(name) => format!("I_{}", cname(name)),
        Ty::Read(inner) | Ty::Ref(inner) if matches!(**inner, Ty::Interface(_)) => mangle(inner)?,
        Ty::Ptr(inner) => format!("P_{}", mangle(inner)?),
        Ty::Raw(inner) if **inner == Ty::Void => "R_void".to_string(),
        Ty::Raw(inner) => format!("R_{}", mangle(inner)?),
        Ty::Shared(inner, checked) => format!("{}_{}", if *checked { "SC" } else { "SH" }, mangle(inner)?),
        Ty::Weak(inner, checked) => format!("{}_{}", if *checked { "WC" } else { "WK" }, mangle(inner)?),
        Ty::Locked(inner) => format!("LK_{}", mangle(inner)?),
        Ty::Atomic(inner) => format!("AT_{}", mangle(inner)?),
        // A task is named after what it gives.
        Ty::Task(result) if **result == Ty::Void => "TK_void".to_string(),
        Ty::Task(result) => format!("TK_{}", mangle(result)?),
        Ty::Channel(item) => format!("CH_{}", mangle(item)?),
        Ty::Sender(item) => format!("SN_{}", mangle(item)?),
        Ty::Nullable(inner) => match &**inner {
            // An `IShape*?` is the two words and a flag.
            Ty::Ptr(behind) if matches!(**behind, Ty::Interface(_)) => format!("O_{}", mangle(inner)?),
            // A pointer that may be `null` is the same pointer.
            Ty::Ptr(_) | Ty::Shared(..) | Ty::Weak(..) => mangle(inner)?,
            Ty::Nullable(_) => return None,
            _ => format!("O_{}", mangle(inner)?),
        },
        Ty::List(item) => format!("L_{}", mangle(item)?),
        // An array has its length in its name: `int[3]` and `int[4]` are two types.
        Ty::Array(item, length) => format!("A{length}_{}", mangle(item)?),
        // A vector likewise (2415); a window is `V_`.
        Ty::Vector(item, length) => format!("V{length}_{}", mangle(item)?),
        // A window onto items, whether it is read through or written through.
        Ty::Slice(item) => format!("V_{}", mangle(item)?),
        Ty::Read(_) | Ty::Ref(_) if is_window(ty) => mangle(flat(ty).strip_borrow())?,
        // A look at a text, where it is held by something else: `Result<read string, E>`.
        Ty::Read(_) | Ty::Ref(_) if is_text_view(ty) => "str".to_string(),
        // The item of a list of borrows (1732): a pointer to what it reads.
        Ty::Read(inner) if !is_option(inner) => format!("R_{}", mangle(inner)?),
        Ty::Set(item) => format!("H_{}", mangle(item)?),
        Ty::Map(key, value) => {
            let key = mangle(key)?;
            format!("M{}_{key}_{}", key.len(), mangle(value)?)
        }
        // What a `for` over a map gives: an entry of that map.
        Ty::Entry(key, value) => format!("E_{}", mangle(&Ty::Map(key.clone(), value.clone()))?),
        // A function type is named after the way it is written, letter by letter.
        Ty::Func(..) | Ty::CFunc(..) => {
            let mut name = String::from(if matches!(ty, Ty::Func(..)) { "F_" } else { "C_" });
            for letter in ty.to_string().chars() {
                match letter {
                    'a'..='z' | 'A'..='Z' | '0'..='9' => name.push(letter),
                    '_' => name.push_str("__"),
                    other => {
                        let _ = write!(name, "_{:02x}", other as u32);
                    }
                }
            }
            name
        }
        // The length of the first name keeps two different pairs from sharing a name.
        Ty::Result(ok, error) => {
            let ok = match &**ok {
                Ty::Void => "void".to_string(),
                // Success that is a look at a value someone else owns: a pointer to it.
                Ty::Read(inner) if !is_text_view(ok) && !is_window(ok) && !inner.is_borrow() && lent_option(ok).is_none() => format!("B_{}", mangle(inner)?),
                _ => mangle(ok)?,
            };
            format!("R{}_{ok}_{}", ok.len(), mangle(error)?)
        }
        _ => return None,
    })
}

/// The C name of what calls the method `method` through a value of the interface `interface`.
fn interface_caller(interface: &str, method: &str) -> String {
    format!("sg_ic_{}_{method}", cname(interface))
}

/// What a `shared` or `weak` value holds, and what is in front of it (`how` in
/// `SHARED_RUNTIME`): `true` / `false` for a `checked` value or a plain one, `2` for a `locked`
/// one, whose mutex needs the threads of the runtime.
fn held_how<'t>(inner: &'t Ty, checked: bool, made: &mut HashSet<String>) -> (&'t Ty, String) {
    match inner {
        Ty::Locked(held) => {
            made.insert("threads".to_string());
            (held, "2".to_string())
        }
        _ => (inner, checked.to_string()),
    }
}

/// Whether a field is copied out before a helper is given its address: a bit field has none,
/// and a field of a `packed` struct may lie where its type is not reached through a pointer.
fn copied(decl: &StructDecl, field: &FieldDecl) -> bool {
    decl.layout.packed.is_some() || field.bits.is_some()
}

/// A full name inside a C name. A name of the root is written as it is. A name of a module has
/// each folder in front, with its length: `shop.parts.Part` is `4shop_5parts_Part`. No name
/// of the root starts with a digit, so the two never meet, and the lengths keep two modules
/// apart whatever their names are.
/// The C name of a method of a type: `f_`, the type, and the name of the method. A copy of a
/// method with type parameters of its own, `convert<string>`, has its types written as those of
/// a copy of a generic function are (see `cname`).
fn method_cname(owner: &str, name: &str) -> String {
    let Some(types) = name.find('<') else { return format!("f_{}_{name}", cname(owner)) };
    // `0` starts no name of a method, and every sign of the types is written as its code.
    let mut out = format!("f_{}_0{}", cname(owner), &name[..types]);
    for sign in name[types..].chars() {
        match sign.is_ascii_alphanumeric() {
            true => out.push(sign),
            false => {
                let _ = write!(out, "_{:02x}", sign as u32);
            }
        }
    }
    out
}

fn cname(full: &str) -> String {
    // A copy of a generic function, `shop.larger<shop.Point>`: `0`, which starts no other name,
    // the name of the function, and its types with every sign written as `_` and its code in
    // hex, the `_` of a name too, so that two copies never have one name.
    if let Some(types) = full.find('<') {
        let mut out = format!("0{}", cname(&full[..types]));
        for sign in full[types..].chars() {
            match sign.is_ascii_alphanumeric() {
                true => out.push(sign),
                false => {
                    let _ = write!(out, "_{:02x}", sign as u32);
                }
            }
        }
        return out;
    }
    let mut parts: Vec<&str> = full.split('.').collect();
    let name = parts.pop().unwrap_or(full);
    let mut out = String::new();
    for part in parts {
        let _ = write!(out, "{}{part}_", part.len());
    }
    // A const or a static of a block, and the function of a static's value, have `#` in their
    // names, which no name written in the program has.
    out + &name.replace('#', "_at")
}

/// Whether computing the expression can leave the function (`may_leave`) or wait: it holds an
/// `await`.
fn may_leave_or_wait(expr: &Expr) -> bool {
    may_leave(expr) || holds_await(expr)
}

/// Whether the expression holds an `await`.
fn holds_await(expr: &Expr) -> bool {
    let mut found = matches!(expr.kind, ExprKind::Await(_) | ExprKind::Select { awaited: true, .. });
    sums::children(expr, &mut |inner| found = found || holds_await(inner));
    found
}

/// What walking a statement towards its first `try` found (see `Emitter::hoistable`).
enum Walk {
    /// The `try`, with only reads before it.
    Found(*const Expr),
    /// Reads only, and no `try`.
    Pure,
    /// Something more than a read, before any `try`.
    Stop,
}

/// Whether `expr` names one of `names`.
fn names_in(expr: &Expr, names: &[String], found: &mut bool) {
    if let ExprKind::Var(name) = &expr.kind {
        *found |= names.contains(name);
    }
    sums::children(expr, &mut |inner| names_in(inner, names, found));
}

/// `n` of an index written `^n`, read as `End - n` (1921).
fn from_end(expr: &Expr) -> Option<&Expr> {
    match &expr.kind {
        ExprKind::Binary(BinOp::Sub, end, count) if matches!(end.kind, ExprKind::End) => Some(count),
        _ => None,
    }
}

/// Whether computing the expression can leave the function: it holds a `try`, a `?? return`,
/// or a `match`, whose arms may.
fn may_leave(expr: &Expr) -> bool {
    let any = |list: &mut dyn Iterator<Item = &Expr>| list.filter(|inner| may_leave(inner)).count() > 0;
    match &expr.kind {
        ExprKind::Try { .. } | ExprKind::Return(_) | ExprKind::Match { .. } | ExprKind::Select { .. } => true,
        ExprKind::Await(inner) | ExprKind::Unsafe(inner) | ExprKind::RawCast { expr: inner, .. } => may_leave(inner),
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Null | ExprKind::Var(_) | ExprKind::FuncRef(_) | ExprKind::CVar(_) | ExprKind::Constant { .. } | ExprKind::Const(_) | ExprKind::Static(_) | ExprKind::Embed(_) | ExprKind::SizeOf { .. } | ExprKind::End => false,
        ExprKind::Array { args, items, .. } => any(&mut args.iter().chain(items.iter().flatten())),
        ExprKind::AsSlice(inner)
        | ExprKind::AsInterface { inner, .. }
        | ExprKind::Field { recv: inner, .. }
        | ExprKind::New(inner)
        | ExprKind::Atomic(inner)
        | ExprKind::NewShared { value: inner, .. }
        | ExprKind::Open { inner, .. }
        | ExprKind::Within(inner)
        | ExprKind::Share(inner)
        | ExprKind::WeakOf(inner)
        | ExprKind::Load(inner)
        | ExprKind::Unbox(inner)
        | ExprKind::Widen(_, inner)
        | ExprKind::IsNull { expr: inner, .. }
        | ExprKind::IsVariant { expr: inner, .. }
        | ExprKind::Unary(_, inner)
        | ExprKind::Cast { expr: inner, .. }
        | ExprKind::Borrow { expr: inner, .. } => may_leave(inner),
        ExprKind::Binary(_, left, right) | ExprKind::Coalesce { left, right, .. } => may_leave(left) || may_leave(right),
        ExprKind::Cond { cond, then, els } => may_leave(cond) || may_leave(then) || may_leave(els),
        ExprKind::Index { recv, index, .. } => may_leave(recv) || may_leave(index),
        ExprKind::Slice { recv, from, to } => may_leave(recv) || any(&mut from.iter().chain(to).map(|inner| &**inner)),
        ExprKind::Interp(parts) => any(&mut parts.iter().filter_map(|part| match part {
            InterpPart::Expr(inner, _) => Some(inner),
            InterpPart::Text(_) => None,
        })),
        ExprKind::StructLit { fields, .. } => any(&mut fields.iter().map(|field| &field.value)),
        ExprKind::With { base, fields } => any(&mut std::iter::once(&**base).chain(fields.iter().map(|field| &field.value))),
        ExprKind::Allocate { args, .. } | ExprKind::Variant { args, .. } | ExprKind::Call { args, .. } | ExprKind::Tuple(args) => any(&mut args.iter()),
        ExprKind::Method { recv, args, .. } => may_leave(recv) || any(&mut args.iter()),
        ExprKind::Collection { args, items, .. } => any(&mut args.iter()) || any(&mut items.iter().flatten().flat_map(|item| item.values.iter())),
    }
}

/// A `T?` that is kept as a value and a flag: every `T?` but a pointer.
fn is_option(ty: &Ty) -> bool {
    match ty {
        // An `IShape*?` too: the two words of an `IShape*` and a flag.
        Ty::Nullable(inner) => inner.interface().is_some() || !matches!(**inner, Ty::Ptr(_) | Ty::Shared(..) | Ty::Weak(..)),
        _ => false,
    }
}

/// A `T*?`, a `shared T?` or a `weak T?` is the pointer, null for nothing: the type it is.
fn unpointed(ty: &Ty) -> &Ty {
    match ty {
        Ty::Nullable(inner) if !is_option(ty) => inner,
        _ => ty,
    }
}

/// The body of a step of the list that drops a deep value (`runtime/deep.c`), which goes on
/// from its part `i`: a part `(false, statement)` runs where it is; a part `(true, statement)`
/// goes into a value whose type holds itself and gives back what is to be dropped next (see
/// `Emitter::step_part`), with the step `me` put back on the list at the part after it, unless
/// nothing is after it. A `switch`, after which the step gives back nothing.
fn staged(me: &str, parts: &[(bool, String)]) -> String {
    let mut out = String::from("switch (i) {\n    case 0: ");
    let mut stage = 0;
    for (at, (deep, text)) in parts.iter().enumerate() {
        if !deep {
            out.push_str(text);
            continue;
        }
        stage += 1;
        if parts[at + 1..].iter().any(|(_, text)| !text.is_empty()) {
            let _ = write!(out, "sg_deep_push(s, {me}, p, {stage}); ");
        }
        let _ = write!(out, "{text}\n    case {stage}: ");
    }
    out.push_str("break;\n    }");
    out
}

/// A `T?` of text or of a slice, which a `read` lends as a window of length -1 for nothing.
fn is_view_option(option: &Ty) -> bool {
    matches!(option, Ty::Nullable(inner) if matches!(**inner, Ty::Str | Ty::Slice(_)))
}

/// A `read T?` whose `T?` would be a value and a flag: the `T?` behind it. In C it is not a
/// pointer to that pair but a pointer to the `T`, null when there is nothing (for text, a
/// window of length -1): what a function gives back points straight at what it was lent.
/// A `ref T?` stays a pointer to the pair, because `null` can be written through it.
fn lent_option(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Read(inner) if is_option(inner) => Some(inner),
        _ => None,
    }
}

/// The structs and enums a field of this type needs to be defined first.
fn held_types<'t>(ty: &'t Ty, found: &mut Vec<&'t str>) {
    match ty {
        Ty::Struct(name) | Ty::Enum(name) => found.push(name),
        Ty::Nullable(inner) | Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Weak(inner, _) | Ty::Array(inner, _) => held_types(inner, found),
        Ty::Result(ok, error) => {
            held_types(ok, found);
            held_types(error, found);
        }
        _ => {}
    }
}

/// Whether an argument is a run of bytes lent to look at, `read byte[]`, as `indexOf` of bytes
/// takes one (choice 1843).
fn is_byte_run(ty: &Ty) -> bool {
    matches!(ty, Ty::Read(inner) if matches!(&**inner, Ty::Slice(of) if **of == Ty::Int(IntTy::Byte)))
}

/// The list a value is or leads to, behind borrows and pointers, and how many pointers.
fn list_behind(ty: &Ty) -> Option<(&Ty, usize)> {
    let mut ty = ty.strip_borrow();
    let mut boxes = 0;
    while let Some(inner) = pointee(ty) {
        (ty, boxes) = (inner, boxes + 1);
    }
    matches!(ty, Ty::List(_)).then_some((ty, boxes))
}

/// The map or set a value is or leads to, behind borrows and pointers, and how many pointers.
fn table_behind(ty: &Ty) -> Option<(&Ty, usize)> {
    let mut ty = ty.strip_borrow();
    let mut boxes = 0;
    while let Some(inner) = pointee(ty) {
        (ty, boxes) = (inner, boxes + 1);
    }
    matches!(ty, Ty::Map(..) | Ty::Set(_)).then_some((ty, boxes))
}

/// The table template for a map (`map`) or for a set: keeps the lines meant for it.
fn table_lines(map: bool) -> String {
    let mut out = String::new();
    let mut rest = TABLE;
    let (mut keep, mut stack) = (true, Vec::new());
    while let Some(at) = rest.find('@') {
        let (before, mark) = rest.split_at(at);
        if keep {
            out.push_str(before);
        }
        let open = mark.starts_with("@V{") || mark.starts_with("@S{");
        let close = mark.starts_with("@V}") || mark.starts_with("@S}");
        if open {
            stack.push(keep);
            keep = keep && (mark.starts_with("@V{") == map);
            rest = &mark[3..];
        } else if close {
            keep = stack.pop().expect("the template closes what it opened");
            rest = &mark[3..];
        } else {
            if keep {
                out.push('@');
            }
            rest = &mark[1..];
        }
    }
    if keep {
        out.push_str(rest);
    }
    out
}

/// A value that is written out in full where it is used: when it is computed cannot matter.
fn is_constant(expr: &Expr) -> bool {
    matches!(expr.kind, ExprKind::Int(..) | ExprKind::Bool(_) | ExprKind::Str(_) | ExprKind::Null)
}

/// What one variant of an enum carries: the name, the type and the place in the source of each value.
type Carried = Vec<(String, Ty, Span)>;

/// The tag an enum has after its value was moved out: no variant, so nothing is dropped.
const MOVED_TAG: usize = 255;

/// What `main` does after it has returned and its values are gone: a `shared` value still
/// alive holds itself up, and is reported (only a debug build keeps the list, see `sg_leaks`);
/// and a program in which a task of a `TaskGroup` panicked ends with 1 (choice 2634).
const LEAKS: &str = "#if defined(SG_STATICS) && (defined(SG_LEAKS) || SG_COUNT)\n    sg_statics_end();\n#endif\n#ifdef SG_LEAKS\n    if (sg_leaks(\"the program\")) return 1;\n#endif\n#if SG_COUNT\n    if (sg_blocks_left(\"the program\", 0)) return 1;\n#endif\n#if SG_UNWIND\n    if (__atomic_load_n(&sg_some_panicked, __ATOMIC_RELAXED)) return 1;\n#endif\n";

/// What computing an expression can do besides giving its value. It decides whether the
/// order in which two expressions are computed can be seen.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    /// Nothing: it reads what is there.
    Reads,
    /// It can stop the program: a checked operation.
    Stops,
    /// It calls a function, which can print or stop, but cannot change what its neighbours read.
    Acts,
    /// It can change a value that an expression beside it reads: it lends with `ref`.
    Changes,
}

/// An index written `a + c` (see `Emitter::index_sum`): the sum, the type it is widened to, `a`,
/// `c`, whether `c` is written first, and the type of the sum.
struct IndexSum<'a> {
    sum: &'a Expr,
    widened: Option<&'a Ty>,
    other: &'a Expr,
    c: i128,
    first: bool,
    ty: IntTy,
}

/// One piece of a line that is being written.
enum Piece {
    /// A `printf` format and the values for it.
    Text(String, Vec<String>),
    /// A value written by the helper of its type: the helper, a pointer to the value, and the
    /// width it takes (`{p,20}`; 0 when none is written).
    Show(String, String, i32),
}

/// One of several values that C would compute in an order of its own choosing: the arguments
/// of a call, the two sides of an operator, the fields of a literal.
struct Part {
    /// The C type of the value; empty if it cannot be kept in a variable (`panic(...)`).
    ctype: String,
    value: String,
    effect: Effect,
    /// A constant, or already kept in a variable: when it is computed cannot matter.
    settled: bool,
    /// The lines `pre` had before and after the value was written.
    pre: (usize, usize),
    /// Computing it can leave the function: it holds a `try` or a `?? return`.
    leaves: bool,
    span: Span,
    /// Its type, when it owns something: kept under a name before a part after it that can
    /// leave the function, it is dropped on that way out (choice 2340).
    owns: Option<Ty>,
}

/// The values that a call, a struct or an enum value is taking over, as far as they are written.
struct Taking {
    /// Whether the next value can still leave the function (see `Emitter::head`).
    head: bool,
    /// For each value kept under a name: the line that empties the name once it is handed over.
    handed: Vec<String>,
}

/// Where the value of a `match` goes.
#[derive(Clone)]
enum Dest {
    /// Nowhere: the `match` is a statement.
    Unused,
    /// Into a C variable that is already declared, as a value of this type.
    Place(String, Ty),
    /// Out of the function: `return match ...`.
    Return,
}

/// A variable of the function being written.
struct Local {
    name: String,
    /// Its name in C: no two variables of a function share one, so an inner variable never
    /// hides an outer one that still has to be dropped.
    cname: String,
    ty: Ty,
    /// The value was moved out on every way that leads here, so there is nothing to drop.
    /// Only ever set when that is certain; when in doubt the drop is written and finds the
    /// place empty.
    gone: bool,
    /// The line that frees it, when that is not the drop of its type: the list a `for` is
    /// going over has given away the items up to the one of this round.
    drop: Option<String>,
}


/// A number of C of any integer type, with the suffix that keeps it whole.
fn c_number(n: i128) -> String {
    match n {
        n if n == i128::from(i64::MIN) => "(-9223372036854775807LL - 1)".into(),
        n if n < 0 => format!("({n}LL)"),
        n if n > i128::from(i64::MAX) => format!("{n}ULL"),
        n => format!("{n}LL"),
    }
}

/// A loop with a name, being written: `break outer` and `continue outer` from a loop inside it
/// go to its labels in C.
/// The body of a `for` over an iterator function, while it is written: a function of C of its
/// own (`f_main_b7`), called by the copy of the iterator function made for this loop at each
/// `yield`. It reaches the variables of the function around it by their addresses, and says how
/// the round ended by the number it returns: 0 to go on, 1 for a `break`, 2 for a `return` of
/// the function around it (the value in `sg_yr7`), 3 when the loop that function is itself
/// gone over by was left (how, in `sg_yl7`), and 4 and up for a loop around it left or gone on
/// with by name.
struct BodyFn {
    id: usize,
    /// The scopes from here on are those of the body.
    base: usize,
    /// The place of the loop itself in `loops`.
    loops: usize,
    /// The loops around it the body leaves (`true`) or goes on with by name.
    jumps: Vec<(String, bool)>,
    /// The body can end a round otherwise than by going on: it returns a number other than 0
    /// somewhere. A body that cannot is asked nothing after a round (choice 2880).
    leaves: std::cell::Cell<bool>,
}

struct NamedLoop {
    name: String,
    /// Where the loop is in `loops`.
    index: usize,
    /// The label after the loop, and whether a `break` goes there.
    end: (String, bool),
    /// The label at the end of its body, where a `continue` goes, and whether one does.
    next: (String, bool),
}

/// A function whose values may take this many bytes of its stack or more is called through
/// `sg_probe_stack`: the smallest page a system leaves free below a stack.
const PROBE_FROM: u64 = 4096;

/// The most statements of a function written `inline` for the C compiler (choice 2297).
const INLINE_STATEMENTS: usize = 4;

/// Whether a function is small enough to be offered to the C compiler to inline (choice 2297):
/// no loop and no `lock` (whose work is in the loop, or waits), and few statements, counted
/// through the blocks of `if`, `unsafe` and `as`.
fn small_body(body: &Block) -> bool {
    fn count(block: &Block, total: &mut usize) -> bool {
        for stmt in block {
            *total += 1;
            let fits = match &stmt.kind {
                StmtKind::While { .. } | StmtKind::For { .. } | StmtKind::ForEach { .. } | StmtKind::Lock { .. } => false,
                StmtKind::If { then, els, .. } => count(then, total) && els.as_ref().is_none_or(|els| count(els, total)),
                StmtKind::Unsafe(block) | StmtKind::As { body: block, .. } => count(block, total),
                _ => true,
            };
            if !fits || *total > INLINE_STATEMENTS {
                return false;
            }
        }
        true
    }
    let mut total = 0;
    count(body, &mut total)
}

/// The most bytes the values of a function may take of its stack in compiled code: what Windows
/// on Arm unwinds (LLVM refuses a larger frame there), so a program builds on every machine or on
/// none (choice 1346); the stacks of 1 GB (1821) would hold three such frames.
const FRAME_LIMIT: u64 = 256 << 20;

/// What `sg_probe_stack` touches beyond the values counted: what C keeps on the stack besides
/// them (saved registers, the arguments of calls, values it spills).
const PROBE_SPARE: u64 = 64 << 10;

struct Emitter<'a> {
    sources: &'a Sources,
    /// What each const holds (`Program::const_values`).
    consts: &'a std::collections::BTreeMap<String, (Ty, ConstVal)>,
    /// The consts of arrays, structs and enums the code reads: each is defined once, outside
    /// the functions.
    consts_used: std::collections::BTreeSet<String>,
    /// The count each `[Name]` in a type stands for (`Program::sizes`).
    sizes: &'a std::collections::BTreeMap<usize, usize>,
    /// The borrows held apart from others (`Program::windows`), every borrow one is held apart
    /// from, the borrows being emitted, and the temporary each of those of the statement being
    /// written is kept in.
    windows: &'a std::collections::BTreeMap<(usize, usize), Vec<WindowCheck>>,
    /// The hint of a panic at a place, where the checker wrote one (see `Program::hints`).
    hints: &'a std::collections::BTreeMap<(usize, usize), String>,
    windows_kept: HashSet<(usize, usize)>,
    windowing: HashSet<(usize, usize)>,
    window_temps: HashMap<(usize, usize), (String, Ty)>,
    /// The statics of the program, by full name.
    statics: HashMap<&'a str, &'a StaticDecl>,
    /// The statics the code reads: each is defined once, outside the functions.
    statics_used: std::collections::BTreeSet<String>,
    /// The interfaces of the program's own, by full name.
    interfaces: HashMap<&'a str, &'a InterfaceDecl>,
    /// The types that have each of them (`Program::implementors`).
    implementors: &'a HashMap<String, Vec<String>>,
    /// The interfaces whose values the code holds, in the order they were first met: the
    /// table type of each and what calls through it are written once every body is
    /// (`interfaces_written`).
    dyns: Vec<String>,
    /// The tables the code names, each a type and an interface it has, in the order they were
    /// first named: written with the table types.
    tables: Vec<(Ty, String)>,
    /// The functions of the language's own module left out of the C (`Program::left_out`).
    left_out: &'a std::collections::BTreeSet<String>,
    /// The files of the program: a type name is looked up from the file it is written in.
    files: &'a [FileScope],
    structs: HashMap<&'a str, &'a StructDecl>,
    /// The struct made of each tuple type, by the types of its items (see `tuples`).
    tuple_structs: &'a [(Vec<Ty>, String)],
    /// The types the copies of generic functions were made with: a type written `#g3` in a copy
    /// is the fourth of them.
    type_args: &'a [Ty],
    /// The name of each generic struct written with its types, by where it is written.
    instances: &'a HashMap<(usize, usize, usize), String>,
    enums: HashMap<&'a str, &'a EnumDecl>,
    /// `alias P = Point`: each alias by full name.
    aliases: HashMap<&'a str, &'a AliasDecl>,
    /// A debug build: overflow panics. Otherwise it wraps.
    checked: bool,
    /// A debug build, from the first line of C to the last (`checked` is put down for a part
    /// that wraps): the C names what a debugger shows (choices 2490 and 2495).
    debug: bool,
    /// The names the tags of the enums have taken in C, so that no two meet (2490).
    tag_words: HashSet<String>,
    /// The place of each line that can panic, as it is printed under the message.
    /// The places panics are shown at, and whether each is a call of the language's own module.
    locs: Vec<(String, bool)>,
    /// The hint a place gives in place of the one its panic names (see `sg_die_hint`), by its number.
    loc_hints: HashMap<usize, String>,
    /// The arithmetic being written that is widened afterwards: its operations and the hint an
    /// overflow there gives (see `check::widened_arithmetic`).
    widened: Vec<(Vec<Span>, String)>,
    /// An index or an end of a range written `a + c` in a checked build: what the place's
    /// check needs to tell an overflow of the sum (see `sg_sum`), one `static` each.
    sums: Vec<String>,
    temps: usize,
    /// The program has a `TaskGroup`, so a panic under one ends its task alone (choices 2619,
    /// 2621 to 2634): the C is compiled with `-fexceptions`, and the variables of a function that
    /// does not wait drop what they hold by C's `cleanup` attribute, also as a panic unwinds
    /// them. A program without a group is written as before.
    unwinds: bool,
    /// The task given to a group as it is started (`group.add(f(x))`): its place, which its
    /// `sg_site` says (see `site`).
    grouping: Option<Span>,
    /// In an async function of a program that unwinds: each variable of its frame that holds what
    /// it drops, with its type, which the frame drops as a panic unwinds it (`a_unwind_...`).
    frame_drops: std::cell::RefCell<Vec<(String, Ty)>>,
    /// What is asked of a struct or an enum and of all it holds by value (`droppable`,
    /// `clones_itself`, `holds_atomic`), under the question and the name, found once for each
    /// (`once`): found again for every field each time it was asked, the answer for a struct of
    /// two structs of two structs took two to the power of the depth.
    asked: std::cell::RefCell<HashMap<(&'static str, String), bool>>,
    /// The variables freed by C's `cleanup` attribute, whose drop is not written.
    cleaned: HashSet<String>,
    /// The size and the alignment of each struct and enum (`Program::value_layouts`).
    layouts: &'a HashMap<String, (u64, u64)>,
    /// The bytes the values of the function being written may take on the stack, at most: its
    /// parameters and variables, and each value of a struct, an array or an enum it makes.
    frame: u64,
    /// The variables in scope, innermost last.
    scopes: Vec<Vec<Local>>,
    /// For each loop around: how many scopes were open where it starts.
    loops: Vec<usize>,
    /// The loops being written that have a name (`outer: for ...`), innermost last.
    loop_names: Vec<NamedLoop>,
    /// Lines that go before the statement being written: values kept in a temporary.
    pre: Vec<String>,
    /// Lines that go after it: those temporaries are dropped.
    post: Vec<String>,
    /// The C types: the structs, and a value-and-flag struct for each `T?` that is used.
    types: String,
    /// The helpers that drop, move and allocate each type that is used: first all their
    /// declarations, then their bodies, so that they can call each other.
    glue_protos: String,
    glue: String,
    /// The `T*` and `T?` types whose helpers are written.
    made: HashSet<String>,
    /// The parameter types of each function, by its C name.
    sigs: HashMap<String, Vec<Ty>>,
    /// What the function being written returns.
    ret: Ty,
    /// How many expressions that run only sometimes are being written (the right side of
    /// `??`, `&&` and `||`): a move in there is not certain.
    maybe: usize,
    /// An `is` with names after the first part of a chain is being written: the value it
    /// looks at, when a call makes it, is declared before the statement and made in the
    /// condition. The declarations, and the assignments that make the values.
    late: Option<(Vec<String>, Vec<String>)>,
    /// The `$"..."` each variable that keeps one holds, by the variable's name in C (choice
    /// 2343): written where the variable is used.
    kept_lines: HashMap<String, &'a Expr>,
    /// The places those lines name, looked at where they were kept: the C each stands for
    /// when the line is written (a copy of a number, or the place behind a pointer).
    kept_places: HashMap<*const Expr, String>,
    /// The `try` or `?? return` about to be written is computed on a line of its own, in its
    /// turn, though not first in its statement (choice 2340): its way out starts with the mark
    /// `UNWIND`, where `in_order` puts the drops of what it names before it.
    unwind: bool,
    /// The expression about to be written is computed while nothing that would have to be
    /// freed is waiting in its statement: no value that owns something has been computed
    /// before it and is still unnamed. Only there can `try` and `?? return` leave the function,
    /// because what they free on the way out is exactly what has a name: the variables, and
    /// the temporaries made so far. `value` reads it and clears it; an expression hands it on
    /// to the part of itself that is computed first.
    head: bool,
    /// The `try` of the statement being written that is computed before the rest of it, under a
    /// name of its own (choice 1817; see `hoistable`).
    hoist: Option<*const Expr>,
    /// How many ways out of the function were written inside expressions.
    exits: usize,
    /// How many ways out of where the program is were written at all: `return`, `try`,
    /// `?? return`, `break` and `continue`. A `match` inside an expression is asked whether
    /// one of its arms leaves.
    ways_out: usize,
    /// A `test` block is being written: a `try` that meets an error writes it and ends the test.
    in_test: bool,
    /// What the entries of the hash tables are made of: written after every struct is whole.
    late_types: String,
    /// The copy of a loop that runs without the overflow test of its sums is being written:
    /// the statements that add to them, written without the test.
    unchecked: Vec<&'a Stmt>,
    /// In that copy, `break` leaves both copies: it goes to this label after them, and the
    /// flag says that one did.
    break_to: Option<(String, bool)>,
    /// The borrows of `shared checked` values (`sg_guard`) the statements being written have
    /// made so far, innermost statement last; each is let go at the end of what lent it.
    guards: Vec<String>,
    /// The scope the statement being written stands in: the `Local` that lets go of one of its
    /// borrows on a way out goes there, so that it outlives the arms the borrow was made in.
    stmt_scope: Option<usize>,
    /// How many values of arms (of `match`, `?:`, `select`) are being written in the statement:
    /// what they lend is let go where the statement ends, not where the arm does.
    in_arm: usize,
    /// Every borrow of the function being written: they are declared at its start, so that a
    /// way out from anywhere in it can let them go.
    guard_decls: Vec<String>,
    /// The receiver of a method that changes it, lent to read while the arguments are computed
    /// (`Opening::Reserve`): the call lends it to change once they are (see `reserved_call`).
    reserving: Option<String>,
    /// Where each `Task.run` starts its task (`sg_site`): the name of the function, or `NULL`,
    /// and the line; one `static` each.
    sites: Vec<String>,
    /// The functions of the program: a task started through a function value finds the name
    /// of its function by its address (`sg_func_name`).
    funcs: Vec<&'a str>,
    /// The async functions of the program, by name.
    asyncs: HashSet<&'a str>,
    /// Where each function of C is declared, by its full name.
    foreign: HashMap<&'a str, &'a Foreign>,
    /// The functions of C whose names are taken as `CFunc` values.
    addressed: std::collections::BTreeSet<String>,
    /// Which functions put nothing into the block of the output, so that their calls of C do
    /// not give it (choice 2406).
    quiet: crate::quiet::Quiet,
    /// Where the program first holds a `vector`: told on the first lines of the C, so that a
    /// flag of C that takes away the registers of SIMD is refused (choice 2417).
    vectors: Option<Span>,
    /// The block of the output holds nothing of this thread here: inside a quiet function, or a
    /// quiet loop given the block before it. A call of C does not give it.
    clean: bool,
    /// The name the next call is written with, where it differs from the one its parameters are
    /// known by: the adapter of C that does not give the block (`sg_xq_`), or the door of a
    /// quiet function that gives it (`_given`).
    renamed: Option<String>,
    /// Each call of a function of C declared with `...`, by `ffi::adapter_key`: the function,
    /// the number of its adapter, and the types the call gives.
    variadic: std::collections::BTreeMap<String, (String, usize, Vec<Ty>)>,
    /// The async methods, under `owner.name`.
    async_methods: HashSet<String>,
    /// While an async function is written: where each `await` stands, found again by the number
    /// in its `SG_RESUME` mark. The first is the function's name, for a task awaited on a way out
    /// (see `drops`).
    awaits: Option<Vec<Span>>,
    /// The iterator functions, by their names in C: each is written once for every `for` that
    /// goes over it, never as it stands (choice 2880).
    iter_funcs: HashMap<String, (&'a Func, Option<&'a str>)>,
    /// How many loops over an iterator function have been written: the number of the next.
    iter_sites: usize,
    /// The bodies of such loops being written, the innermost last.
    body_fns: Vec<BodyFn>,
    /// The copy of an iterator function being written gives its items to the body of this
    /// number, with what the body reaches, `sg_y`.
    copy: Option<usize>,
    /// The copy being written holds a loop that gives the items of another function on.
    copy_passes: bool,
    /// The copies asked for and not written yet, and every one asked for so far: the name of
    /// the function in C and the number of the body.
    copies: Vec<(String, usize)>,
    copies_asked: HashSet<(String, usize)>,
    /// The call being written is the one at the head of such a loop: the number of the body
    /// its copy gives to, and what the body reaches, as the last argument.
    iter_site: Option<(usize, String)>,
    /// The bodies written as functions, and what is declared for them.
    side_protos: String,
    side_bodies: String,
    /// The bodies written so far that can leave their loop, by their numbers (`BodyFn::leaves`).
    bodies_leave: HashSet<usize>,
    /// The name in C of each body: that of the function it is written in, `_b` and its number
    /// (`f_main_b7`), so that a stack shows it as that function (choice 2881).
    body_names: HashMap<usize, String>,
    /// The name in C of the function or the test being written, which such a body is named after.
    written_in: String,
    /// The ways out of the async function being written that leave from inside an expression
    /// (`try`): written after its body, where the tasks it still has to await can be awaited.
    exit_blocks: Vec<String>,
    /// The frames of the async functions: the name, the C struct, the frames it holds by value,
    /// and the type of the task it becomes, written after every frame.
    frames: Vec<(String, String, Vec<String>, String)>,
    /// While an async function that may drop a writer is written: where it is, for the thread
    /// that closes the writers it drops (see `closing_line`).
    closing: Option<String>,
    /// The functions of the language's own module that take where they were called from, as
    /// a last parameter `sg_caller`: a panic in them is shown at the call of the program that led
    /// there (see `tracks`).
    tracked: HashSet<String>,
    /// The function being written is one of them: every place in it is `sg_caller`.
    at: bool,
    /// Where the call being written is (see `call_at`).
    site: Option<Span>,
    /// Built without an operating system: each statement written, with the C function it is in
    /// and its C, so that what allocates is found (see `freestanding_heap`).
    written_stmts: Option<Vec<(Span, String, String)>>,
    /// The C function being written, and the C of each function with its name in SG.
    in_func: String,
    func_bodies: Vec<(String, String, String)>,
    /// Where each line of the source ends, to tell the line of a place (see `line_mark`).
    newlines: Vec<usize>,
}

/// The mark that ends the lines of SG: what follows is the C's own (see `place_lines`).
const C_LINES: &str = "#line @c\n";

impl<'a> Emitter<'a> {
    /// A `#line` that gives the C after it the line of `span` in its file of SG, so that a
    /// debugger shows the program's own lines (choice 1944). The file is written by its number
    /// here and by its path at the end (see `place_lines`), so that no text of a path stands in
    /// the C that is searched for names while it is written.
    fn line_mark(&self, span: Span, out: &mut String) {
        if span.start == 0 && span.end == 0 {
            return;
        }
        let Some(file) = self.sources.files.iter().position(|file| span.start <= file.end) else { return };
        let start = self.sources.files[file].start;
        let line = self.newlines.partition_point(|&at| at < span.start) - self.newlines.partition_point(|&at| at < start) + 1;
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let _ = writeln!(out, "#line {line} @{file}");
    }

    /// Whether the program is built for this operating system: a program without one (whose
    /// statements are kept, `written_stmts`) runs on none.
    fn runs_on(&self, os: Os) -> bool {
        os.here() && self.written_stmts.is_none()
    }

    /// The name of the C constant that holds where `span` is in the source.
    fn loc(&mut self, span: Span) -> String {
        // In a function of the language's own module or a package, the place is where the
        // program called it.
        if self.at {
            return "sg_caller".to_string();
        }
        self.locs.push((self.sources.snippet(span), false));
        if let Some((_, hint)) = self.widened.iter().rev().find(|(spans, _)| spans.contains(&span)) {
            self.loc_hints.insert(self.locs.len() - 1, hint.clone());
        } else if let Some(hint) = self.hints.get(&(span.start, span.end)) {
            // Arithmetic on a distinct type: the hint casts to the base, which has the methods.
            self.loc_hints.insert(self.locs.len() - 1, hint.clone());
        }
        format!("sg_loc_{}", self.locs.len() - 1)
    }

    /// The place given to a function of the language's own module or a package that the program calls:
    /// a panic inside it is shown there, without a hint (see `sg_called`).
    fn called_loc(&mut self, span: Span) -> String {
        if self.at {
            return "sg_caller".to_string();
        }
        self.locs.push((self.sources.snippet(span), true));
        format!("sg_loc_{}", self.locs.len() - 1)
    }

    /// An index or an end of a range in a checked build written `a + c` (or `c + a`), with `c`
    /// a constant and the sum of a signed type: the sum, wrapping, and the name of what tells
    /// its overflow where the place is checked (see `sg_sum` in the prelude). A sum that
    /// overflowed is negative, so the check of the place cannot miss it; nothing else is
    /// computed between the two. `None` for every other index, which is computed as it is.
    fn index_sum(&mut self, end: &'a Expr) -> Res<Option<(String, String)>> {
        let Some(IndexSum { sum, widened, other, c, first, ty }) = self.sum_parts(end) else { return Ok(None) };
        let value = self.value(other)?;
        let literal = int_literal(c, ty);
        let (a, b) = if first { (&literal, &value) } else { (&value, &literal) };
        let mut wrapped = format!("sg_wadd_{}({a}, {b})", int_name(ty));
        if let Some(widened) = widened {
            wrapped = format!("(({}){wrapped})", self.ctype(widened, end.span)?);
        }
        let loc = self.loc(sum.span);
        // A sum of a narrower type names the wider one, as a widened sum does elsewhere.
        if let Some((_, hint)) = widened.and_then(|widened| crate::check::widened_arithmetic(&self.sources.text, widened, sum)) {
            self.loc_hints.insert(self.locs.len() - 1, hint);
        }
        self.sums.push(format!("{{ {c}LL, \"{}\", {}, {}, {loc} }}", ty.name(), ty.bits(), first as u8));
        Ok(Some((wrapped, format!("sg_sum_{}", self.sums.len() - 1))))
    }

    /// The parts of an index that `index_sum` writes as a wrapping sum, if it is one.
    fn sum_parts(&self, end: &'a Expr) -> Option<IndexSum<'a>> {
        // The table of sums holds constant places, and a function of the module has `sg_caller`.
        if !self.checked || self.at {
            return None;
        }
        let (sum, widened) = match &end.kind {
            ExprKind::Widen(ty, inner) => (&**inner, Some(ty)),
            _ => (end, None),
        };
        let ExprKind::Binary(BinOp::Add, left, right) = &sum.kind else { return None };
        let Ty::Int(ty) = sum.ty.strip_borrow() else { return None };
        let (other, c, first) = match (&left.kind, &right.kind) {
            (_, ExprKind::Int(c, _)) => (&**left, *c, false),
            (ExprKind::Int(c, _), _) => (&**right, *c, true),
            _ => return None,
        };
        (ty.signed() && c >= 0).then_some(IndexSum { sum, widened, other, c, first, ty: *ty })
    }

    /// An index as `index_sum` gives it where it can, and as it is otherwise.
    fn index_or_sum(&mut self, end: &'a Expr) -> Res<(String, Option<String>)> {
        Ok(match self.index_sum(end)? {
            Some((value, sum)) => (value, Some(sum)),
            None => (self.value(end)?, None),
        })
    }

    /// The ends of a range, the start first, and whether each may be a sum that the check of the
    /// range tells (`index_sum`). The start may be only where the end cannot stop the program or
    /// do anything else: computed between the two, the end would come before the overflow.
    /// An end that is such a sum is quiet too when what it adds to is: it wraps, and its overflow
    /// is told after that of the start.
    fn range_ends(&self, from: &'a Option<Box<Expr>>, to: &'a Option<Box<Expr>>) -> Vec<(&'a Expr, bool)> {
        let quiet = to.as_deref().is_none_or(|to| {
            let computed = self.sum_parts(to).map_or(to, |sum| sum.other);
            self.effect(computed) == Effect::Reads
        });
        from.as_deref().map(|from| (from, quiet)).into_iter().chain(to.as_deref().map(|to| (to, true))).collect()
    }

    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("sg_t{}", self.temps)
    }

    fn text(&self, span: Span) -> &'a str {
        &self.sources.text[span.start..span.end]
    }

    // ---- types ----

    /// A `CFunc` about to be called, tested not to be `null` first.
    fn live_c_func(&mut self, place: &str, name: &str, span: Span) -> String {
        let loc = self.loc(span);
        let text = c_string(&format!("`{name}` is called, and it is a `CFunc` that is `null`"));
        let give = if self.clean { "" } else { "sg_out_give(), " };
        format!("(({place}) ? (void)0 : sg_panic({text}, {loc}), {give}{place})")
    }

    /// Where the function of C named `name` is declared, if it is one.
    fn foreign_of(&self, name: &str) -> Option<&'a Foreign> {
        self.foreign.get(name).copied()
    }

    /// An `export` function as C calls it: a function of its name and of C's types that calls
    /// the function of SG. Declared before the C files, which may call it by its name.
    fn export_func(&mut self, func: &Func, prog: &Program, protos: &mut String, bodies: &mut String) -> Res<()> {
        let (params, ret) = &prog.exported[&func.name];
        let c_name = short_name(&func.name);
        let mut named = Vec::new();
        let mut passed = Vec::new();
        let mut checks = String::new();
        for (position, param) in params.iter().enumerate() {
            // A value of SG that C holds is an address C does not look into: `void*`, so that
            // a C file of the program may hold it under a type of its own. One C gives where
            // the function takes no `null` is checked.
            match param {
                // C's `const char*`, lent for the call through a `CString` of the wrapper.
                Ty::Read(inner) if **inner == Ty::CString => {
                    named.push(format!("const char* a{position}"));
                    passed.push(format!("&c{position}"));
                    if self.made.insert("null given".to_string()) {
                        self.null_given();
                    }
                    let loc = self.loc(func.name_span);
                    let _ = write!(checks, "if (!a{position}) sg_null_given({}, \"a `read CString`\", \"read CString\", false, {loc}); sg_cstring c{position} = (sg_cstring)a{position}; ", c_string(c_name));
                    self.ctype(inner, func.name_span)?;
                }
                Ty::Ptr(_) | Ty::Nullable(_) | Ty::Read(_) | Ty::Ref(_) => {
                    let constant = if matches!(param, Ty::Read(_)) { "const " } else { "" };
                    named.push(format!("{constant}void* a{position}"));
                    passed.push(format!("({})a{position}", self.ctype(param, func.name_span)?));
                    if !matches!(param, Ty::Nullable(_)) {
                        if self.made.insert("null given".to_string()) {
                            self.null_given();
                        }
                        let loc = self.loc(func.name_span);
                        let owned = matches!(param, Ty::Ptr(_));
                        let _ = write!(checks, "if (!a{position}) sg_null_given({}, {}, {}, {owned}, {loc}); ", c_string(c_name), c_string(&crate::diag::worded(&format!("a `{param}`"))), c_string(&param.to_string()));
                    }
                }
                _ => {
                    named.push(format!("{} a{position}", self.ctype(param, func.name_span)?));
                    passed.push(format!("a{position}"));
                }
            }
        }
        let list = if named.is_empty() { "void".to_string() } else { named.join(", ") };
        let gives = match ret {
            Ty::Ptr(_) | Ty::Nullable(_) => "void*".to_string(),
            other => self.ctype(other, func.ret.span)?,
        };
        let head = format!("{gives} {c_name}({list})");
        let call = format!("f_{}({})", cname(&func.name), passed.join(", "));
        // What SG printed comes before what C writes after the call (`sg_out_give`).
        let body = if *ret == Ty::Void { format!("{checks}{call}; sg_out_give();") } else { format!("{checks}{gives} sg_r = {call}; sg_out_give(); return sg_r;") };
        let _ = writeln!(protos, "SG_EXPORT {head};");
        let _ = writeln!(bodies, "{head} {{ {body} }}\n");
        Ok(())
    }

    /// Writes the panic of an `export` function that C gave `null` where it takes none. `takes`
    /// is the type with its article, as the interpreter writes it (`an `Item*``).
    fn null_given(&mut self) {
        let _ = writeln!(self.glue_protos, "SG_COLD static _Noreturn void sg_null_given(const char* func, const char* takes, const char* ty, bool owned, const char* loc);");
        let _ = writeln!(
            self.glue,
            "SG_COLD static _Noreturn void sg_null_given(const char* func, const char* takes, const char* ty, bool owned, const char* loc) {{\n    SG_PANIC_START();\n    \
             fprintf(stderr, \"panic: C gave `null` to `%s`, which takes %s\\n\", func, takes);\n    \
             if (!owned) sg_die(loc);\n    char hint[256];\n    \
             snprintf(hint, sizeof hint, \"a parameter C may give `null` is written `%s?`\", ty);\n    \
             sg_die_hint(loc, hint);\n}}"
        );
    }

    /// What a function of C is declared with, what its adapter takes, and what the adapter
    /// hands it: a `read CString` is the text it lends.
    /// The types of a C function's parameters as C declares them, as the adapter takes them, and
    /// what the adapter passes. A function of a C file sees its own structs, which C holds apart
    /// from those of SG even with the same fields: an address of one goes through `void*`, so
    /// that the file writes `const Pair*` (choice 2412).
    fn c_params(&mut self, params: &[Ty], span: Span, in_file: bool) -> Res<(Vec<String>, Vec<String>, Vec<String>)> {
        let mut c_types = Vec::new();
        let mut sg_types = Vec::new();
        let mut passed = Vec::new();
        for (position, param) in params.iter().enumerate() {
            let c_type = match param {
                Ty::Read(inner) if **inner == Ty::CString => "const char*".to_string(),
                Ty::Read(inner) => format!("{} const*", self.ctype(inner, span)?),
                _ => self.ctype(param, span)?,
            };
            sg_types.push(format!("{} a{position}", self.ctype(param, span)?));
            passed.push(match param {
                Ty::Read(inner) if **inner == Ty::CString => format!("(const char*)*a{position}"),
                _ if in_file && points_to_struct(param) => format!("(void*)a{position}"),
                _ => format!("a{position}"),
            });
            c_types.push(c_type);
        }
        Ok((c_types, sg_types, passed))
    }

    /// A function of C: its declaration under a name of the runtime (`sg_c_compress`), bound
    /// to the C name with a label, so that no header the runtime includes declares it
    /// differently; and an adapter that takes the arguments as the program gives them
    /// (`sg_x_compress`), where a `read CString` is the text it lends. Each is written once.
    ///
    /// A function of a C file is called by its name, from an adapter written after the file
    /// (`after_c`): it may be `static inline`, and is then inlined.
    fn foreign_func(&mut self, func: &Func, prog: &Program, protos: &mut String, after_c: &mut String) -> Res<()> {
        self.made.insert("ffi".to_string());
        let (params, ret) = &prog.foreign[&func.name];
        let c_name = short_name(&func.name);
        let in_file = func.foreign.as_ref().is_some_and(|foreign| foreign.path.is_some());
        let (mut c_types, sg_types, passed) = self.c_params(params, func.name_span, in_file)?;
        let ret_type = self.ctype(ret, func.name_span)?;
        // An address of a struct the C file gives back is one of its own struct, as above.
        let given = if in_file && points_to_struct(ret) { "return (void*)" } else { "return " };
        if func.variadic {
            c_types.push("...".to_string());
        }
        if !in_file && self.made.insert(format!("extern {c_name}")) {
            let list = if c_types.is_empty() { "void".to_string() } else { c_types.join(", ") };
            let _ = writeln!(protos, "extern {ret_type} sg_c_{c_name}({list}) SG_C({});", c_string(c_name));
        }
        let callee = if in_file { c_name.to_string() } else { format!("sg_c_{c_name}") };
        // One taking `...` has an adapter for each list of types it is called with.
        if func.variadic {
            let calls: Vec<(usize, Vec<Ty>)> = self.variadic.values().filter(|(name, _, _)| *name == func.name).map(|(_, number, params)| (*number, params.clone())).collect();
            for (number, params) in calls {
                let (_, sg_types, passed) = self.c_params(&params, func.name_span, in_file)?;
                let list = if sg_types.is_empty() { "void".to_string() } else { sg_types.join(", ") };
                let call = format!("{callee}({})", passed.join(", "));
                for (prefix, give) in ADAPTERS {
                    let body = if *ret == Ty::Void { format!("{give}{call};") } else { format!("{give}{given}{call};") };
                    let adapter = format!("static inline {ret_type} {prefix}{}_v{number}({list})", cname(&func.name));
                    match in_file {
                        true => {
                            let _ = writeln!(protos, "{adapter};");
                            let _ = writeln!(after_c, "{adapter} {{ {body} }}");
                        }
                        false => {
                            let _ = writeln!(protos, "{adapter} {{ {body} }}");
                        }
                    }
                }
            }
            return Ok(());
        }
        let list = if sg_types.is_empty() { "void".to_string() } else { sg_types.join(", ") };
        let call = format!("{callee}({})", passed.join(", "));
        // Its name is a `CFunc`: a function of the C file is reached after the file.
        if in_file && self.addressed.contains(&func.name) {
            let ctype = self.ctype(&Ty::CFunc(params.clone(), Box::new(ret.clone())), func.name_span)?;
            let getter = format!("static inline {ctype} sg_fa_{}(void)", cname(&func.name));
            let _ = writeln!(protos, "{getter};");
            let _ = writeln!(after_c, "{getter} {{ return ({ctype})(void (*)(void)){c_name}; }}");
        }
        // What the program printed goes into C's `stdout` before C can write there; where the
        // block holds nothing of this thread, the adapter `sg_xq_` does not look (choice 2406).
        for (prefix, give) in ADAPTERS {
            let body = if *ret == Ty::Void { format!("{give}{call};") } else { format!("{give}{given}{call};") };
            let adapter = format!("static inline {ret_type} {prefix}{}({list})", cname(&func.name));
            match in_file {
                true => {
                    let _ = writeln!(protos, "{adapter};");
                    let _ = writeln!(after_c, "{adapter} {{ {body} }}");
                }
                false => {
                    let _ = writeln!(protos, "{adapter} {{ {body} }}");
                }
            }
        }
        Ok(())
    }

    /// A variable of C: a function of the runtime's names that gives its address
    /// (`sg_cv_opterr()`). One of a library is declared under a name of the runtime bound to
    /// its C name; one of a C file is reached from after the file, by its name.
    fn foreign_var(&mut self, var: &CVarDecl, prog: &Program, protos: &mut String, after_c: &mut String) -> Res<()> {
        self.made.insert("ffi".to_string());
        let ty = &prog.cvar_types[&var.name];
        let held = self.ctype(ty, var.name_span)?;
        let c_name = short_name(&var.name);
        let getter = format!("static inline {held}* sg_cv_{}(void)", cname(&var.name));
        match var.foreign.path.is_some() {
            true => {
                let _ = writeln!(protos, "{getter};");
                let _ = writeln!(after_c, "{getter} {{ return ({held}*)(void*)&{c_name}; }}");
            }
            false => {
                if self.made.insert(format!("extern var {c_name}")) {
                    let _ = writeln!(protos, "extern {held} sg_cvd_{c_name} SG_C({});", c_string(c_name));
                }
                let _ = writeln!(protos, "{getter} {{ return &sg_cvd_{c_name}; }}");
            }
        }
        Ok(())
    }

    /// The C type of a value.
    fn ctype(&mut self, ty: &Ty, span: Span) -> Res<String> {
        let ty = flat(ty);
        Ok(match ty {
            Ty::Int(ty) => int_ctype(*ty).to_string(),
            Ty::Float(ty) => float_ctype(*ty).to_string(),
            Ty::Bool => "bool".to_string(),
            // In a debug build a `char` has a name of its own, which a debugger tells from a
            // `uint` (choice 2495).
            Ty::Char => if self.debug { "sg_char" } else { "uint32_t" }.to_string(),
            Ty::TextIter(TextIter::ReadLines) | Ty::Reader(_) | Ty::Writer => {
                self.made.insert("io".to_string());
                match ty {
                    Ty::Reader(_) => "sg_reader",
                    Ty::Writer => "sg_writer",
                    _ => "sg_read_lines",
                }
                .to_string()
            }
            Ty::TextIter(_) => "sg_iter".to_string(),
            // A listener and a connection are a socket of the system (see `NET_RUNTIME`).
            Ty::Listener(_) | Ty::Socket(_) => {
                self.made.insert("io".to_string());
                self.made.insert("net".to_string());
                match ty {
                    Ty::Listener(Net::Tcp) => "sg_listener",
                    Ty::Listener(Net::Unix) => "sg_unix_listener",
                    _ => "sg_socket",
                }
                .to_string()
            }
            // A source and its tokens point at one block (see `TASK_RUNTIME`).
            Ty::Source | Ty::Token => {
                self.made.insert("tasks".to_string());
                "sg_cancel*".to_string()
            }
            // A group of tasks is one block (see `TASK_RUNTIME`).
            Ty::Group => {
                self.made.insert("tasks".to_string());
                "sg_tgroup*".to_string()
            }
            // The ends of a channel point at one block (see `CHAN_RUNTIME`).
            Ty::Channel(_) | Ty::Sender(_) => {
                self.chan_names(ty);
                "sg_chan*".to_string()
            }
            Ty::Void => "void".to_string(),
            Ty::CString => {
                self.made.insert("ffi".to_string());
                "sg_cstring".to_string()
            }
            // A `Formatter` is the text being written.
            Ty::Str | Ty::Formatter => "sg_string".to_string(),
            Ty::Struct(name) => format!("S_{}", cname(name)),
            Ty::Enum(name) => format!("E_{}", cname(name)),
            // A value of an interface is one C type, lent or owned: where it lies and the
            // table of its type.
            Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) if matches!(**inner, Ty::Interface(_)) => {
                self.need(inner, span)?;
                if matches!(ty, Ty::Ptr(_)) {
                    self.need(ty, span)?;
                }
                format!("sg_{}", mangle(inner).expect("an interface has a C name"))
            }
            // A window is one C type whether it is read through or written through.
            Ty::Read(inner) | Ty::Ref(inner) if matches!(**inner, Ty::Slice(_)) => self.ctype(inner, span)?,
            Ty::Result(..) | Ty::List(_) | Ty::Func(..) | Ty::CFunc(..) | Ty::Map(..) | Ty::Set(_) | Ty::Entry(..) | Ty::Array(..) | Ty::Vector(..) | Ty::Slice(_) => {
                // An entry is known where its map is.
                if let Ty::Entry(key, value) = ty {
                    self.need(&Ty::Map(key.clone(), value.clone()), span)?;
                }
                let Some(name) = mangle(ty) else { return Err(not_yet(span, &format!("the type `{ty}`"))) };
                self.need(ty, span)?;
                format!("sg_{name}")
            }
            _ if is_text_view(ty) => "sg_str".to_string(),
            Ty::Read(inner) if is_option(inner) => {
                let Ty::Nullable(held) = &**inner else { unreachable!("an option is a `T?`") };
                match &**held {
                    Ty::Str => "sg_str".to_string(),
                    // A slice that may be missing is its window, of length -1 when missing (1774).
                    Ty::Slice(_) => self.ctype(held, span)?,
                    _ => format!("{}*", self.ctype(held, span)?),
                }
            }
            Ty::Read(inner) | Ty::Ref(inner) => format!("{}*", self.ctype(inner, span)?),
            // What a `locked` value holds is the value; its mutex is in front of it (`sg_mutex`).
            Ty::Locked(inner) => self.ctype(inner, span)?,
            // An atomic value is the value, reached only through the `__atomic` builtins.
            Ty::Atomic(inner) => self.ctype(inner, span)?,
            // A raw pointer is the pointer C has.
            Ty::Raw(inner) if **inner == Ty::Void => "void*".to_string(),
            Ty::Raw(inner) => format!("{}*", self.ctype(inner, span)?),
            // A task is a pointer to what its thread fills in (see `need`).
            Ty::Task(_) => {
                let Some(name) = mangle(ty) else { return Err(not_yet(span, &format!("the type `{ty}`"))) };
                self.need(ty, span)?;
                format!("sg_{name}*")
            }
            Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Weak(inner, _) | Ty::Nullable(inner) => {
                let Some(name) = mangle(ty) else { return Err(not_yet(span, &format!("the type `{ty}`"))) };
                self.need(ty, span)?;
                match ty {
                    // In a debug build a `shared` or a `weak` pointer has a name of its own,
                    // which a debugger tells from a plain pointer (choice 2495; see `need`).
                    Ty::Shared(..) | Ty::Weak(..) if self.debug => format!("sg_{name}"),
                    Ty::Ptr(_) | Ty::Shared(..) | Ty::Weak(..) => format!("{}*", self.ctype(inner, span)?),
                    _ if is_option(ty) => format!("sg_{name}"),
                    _ => self.ctype(inner, span)?,
                }
            }
            other => return Err(not_yet(span, &format!("the type `{other}`"))),
        })
    }

    /// A list of tasks, `name`: a list of pointers to the tasks and the group they tell when
    /// they end (see `sg_group`), made with the first task added. `sg_all_` takes every task
    /// once all have ended, in the order of the list, and gives what they gave (`whenAll`);
    /// `sg_any_` takes one that the group gave out of the list, and gives what it gave
    /// (`whenAny`). A list dropped with tasks in it (on a way out with an error) waits for them
    /// all, and drops what they gave.
    fn task_list(&mut self, name: &str, item: &Ty, span: Span) -> Res<()> {
        let Ty::Task(result) = item else { unreachable!("a list of tasks") };
        let held = self.ctype(item, span)?;
        let task = mangle(item).expect("a task has a C name");
        let list = format!("sg_{name}");
        let _ = writeln!(self.types, "typedef struct {{ {held}* ptr; int64_t len; int64_t cap; struct sg_group* group; }} {list};");
        let _ = writeln!(
            self.glue_protos,
            "static void sg_drop_from_{name}({list}* v, int64_t from);\nstatic inline void sg_drop_{name}({list}* v);\nstatic inline {list} sg_move_{name}({list}* v);"
        );
        let _ = writeln!(
            self.glue,
            "static void sg_drop_from_{name}({list}* v, int64_t from) {{ if (from < v->len) sg_cut_tasks((void* const*)v->ptr + from, v->len - from); if (v->group) sg_group_park_all(v->group, v->len, NULL); for (int64_t i = from; i < v->len; i++) sg_drop_{task}(&v->ptr[i]); sg_free_as(v->ptr, __typeof__(*v->ptr)); sg_group_free(v->group); v->group = NULL; }}"
        );
        let _ = writeln!(self.glue, "static inline void sg_drop_{name}({list}* v) {{ sg_drop_from_{name}(v, 0); }}");
        let _ = writeln!(self.glue, "static inline {list} sg_move_{name}({list}* v) {{ {list} out = *v; *v = ({list}){{ 0 }}; return out; }}");
        let _ = writeln!(
            self.glue,
            "static inline void sg_add_{name}({list}* v, {held} item) {{ if (__builtin_expect(v->len == v->cap, 0)) v->ptr = sg_grow(v->ptr, &v->cap, sizeof({held}), _Alignof({held})); v->ptr[v->len++] = item; sg_group_add(&v->group, &item->head); }}"
        );
        self.sigs.insert(format!("sg_add_{name}"), vec![item.clone()]);
        // What the tasks gave, as a list in the order of theirs.
        let (gives, keep, back) = match &**result {
            Ty::Void => ("void".to_string(), format!("sg_wait_{task}(v->ptr[i], NULL);"), String::new()),
            result => {
                let values = Ty::List(Box::new(result.clone()));
                let values_c = self.ctype(&values, span)?;
                let values_name = mangle(&values).expect("a list has a C name");
                (
                    values_c.clone(),
                    format!("sg_add_{values_name}(&out, sg_wait_{task}(v->ptr[i], NULL));"),
                    format!("{values_c} out = {{ 0 }}; if (v->len) out.ptr = sg_reserve(NULL, &out.cap, v->len, sizeof(*out.ptr), _Alignof(__typeof__(*out.ptr))); "),
                )
            }
        };
        let end = if gives == "void" { "" } else { " return out;" };
        // A task of the list that panicked: the list is dropped, and the panic goes on here.
        let panicked = match self.unwinds {
            true => format!("for (int64_t i = 0; i < v->len; i++) if (__builtin_expect(v->ptr[i]->head.panicked, 0)) {{ sg_drop_{name}(v); *v = ({list}){{ 0 }}; sg_repanic(); }} "),
            false => String::new(),
        };
        let _ = writeln!(
            self.glue,
            "static {gives} sg_all_{name}({list}* v) {{ {panicked}{back}for (int64_t i = 0; i < v->len; i++) {keep} sg_free_as(v->ptr, __typeof__(*v->ptr)); sg_group_free(v->group); *v = ({list}){{ 0 }};{end} }}"
        );
        let gives_one = if **result == Ty::Void { "void".to_string() } else { self.ctype(result, span)? };
        let ret = if **result == Ty::Void { "" } else { "return " };
        let _ = writeln!(
            self.glue,
            "static {gives_one} sg_any_{name}({list}* v, sg_task* t) {{ int64_t i = 0; while (&v->ptr[i]->head != t) i++; {held} one = v->ptr[i]; memmove(&v->ptr[i], &v->ptr[i + 1], (size_t)(v->len - i - 1) * sizeof({held})); v->len--; {ret}sg_wait_{task}(one, NULL); }}"
        );
        Ok(())
    }

    /// A `read T*?` (or `read shared T?`) with nothing in it: a pointer to a pointer that is
    /// `NULL`, one for each type, which nothing writes.
    fn lent_nothing(&mut self, option: &Ty, span: Span) -> Res<String> {
        let ctype = self.ctype(option, span)?;
        let name = format!("sg_nothing_{}", mangle(option).expect("a `T?` has a C type"));
        if self.made.insert(name.clone()) {
            let _ = writeln!(self.types, "static {ctype} const {name} = NULL;");
        }
        Ok(format!("(({ctype}*)&{name})"))
    }

    /// A `read T?` with nothing in it: a null pointer, or a window of length -1 for text and
    /// for a slice (1774).
    fn lent_none(&self, option: &Ty) -> String {
        match option {
            Ty::Nullable(inner) if **inner == Ty::Str => "SG_NO_STR".to_string(),
            Ty::Nullable(inner) if matches!(**inner, Ty::Slice(_)) => {
                format!("((sg_{}){{ NULL, -1 }})", mangle(inner).expect("a slice has a C type"))
            }
            _ => "NULL".to_string(),
        }
    }

    /// The C test that the `read T?` in `value` (a name) has something.
    fn lent_holds(&self, option: &Ty, value: &str) -> String {
        if is_view_option(option) { format!("({value}.len >= 0)") } else { format!("({value} != NULL)") }
    }

    /// A `read T?` made from a `T?` that is kept somewhere; `address`: a pointer to that `T?`.
    /// The test for the flag is made here, once, where it is lent.
    fn lend(&mut self, address: &str, option: &Ty, span: Span) -> Res<String> {
        let (ctype, temp) = (self.ctype(option, span)?, self.temp());
        let held = if self.lent_none(option) == "NULL" { format!("&{temp}->value") } else { format!("sg_view(&{temp}->value)") };
        Ok(format!("({{ {ctype}* {temp} = {address}; {temp}->has ? {held} : {}; }})", self.lent_none(option)))
    }

    /// The `T?` that a `read T?` stands for, as a value: a flag and a copy of the bytes that
    /// nobody drops. It is what a `T?` that can be copied gives (`int? n = limit`), and the
    /// way for the few places that read a `read T?` as a kept `T?`.
    fn unlent(&mut self, value: &str, option: &Ty, span: Span) -> Res<String> {
        let (ctype, lent, temp) = (self.ctype(option, span)?, self.ctype(&Ty::Read(Box::new(option.clone())), span)?, self.temp());
        let copy = if self.lent_none(option) == "NULL" { format!("*{temp}") } else { format!("{{ (uint8_t*){temp}.ptr, {temp}.len, 0 }}") };
        Ok(format!("({{ {lent} {temp} = {value}; {} ? (({ctype}){{ true, {copy} }}) : (({ctype}){{ false }}); }})", self.lent_holds(option, &temp)))
    }

    /// The same as a place, kept beside the statement.
    fn boxed(&mut self, value: &str, option: &Ty, span: Span) -> Res<String> {
        let (ctype, temp) = (self.ctype(option, span)?, self.temp());
        let made = self.unlent(value, option, span)?;
        self.pre.push(format!("{ctype} {temp};"));
        Ok(format!("(*({temp} = {made}, &{temp}))"))
    }

    /// Whether the struct a `T*` or a `shared T` (`owner`) points at is a link of a chain: it
    /// has one field of that same type, or of its `T?`, and that field is the last it drops. A
    /// chain is freed in a loop, link by link, so a long list does not need a deep stack (choice
    /// 2345 for `shared T`). Gives the name of the field, and what the loop does to each link `p`
    /// before it goes on to the next: its `dispose`, when it has one, and the drops of its other
    /// fields, in the order the drop of the struct has them (choice 2693: a link with a field it
    /// drops after the next link is dropped as any value that holds itself, see `deep`). The next
    /// link is read after that, since `dispose` may change it. In the drop that counts how deep
    /// it is (`deep`), a field whose type holds itself is dropped one call deeper.
    fn chain_link(&mut self, owner: &Ty, inner: &Ty, deep: bool) -> Res<Option<(String, String)>> {
        let Ty::Struct(of) = inner else { return Ok(None) };
        let decl: &'a StructDecl = self.structs[of.as_str()];
        let is_link = |field: &FieldDecl| self.written(&field.ty).is_ok_and(|field| field == *owner || field == Ty::Nullable(Box::new(owner.clone())));
        let mut links = decl.fields.iter().filter(|field| is_link(field));
        let (Some(link), None) = (links.next(), links.next()) else { return Ok(None) };
        let after = decl.fields.iter().skip_while(|field| field.name != link.name).skip(1);
        if after.into_iter().any(|field| self.written(&field.ty).is_ok_and(|ty| self.droppable(&ty))) {
            return Ok(None);
        }
        let mut rest = String::new();
        // As the drop of the struct does: a value moved out of the link has nothing to dispose of.
        if decl.disposable() && !self.left_out.contains(&format!("{}.dispose", decl.name)) {
            let _ = write!(rest, "if (!p->sg_gone) {{ p->sg_gone = 1; f_{}_dispose(p); }} ", cname(&decl.name));
        }
        for field in decl.fields.iter().filter(|field| field.name != link.name) {
            let field_ty = self.written(&field.ty)?;
            if self.droppable(&field_ty) {
                let place = format!("p->m_{}", field.name);
                let drop = if deep { self.drop_deeper(&field_ty, &place) } else { self.drop_of(&field_ty, &place) };
                let _ = write!(rest, "{drop} ");
            }
        }
        Ok(Some((link.name.clone(), rest)))
    }

    /// Writes, once, what a `T*` or a `T?` needs: its C type and the helpers that drop it,
    /// move it and, for a `T*`, allocate it.
    fn need(&mut self, ty: &Ty, span: Span) -> Res<()> {
        let Some(name) = mangle(ty) else { return Ok(()) };
        match ty {
            // A value of an interface: where it lies and the table of its type. The table type
            // is written once every body is (`interfaces_written`), since the methods it
            // holds take and give types that may not be laid out yet.
            Ty::Interface(full) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let _ = writeln!(self.types, "typedef struct sg_T_{name} sg_T_{name};\ntypedef struct {{ void* at; const sg_T_{name}* table; }} sg_{name};");
                // The drop of the value behind it goes through the list of deep values.
                self.made.insert("deep".to_string());
                self.dyns.push(full.clone());
                let decl: &'a InterfaceDecl = self.interfaces[full.as_str()];
                for under in &decl.under {
                    self.need(&Ty::Interface(under.clone()), span)?;
                }
            }
            // An `IShape*`: the two words, which own the value. Its drop runs the drop of the
            // type behind it, found in the table, and frees the block; the type may hold an
            // `IShape*` itself, so the drop counts how deep it is, as that of a type that holds
            // itself does (`deep`).
            Ty::Ptr(inner) if matches!(**inner, Ty::Interface(_)) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.need(inner, span)?;
                let fat = format!("sg_{}", mangle(inner).expect("an interface has a C name"));
                let free = "if (v->table->align > 16) sg_aligned_free(v->at); else free(v->at);";
                let _ = writeln!(self.glue_protos, "static inline {fat} sg_move_{name}({fat}* v);\nstatic inline void sg_drop_{name}({fat}* v);");
                self.deep_protos(&name, &fat, false, "static");
                let _ = writeln!(self.glue, "static inline {fat} sg_move_{name}({fat}* v) {{ {fat} out = *v; v->at = NULL; return out; }}");
                let _ = writeln!(
                    self.glue,
                    "static void sg_dropd_{name}({fat}* v, int d) {{\n    if (__builtin_expect(d >= SG_DEEP, 0)) {{ sg_deep_run(sg_step_{name}, v, 0); return; }}\n    if (v->at) {{ v->table->drop(v->at, d + 1); {free} }}\n}}"
                );
                let _ = writeln!(self.glue, "static inline void sg_drop_{name}({fat}* v) {{ sg_dropd_{name}(v, 0); }}");
                let _ = writeln!(self.glue, "static sg_deep_next sg_freed_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; (void)i; {fat}* v = p; {free} return SG_DEEP_DONE; }}");
                let _ = writeln!(
                    self.glue,
                    "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ (void)i; {fat}* v = p; if (!v->at) return SG_DEEP_DONE; sg_deep_push(s, sg_freed_{name}, v, 0); return (sg_deep_next){{ v->table->step, v->at }}; }}"
                );
            }
            Ty::Ptr(inner) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let target = self.ctype(inner, span)?;
                let drop_inner = match self.droppable(inner) {
                    true => format!("sg_drop_{}(p); ", mangle(inner).expect("it has a C type")),
                    false => String::new(),
                };
                let _ = writeln!(self.glue_protos, "static inline {target}* sg_new_{name}({target} value);");
                let _ = writeln!(self.glue_protos, "static inline {target}* sg_move_{name}({target}** v);");
                let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}({target}** v);");
                let _ = writeln!(
                    self.glue,
                    "static inline {target}* sg_new_{name}({target} value) {{\n    {target}* p = sg_alloc(sizeof({target}), _Alignof({target}));\n    if (!p) abort();\n    *p = value;\n    return p;\n}}"
                );
                let _ = writeln!(self.glue, "static inline {target}* sg_move_{name}({target}** v) {{ {target}* out = *v; *v = NULL; return out; }}");
                if self.deep(ty) {
                    let drop_inner = match self.droppable(inner) {
                        true => self.drop_deeper(inner, "(*p)"),
                        false => String::new(),
                    };
                    let body = match self.chain_link(ty, inner, true)? {
                        Some((link, rest)) => format!("{target}* p = *v;\n    while (p) {{ {rest}{target}* next = p->m_{link}; sg_free_as(p, {target}); p = next; }}"),
                        None => format!("{target}* p = *v;\n    if (p) {{ {drop_inner} sg_free_as(p, {target}); }}"),
                    };
                    self.deep_protos(&name, &format!("{target}*"), false, "static inline");
                    let _ = writeln!(
                        self.glue,
                        "static inline void sg_dropd_{name}({target}** v, int d) {{\n    if (__builtin_expect(d >= SG_DEEP, 0)) {{ sg_deep_run(sg_step_{name}, v, 0); return; }}\n    {body}\n}}"
                    );
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}({target}** v) {{ sg_dropd_{name}(v, 0); }}");
                    // In the list, the block is freed after what it holds.
                    let _ = writeln!(self.glue, "static sg_deep_next sg_freed_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; (void)i; sg_free_as(({target}*)p, {target}); return SG_DEEP_DONE; }}");
                    let inner_step = self.deep_step_of(inner, "(*t)");
                    let _ = writeln!(
                        self.glue,
                        "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ (void)i; {target}* t = *({target}**)p; if (!t) return SG_DEEP_DONE; sg_deep_push(s, sg_freed_{name}, t, 0); {inner_step} return SG_DEEP_DONE; }}"
                    );
                    return Ok(());
                }
                let _ = match self.chain_link(ty, inner, false)? {
                    Some((link, rest)) => writeln!(
                        self.glue,
                        "static inline void sg_drop_{name}({target}** v) {{\n    {target}* p = *v;\n    while (p) {{ {rest}{target}* next = p->m_{link}; sg_free_as(p, {target}); p = next; }}\n}}"
                    ),
                    None => writeln!(self.glue, "static inline void sg_drop_{name}({target}** v) {{ {target}* p = *v; if (p) {{ {drop_inner}sg_free_as(p, {target}); }} }}"),
                };
            }
            // A `shared T`: made with its counts in front (`sg_rc_new`), dropped by the last owner.
            // A `shared checked T` has the place of its borrows there too, a `shared locked T`
            // its mutex (`how`, see `SHARED_RUNTIME`).
            Ty::Shared(inner, checked) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.made.insert("shared".to_string());
                let (inner, checked) = held_how(inner, *checked, &mut self.made);
                let target = self.ctype(inner, span)?;
                if self.debug {
                    let _ = writeln!(self.types, "typedef {target}* sg_{name};");
                }
                // A value aligned beyond 16 bytes: its alignment goes with `how`.
                let checked = format!("({checked} | (_Alignof({target}) > 16 ? (int)_Alignof({target}) << 2 : 0))");
                let drop_inner = match self.droppable(inner) {
                    true => format!("sg_drop_{}(p); ", mangle(inner).expect("it has a C type")),
                    false => String::new(),
                };
                let kind = self.kind(inner, span)?;
                let _ = writeln!(self.glue_protos, "static inline {target}* sg_new_{name}({target} value, const char* made);");
                let _ = writeln!(self.glue_protos, "static inline {target}* sg_move_{name}({target}** v);");
                let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}({target}** v);");
                let _ = writeln!(
                    self.glue,
                    "static inline {target}* sg_new_{name}({target} value, const char* made) {{\n    {target}* p = sg_rc_new(sizeof({target}), {checked}, {kind}, made);\n    *p = value;\n    return p;\n}}"
                );
                let _ = writeln!(self.glue, "static inline {target}* sg_move_{name}({target}** v) {{ {target}* out = *v; *v = NULL; return out; }}");
                if self.deep(ty) {
                    let drop_inner = match self.droppable(inner) {
                        true => self.drop_deeper(inner, "(*p)"),
                        false => String::new(),
                    };
                    let body = match self.chain_link(ty, inner, true)? {
                        Some((link, rest)) => format!(
                            "{target}* p = *v;\n    while (p && sg_rc_last(p, {checked})) {{ {rest}{target}* next = p->m_{link}; sg_rc_unweak(p, {checked}); p = next; }}"
                        ),
                        None => format!("{target}* p = *v;\n    if (p && sg_rc_last(p, {checked})) {{ {drop_inner} sg_rc_unweak(p, {checked}); }}"),
                    };
                    self.deep_protos(&name, &format!("{target}*"), false, "static inline");
                    let _ = writeln!(
                        self.glue,
                        "static inline void sg_dropd_{name}({target}** v, int d) {{\n    if (__builtin_expect(d >= SG_DEEP, 0)) {{ sg_deep_run(sg_step_{name}, v, 0); return; }}\n    {body}\n}}"
                    );
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}({target}** v) {{ sg_dropd_{name}(v, 0); }}");
                    // In the list, the last owner lets go of the block after what it holds.
                    let _ = writeln!(self.glue, "static sg_deep_next sg_freed_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; (void)i; sg_rc_unweak(({target}*)p, {checked}); return SG_DEEP_DONE; }}");
                    let inner_step = self.deep_step_of(inner, "(*t)");
                    let _ = writeln!(
                        self.glue,
                        "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ (void)i; {target}* t = *({target}**)p; if (!t || !sg_rc_last(t, {checked})) return SG_DEEP_DONE; sg_deep_push(s, sg_freed_{name}, t, 0); {inner_step} return SG_DEEP_DONE; }}"
                    );
                    return Ok(());
                }
                let _ = match self.chain_link(ty, inner, false)? {
                    // The last owner of a link lets go of the next one too; the chain ends at a
                    // link someone else still owns.
                    Some((link, rest)) => writeln!(
                        self.glue,
                        "static inline void sg_drop_{name}({target}** v) {{\n    {target}* p = *v;\n    while (p && sg_rc_last(p, {checked})) {{ {rest}{target}* next = p->m_{link}; sg_rc_unweak(p, {checked}); p = next; }}\n}}"
                    ),
                    None => writeln!(self.glue, "static inline void sg_drop_{name}({target}** v) {{ {target}* p = *v; if (p && sg_rc_last(p, {checked})) {{ {drop_inner}sg_rc_unweak(p, {checked}); }} }}"),
                };
            }
            // A `weak T` keeps the block, not the value: the last looker frees it.
            Ty::Weak(inner, checked) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.made.insert("shared".to_string());
                let (inner, checked) = held_how(inner, *checked, &mut self.made);
                let target = self.ctype(inner, span)?;
                if self.debug {
                    let _ = writeln!(self.types, "typedef {target}* sg_{name};");
                }
                // A value aligned beyond 16 bytes: its alignment goes with `how`.
                let checked = format!("({checked} | (_Alignof({target}) > 16 ? (int)_Alignof({target}) << 2 : 0))");
                let _ = writeln!(self.glue_protos, "static inline {target}* sg_move_{name}({target}** v);");
                let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}({target}** v);");
                let _ = writeln!(self.glue, "static inline {target}* sg_move_{name}({target}** v) {{ {target}* out = *v; *v = NULL; return out; }}");
                let _ = writeln!(self.glue, "static inline void sg_drop_{name}({target}** v) {{ if (*v) sg_rc_unweak(*v, {checked}); }}");
            }
            Ty::Nullable(inner) if is_option(ty) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let value = self.ctype(inner, span)?;
                let _ = writeln!(self.types, "typedef struct {{ bool has; {value} value; }} sg_{name};");
                // Taking the value out leaves `null`.
                let _ = writeln!(self.glue_protos, "static inline sg_{name} sg_move_{name}(sg_{name}* v);");
                let _ = writeln!(self.glue, "static inline sg_{name} sg_move_{name}(sg_{name}* v) {{ sg_{name} out = *v; v->has = false; return out; }}");
                if self.deep(ty) {
                    let (drop, step) = (self.drop_deeper(inner, "v->value"), self.deep_step_of(inner, "v->value"));
                    self.deep_protos(&name, &format!("sg_{name}"), false, "SG_DEEP_PART");
                    let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}(sg_{name}* v);");
                    let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_{name}(sg_{name}* v, int d) {{ if (v->has) {drop} }}");
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}(sg_{name}* v) {{ sg_dropd_{name}(v, 0); }}");
                    let _ = writeln!(self.glue, "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; (void)i; sg_{name}* v = p; if (v->has) {{ {step} }} return SG_DEEP_DONE; }}");
                } else if self.droppable(inner) {
                    let inner = mangle(inner).expect("it has a C type");
                    let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}(sg_{name}* v);");
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}(sg_{name}* v) {{ if (v->has) sg_drop_{inner}(&v->value); }}");
                }
            }
            Ty::Nullable(inner) => self.need(inner, span)?,
            // A hash table: the entries one after the other, and the slots that find them.
            Ty::Map(key, _) | Ty::Set(key) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.made.insert("tables".to_string());
                let value = match ty {
                    Ty::Map(_, value) => Some((**value).clone()),
                    _ => None,
                };
                let key_c = self.ctype(key, span)?;
                let value_c = match &value {
                    Some(value) => self.ctype(value, span)?,
                    None => String::new(),
                };
                // The entry is only pointed at by the table, so a struct can hold a map of
                // its own kind; what the entry is made of is written after all the structs.
                let _ = writeln!(self.types, "typedef struct sg_E_{name} sg_E_{name};");
                let _ = writeln!(self.types, "typedef struct {{ sg_E_{name}* entries; uint8_t* ctrl; uint32_t* index; int64_t len; int64_t cap; int64_t mask; int64_t room; }} sg_{name};");
                let held = if value.is_some() { format!(" {value_c} m_value;") } else { String::new() };
                let _ = writeln!(self.late_types, "struct sg_E_{name} {{ {key_c} m_key;{held} }};");
                // How a key is given, hashed, compared and written.
                let (given, hash, equal, of, show) = match &**key {
                    Ty::Int(_) | Ty::Bool | Ty::Char => (
                        key_c.clone(),
                        "sg_hash_fixed((uint64_t)key)".to_string(),
                        "*held == key".to_string(),
                        "*held".to_string(),
                        match &**key {
                            Ty::Int(ty) => {
                                let (_, cast, put) = int_shown(*ty);
                                format!("{put}(out, ({cast})key);")
                            }
                            Ty::Char => "sg_put_quoted_char(out, key);".to_string(),
                            _ => "sg_puts(out, key ? \"true\" : \"false\");".to_string(),
                        },
                    ),
                    Ty::Str => (
                        "sg_str".to_string(),
                        "sg_hash_bytes(0, key.ptr, key.len)".to_string(),
                        "sg_eq(sg_view(held), key)".to_string(),
                        "sg_view(held)".to_string(),
                        "sg_put_quoted(out, key);".to_string(),
                    ),
                    // A list is given as a window onto the items, a slice of a buffer or all of a
                    // list (choice 1853); items that own nothing are compared as their bytes.
                    Ty::List(item) => {
                        let window = self.ctype(&Ty::Slice(item.clone()), span)?;
                        let equal = match &**item {
                            Ty::Int(_) | Ty::Bool | Ty::Char => {
                                "held->len == key.len && (key.len == 0 || memcmp(held->ptr, key.ptr, (size_t)key.len * sizeof *key.ptr) == 0)".to_string()
                            }
                            _ => format!(
                                "({{ bool same = held->len == key.len; for (int64_t i = 0; same && i < key.len; i++) same = {}; same; }})",
                                self.same_at(item, "held->ptr[i]", "key.ptr[i]", span)?
                            ),
                        };
                        (
                            window.clone(),
                            format!("{}(key, 0)", self.window_hasher(item, span)?),
                            equal,
                            format!("({window}){{ held->ptr, held->len }}"),
                            format!("{key_c} shown = {{ key.ptr, key.len, key.len }}; {}(out, &shown);", self.shower(key, span)?),
                        )
                    }
                    // An enum whose variants carry nothing is its tag (choice 1893).
                    Ty::Enum(_) if self.variants(key, span)?.is_some_and(|variants| variants.iter().all(|fields| fields.is_empty())) => (
                        format!("{key_c} const*"),
                        "sg_hash_fixed((uint64_t)key->tag)".to_string(),
                        format!("{}(held, key)", self.equaler(key, span)?),
                        "held".to_string(),
                        format!("{}(out, key);", self.shower(key, span)?),
                    ),
                    _ => (
                        format!("{key_c} const*"),
                        format!("{}(key, 0)", self.hasher(key, span)?),
                        format!("{}(held, key)", self.equaler(key, span)?),
                        "held".to_string(),
                        format!("{}(out, key);", self.shower(key, span)?),
                    ),
                };
                let mut code = String::new();
                let _ = writeln!(code, "static inline uint64_t sg_khash_{name}({given} key) {{ return {hash}; }}");
                let _ = writeln!(code, "static inline bool sg_keq_{name}({key_c} const* held, {given} key) {{ return {equal}; }}");
                let _ = writeln!(code, "static inline {given} sg_kof_{name}({key_c} const* held) {{ return {of}; }}");
                let _ = writeln!(code, "static void sg_kshow_{name}(sg_string* out, {given} key) {{ {show} }}");
                let drop_key = if self.droppable(key) { self.drop_of(key, "$") } else { String::new() };
                let drop_value = match &value {
                    Some(value) if self.droppable(value) => self.drop_of(value, "$.m_value"),
                    _ => String::new(),
                };
                let mut lines = table_lines(value.is_some());
                // A table whose keys or values hold the table: its entries are dropped one call
                // deeper, and past `SG_DEEP` by the list (`@DROPD`, choice 2692).
                let deep = self.deep(ty);
                let mut marks = vec![("@DROPE(", format!("{} {drop_value}", drop_key.replace('$', "$.m_key"))), ("@DROPK(", drop_key.clone())];
                if deep {
                    const PLAIN: &str = "static void sg_drop_from_@N(sg_@N* m, int64_t from) {\n    for (int64_t i = from; i < m->len; i++) { @DROPE(m->entries[i]) }";
                    const DEEP: &str = "static void sg_dropd_from_@N(sg_@N* m, int64_t from, int d) {\n    if (__builtin_expect(d >= SG_DEEP, 0)) { sg_deep_run(sg_step_@N, m, from); return; }\n    for (int64_t i = from; i < m->len; i++) { @DROPD(m->entries[i]) }";
                    const WHOLE: &str = "static inline void sg_drop_@N(sg_@N* m) {";
                    assert!(lines.contains(PLAIN) && lines.contains(WHOLE), "the template drops a table so");
                    lines = lines.replacen(PLAIN, DEEP, 1).replacen(
                        WHOLE,
                        &format!("static void sg_drop_from_@N(sg_@N* m, int64_t from) {{ sg_dropd_from_@N(m, from, 0); }}\nSG_DEEP_PART void sg_dropd_@N(sg_@N* m, int d) {{ sg_dropd_from_@N(m, 0, d); }}\n{WHOLE}"),
                        1,
                    );
                    let key_d = if self.droppable(key) { self.drop_deeper(key, "$.m_key") } else { String::new() };
                    let value_d = match &value {
                        Some(value) if self.droppable(value) => self.drop_deeper(value, "$.m_value"),
                        _ => String::new(),
                    };
                    marks.push(("@DROPD(", format!("{key_d} {value_d}")));
                }
                // `@DROPE(x)` frees an entry, `@DROPK(x)` a key.
                for (mark, drop) in marks {
                    while let Some(at) = lines.find(mark) {
                        let end = at + lines[at..].find(')').expect("the mark is closed");
                        let place = lines[at + mark.len()..end].to_string();
                        lines.replace_range(at..=end, &drop.replace('$', &place));
                    }
                }
                code.push_str(&lines.replace("@N", &name).replace("@K", &key_c).replace("@P", &given).replace("@W", &value_c));
                // What frees one entry: the `for` that was handed the map owns them one by one.
                if value.is_some() && (!drop_key.is_empty() || !drop_value.is_empty()) {
                    let _ = writeln!(self.glue_protos, "static inline void sg_drop_E_{name}(sg_E_{name}* v);");
                    let _ = writeln!(code, "static inline void sg_drop_E_{name}(sg_E_{name}* v) {{ {} {} }}", drop_key.replace('$', "v->m_key"), drop_value.replace('$', "(*v)"));
                }
                let _ = writeln!(
                    self.glue_protos,
                    "static void sg_drop_from_{name}(sg_{name}* m, int64_t from);\nstatic inline void sg_drop_{name}(sg_{name}* m);\nstatic inline sg_{name} sg_move_{name}(sg_{name}* m);"
                );
                if deep {
                    // The list goes on with a table at its next entry, and with an entry at its value.
                    self.deep_protos(&name, &format!("sg_{name}"), true, "static");
                    let mut parts = Vec::new();
                    if self.droppable(key) {
                        parts.push(self.step_part(key, "v->m_key"));
                    }
                    if let Some(value) = value.as_ref().filter(|value| self.droppable(value)) {
                        parts.push(self.step_part(value, "v->m_value"));
                    }
                    let _ = writeln!(
                        code,
                        "static sg_deep_next sg_stepe_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; sg_E_{name}* v = p; {} return SG_DEEP_DONE; }}",
                        staged(&format!("sg_stepe_{name}"), &parts)
                    );
                    let _ = writeln!(
                        code,
                        "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ sg_{name}* m = p; if (i < m->len) {{ sg_deep_push(s, sg_step_{name}, p, i + 1); return sg_stepe_{name}(s, &m->entries[i], 0); }} sg_free_as(m->entries, sg_E_{name}); free(m->ctrl); free(m->index); return SG_DEEP_DONE; }}"
                    );
                }
                self.glue.push_str(&code);
            }
            // A task: what its thread fills in, the thread first (`sg_task`) and then what the
            // function gives. Each `Task.run` makes a larger block that starts with it (see
            // `task_starter`). `wait` joins the thread, takes what it gave and frees the block; a
            // task let go on an exit with an error is waited for there, and what it gave dropped.
            Ty::Task(result) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.made.insert("tasks".to_string());
                let task = format!("sg_{name}");
                let _ = writeln!(self.types, "typedef struct {task} {task};");
                let (field, gives, take, drop_result) = match **result {
                    Ty::Void => (String::new(), "void".to_string(), String::new(), String::new()),
                    _ => {
                        let gives = self.ctype(result, span)?;
                        let drop_result = if self.droppable(result) { self.drop_of(result, "t->result") + " " } else { String::new() };
                        (format!(" {gives} result;"), gives.clone(), format!("{gives} v = t->result; "), drop_result)
                    }
                };
                let _ = writeln!(self.late_types, "struct {task} {{ sg_task head;{field} }};");
                let back = if take.is_empty() { "" } else { " return v;" };
                // A task that panicked gave nothing: whoever waits for it panics in turn (`SG_TOOK`).
                let (took, drop_result) = match self.unwinds {
                    true if drop_result.is_empty() => (" SG_TOOK(&t->head);", drop_result),
                    true => (" SG_TOOK(&t->head);", format!("if (!t->head.panicked) {{ {drop_result}}} ")),
                    false => ("", drop_result),
                };
                let _ = writeln!(self.glue_protos, "static inline {task}* sg_move_{name}({task}** v);\nstatic void sg_drop_{name}({task}** v);\nstatic inline {gives} sg_wait_{name}({task}* t, const char* loc);");
                let _ = writeln!(self.glue, "static inline {task}* sg_move_{name}({task}** v) {{ {task}* out = *v; *v = NULL; return out; }}");
                // Dropped only on a way out with an error: the task is let go first (1691).
                let _ = writeln!(self.glue, "static void sg_drop_{name}({task}** v) {{ {task}* t = *v; if (!t) return; *v = NULL; sg_task_cut(&t->head); sg_task_join(&t->head, NULL); {drop_result}sg_task_free(t); }}");
                let _ = writeln!(self.glue, "static inline {gives} sg_wait_{name}({task}* t, const char* loc) {{ sg_task_join(&t->head, loc);{took} {take}sg_task_free(t);{back} }}");
            }
            // A function value is the address of a function: one pointer. So is a pointer to a
            // function of C, whose types are C's.
            Ty::Func(params, ret) | Ty::CFunc(params, ret) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let mut takes = Vec::new();
                for param in params {
                    takes.push(self.ctype(param, span)?);
                }
                let takes = if takes.is_empty() { "void".to_string() } else { takes.join(", ") };
                let gives = self.ctype(ret, span)?;
                let _ = writeln!(self.types, "typedef {gives} (*sg_{name})({takes});");
            }
            // A list: where its items are, how many there are and how many there is room for.
            // An empty list has no block. Only a pointer to the items is kept, so a struct
            // can hold a list of its own kind.
            Ty::List(item) if matches!(**item, Ty::Task(_)) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                self.task_list(&name, item, span)?;
            }
            Ty::List(item) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let held = self.ctype(item, span)?;
                let list = format!("sg_{name}");
                let _ = writeln!(self.types, "typedef struct {{ {held}* ptr; int64_t len; int64_t cap; }} {list};");
                let drop_item = if self.droppable(item) { self.drop_of(item, "v->ptr[i]") } else { String::new() };
                let drop_items = |from: &str| match drop_item.is_empty() {
                    false => format!("for (int64_t i = {from}; i < v->len; i++) {drop_item} "),
                    true => String::new(),
                };
                let _ = writeln!(
                    self.glue_protos,
                    "static void sg_drop_from_{name}({list}* v, int64_t from);\nstatic inline void sg_drop_{name}({list}* v);\nstatic inline {list} sg_move_{name}({list}* v);"
                );
                if self.deep(ty) {
                    // Items that hold the list: each one call deeper, and past `SG_DEEP` by the list
                    // on the heap, which goes on with the list at its next item (choice 2692).
                    self.deep_protos(&name, &list, true, "static");
                    let (drop, step) = (self.drop_deeper(item, "v->ptr[i]"), self.deep_step_of(item, "v->ptr[i]"));
                    let _ = writeln!(
                        self.glue,
                        "static void sg_dropd_from_{name}({list}* v, int64_t from, int d) {{\n    if (__builtin_expect(d >= SG_DEEP, 0)) {{ sg_deep_run(sg_step_{name}, v, from); return; }}\n    for (int64_t i = from; i < v->len; i++) {drop}\n    sg_free_as(v->ptr, __typeof__(*v->ptr));\n}}"
                    );
                    let _ = writeln!(self.glue, "static void sg_drop_from_{name}({list}* v, int64_t from) {{ sg_dropd_from_{name}(v, from, 0); }}");
                    let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_{name}({list}* v, int d) {{ sg_dropd_from_{name}(v, 0, d); }}");
                    let _ = writeln!(
                        self.glue,
                        "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ {list}* v = p; if (i < v->len) {{ sg_deep_push(s, sg_step_{name}, p, i + 1); {step} }} else sg_free_as(v->ptr, __typeof__(*v->ptr)); return SG_DEEP_DONE; }}"
                    );
                } else {
                    // What a `for` that was handed the list leaves behind: the items from `from` on.
                    let _ = writeln!(self.glue, "static void sg_drop_from_{name}({list}* v, int64_t from) {{ {}sg_free_as(v->ptr, __typeof__(*v->ptr)); }}", match drop_item.is_empty() {
                        // Items that own nothing: there is nothing to drop from `from` on.
                        true => "(void)from; ".to_string(),
                        false => drop_items("from"),
                    });
                }
                let _ = writeln!(self.glue, "static inline void sg_drop_{name}({list}* v) {{ sg_drop_from_{name}(v, 0); }}");
                let _ = writeln!(self.glue, "static inline {list} sg_move_{name}({list}* v) {{ {list} out = *v; *v = ({list}){{ 0 }}; return out; }}");
                let _ = writeln!(
                    self.glue,
                    "static inline void sg_add_{name}({list}* v, {held} item) {{ if (__builtin_expect(v->len == v->cap, 0)) v->ptr = sg_grow(v->ptr, &v->cap, sizeof({held}), _Alignof({held})); v->ptr[v->len++] = item; }}"
                );
                // An item, as the place it is in. The index is checked in every build.
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_at_{name}(const {list}* v, int64_t at, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t)v->len, 0)) sg_item_fail(at, v->len, loc); return &v->ptr[at]; }}"
                );
                // The same where the index is `a + c` (see `sg_sum`).
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_ats_{name}(const {list}* v, int64_t at, const sg_sum* sum, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t)v->len, 0)) sg_item_sum_fail(at, v->len, sum, loc); return &v->ptr[at]; }}"
                );
                let _ = writeln!(
                    self.glue,
                    "static inline void sg_reverse_{name}({list}* v) {{ for (int64_t i = 0, j = v->len - 1; i < j; i++, j--) {{ {held} item = v->ptr[i]; v->ptr[i] = v->ptr[j]; v->ptr[j] = item; }} }}"
                );
                let _ = writeln!(self.glue, "static inline void sg_clear_{name}({list}* v) {{ {}v->len = 0; }}", drop_items("0"));
                self.sigs.insert(format!("sg_add_{name}"), vec![(**item).clone()]);
            }
            // A vector of C, aligned to its size, with no operations (2415): made from the
            // array of its items and turned back into one, each a copy the C compiler takes away.
            Ty::Vector(item, length) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let held = self.ctype(item, span)?;
                let array = self.ctype(&Ty::Array(item.clone(), *length), span)?;
                let vector = format!("sg_{name}");
                let bytes = vector_bytes(item, *length);
                // Aligned to its size on every machine: C aligns a vector of 32 or 64 bytes to 16 on Arm.
                let _ = writeln!(self.types, "typedef {held} {vector} __attribute__((vector_size({bytes}), aligned({bytes})));");
                let _ = writeln!(self.glue, "static inline {vector} sg_to_{name}({array} a) {{ {vector} v; __builtin_memcpy(&v, a.items, {bytes}); return v; }}");
                let _ = writeln!(self.glue, "static inline {array} sg_from_{name}({vector} v) {{ {array} a; __builtin_memcpy(a.items, &v, {bytes}); return a; }}");
                self.vectors.get_or_insert(span);
            }
            // An array: its items, where the value is. C does not hand a bare array to a
            // function or give one back, so it is the one member of a struct.
            Ty::Array(item, length) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let held = self.ctype(item, span)?;
                let array = format!("sg_{name}");
                let _ = writeln!(self.types, "typedef struct {{ {held} items[{length}]; }} {array};");
                // An item, as the place it is in. The index is checked in every build; where
                // it is a constant, the C compiler sees that the check never fails.
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_at_{name}({array}* v, int64_t at, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t){length}, 0)) sg_item_fail(at, {length}, loc); return &v->items[at]; }}"
                );
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_ats_{name}({array}* v, int64_t at, const sg_sum* sum, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t){length}, 0)) sg_item_sum_fail(at, {length}, sum, loc); return &v->items[at]; }}"
                );
                if self.droppable(item) {
                    let (drop, forget) = (self.drop_of(item, "v->items[i]"), self.move_of(item, "v->items[i]"));
                    let _ = writeln!(
                        self.glue_protos,
                        "static void sg_drop_from_{name}({array}* v, int64_t from);\nstatic inline void sg_drop_{name}({array}* v);\nstatic inline {array} sg_move_{name}({array}* v);"
                    );
                    if self.deep(ty) {
                        self.deep_protos(&name, &array, true, "SG_DEEP_PART");
                        let (drop, step) = (self.drop_deeper(item, "v->items[i]"), self.deep_step_of(item, "v->items[i]"));
                        let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_from_{name}({array}* v, int64_t from, int d) {{ for (int64_t i = from; i < {length}; i++) {drop} }}");
                        let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_{name}({array}* v, int d) {{ sg_dropd_from_{name}(v, 0, d); }}");
                        let _ = writeln!(self.glue, "static void sg_drop_from_{name}({array}* v, int64_t from) {{ sg_dropd_from_{name}(v, from, 0); }}");
                        let _ = writeln!(
                            self.glue,
                            "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ {array}* v = p; if (i < {length}) {{ sg_deep_push(s, sg_step_{name}, p, i + 1); {step} }} return SG_DEEP_DONE; }}"
                        );
                    } else {
                        // What a `for` that was handed the array leaves behind: the items from `from` on.
                        let _ = writeln!(self.glue, "static void sg_drop_from_{name}({array}* v, int64_t from) {{ for (int64_t i = from; i < {length}; i++) {drop} }}");
                    }
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}({array}* v) {{ sg_drop_from_{name}(v, 0); }}");
                    let _ = writeln!(self.glue, "static inline {array} sg_move_{name}({array}* v) {{ {array} out = *v; for (int64_t i = 0; i < {length}; i++) (void){forget}; return out; }}");
                }
            }
            // A window onto items that something else holds: where they are and how many.
            Ty::Slice(item) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let held = self.ctype(item, span)?;
                let window = format!("sg_{name}");
                let _ = writeln!(self.types, "typedef struct {{ {held}* ptr; int64_t len; }} {window};");
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_at_{name}({window} v, int64_t at, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t)v.len, 0)) sg_item_fail(at, v.len, loc); return &v.ptr[at]; }}"
                );
                // A part of the window. An empty list has no block, and nothing is added to
                // a pointer that points nowhere.
                let _ = writeln!(
                    self.glue,
                    "static inline {window} sg_cut_{name}({window} v, int64_t from, int64_t to, const char* loc) {{ if (__builtin_expect(from < 0 || to > v.len || from > to, 0)) sg_span_fail(from, to, v.len, loc); return ({window}){{ from ? v.ptr + from : v.ptr, to - from }}; }}"
                );
                let _ = writeln!(self.glue, "static inline {window} sg_after_{name}({window} v, int64_t from, const char* loc) {{ return sg_cut_{name}(v, from, v.len, loc); }}");
                let _ = writeln!(self.glue, "static inline {window} sg_before_{name}({window} v, int64_t to, const char* loc) {{ return sg_cut_{name}(v, 0, to, loc); }}");
                // The same where an index or an end is `a + c` (see `sg_sum`).
                let _ = writeln!(
                    self.glue,
                    "static inline {held}* sg_ats_{name}({window} v, int64_t at, const sg_sum* sum, const char* loc) {{ if (__builtin_expect((uint64_t)at >= (uint64_t)v.len, 0)) sg_item_sum_fail(at, v.len, sum, loc); return &v.ptr[at]; }}"
                );
                let _ = writeln!(
                    self.glue,
                    "static inline {window} sg_cuts_{name}({window} v, int64_t from, int64_t to, const sg_sum* sf, const sg_sum* st, const char* loc) {{ if (__builtin_expect(from < 0 || to > v.len || from > to, 0)) sg_span_sum_fail(from, to, v.len, sf, st, loc); return ({window}){{ from ? v.ptr + from : v.ptr, to - from }}; }}"
                );
                let _ = writeln!(self.glue, "static inline {window} sg_afters_{name}({window} v, int64_t from, const sg_sum* sf, const char* loc) {{ return sg_cuts_{name}(v, from, v.len, sf, NULL, loc); }}");
                let _ = writeln!(self.glue, "static inline {window} sg_befores_{name}({window} v, int64_t to, const sg_sum* st, const char* loc) {{ return sg_cuts_{name}(v, 0, to, NULL, st, loc); }}");
            }
            // The same shape as an enum with the variants `Ok(T value)` and `Error(E cause)`,
            // so `match` and `is` read both in one way.
            Ty::Result(ok, error) => {
                if !self.made.insert(name.clone()) {
                    return Ok(());
                }
                let (mut members, mut drops) = (String::new(), Vec::new());
                let (mut deep_drops, mut steps) = (Vec::new(), Vec::new());
                for (index, (field, held)) in [("value", ok), ("cause", error)].into_iter().enumerate() {
                    if **held == Ty::Void {
                        continue;
                    }
                    let _ = write!(members, "struct {{ {} m_{field}; }} v{index}; ", self.ctype(held, span)?);
                    if self.droppable(held) {
                        let place = format!("v->u.v{index}.m_{field}");
                        drops.push(format!("if (v->tag == {index}) {{ {} }}", self.drop_of(held, &place)));
                        deep_drops.push(format!("if (v->tag == {index}) {{ {} }}", self.drop_deeper(held, &place)));
                        steps.push(format!("if (v->tag == {index}) {{ {} }}", self.deep_step_of(held, &place)));
                    }
                }
                let tag = if self.debug { "sg_result_tag" } else { "uint8_t" };
                let _ = writeln!(self.types, "typedef struct {{ {tag} tag; union {{ {members}}} u; }} sg_{name};");
                if self.deep(ty) {
                    self.deep_protos(&name, &format!("sg_{name}"), false, "SG_DEEP_PART");
                    let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_{name}(sg_{name}* v, int d) {{ {} }}", deep_drops.join(" else "));
                    let _ = writeln!(self.glue, "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; (void)i; sg_{name}* v = p; {} return SG_DEEP_DONE; }}", steps.join(" else "));
                    drops = vec!["sg_dropd_{name}(v, 0);".replace("{name}", &name)];
                }
                if !drops.is_empty() {
                    let _ = writeln!(self.glue_protos, "static inline void sg_drop_{name}(sg_{name}* v);\nstatic inline sg_{name} sg_move_{name}(sg_{name}* v);");
                    let _ = writeln!(self.glue, "static inline void sg_drop_{name}(sg_{name}* v) {{ {} }}", drops.join(" else "));
                    let _ = writeln!(self.glue, "static inline sg_{name} sg_move_{name}(sg_{name}* v) {{ sg_{name} out = *v; v->tag = {MOVED_TAG}; return out; }}");
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The full name of the type written as `name` in the file at `at`: with its module in
    /// front it is the full name already; otherwise a type of the file's own module, then one
    /// of a module the file names with `use`. The checker has seen that there is exactly one.
    /// What the leak report says of a `shared` value of this type (see `sg_kind`): the name of
    /// the constant, or `NULL` in a release build, which keeps no list.
    fn kind(&mut self, ty: &Ty, span: Span) -> Res<String> {
        if !self.checked {
            return Ok("NULL".to_string());
        }
        let name = format!("sg_kind_{}", mangle(ty).expect("a shared value has a C type"));
        if !self.made.insert(name.clone()) {
            return Ok(format!("&{name}"));
        }
        let shown = match ty {
            Ty::Struct(owner) | Ty::Enum(owner) => short_name(owner).to_string(),
            Ty::Int(ty) => ty.name().to_string(),
            Ty::Str => "string".to_string(),
            Ty::List(_) => "List".to_string(),
            Ty::Map(..) => "HashMap".to_string(),
            Ty::Set(_) => "HashSet".to_string(),
            _ => "value".to_string(),
        };
        // A struct: the first of its fields that owns a `shared` value, the name of that field
        // and the hint, which writes the field's type with `weak` (and its aliases spelled out).
        // The fields that hold one value come first, those that hold many (a collection) after
        // them; `singles` counts the first (choice 1401).
        let mut through = ("NULL".to_string(), "NULL".to_string(), "NULL".to_string(), 0);
        if let Ty::Struct(owner) = ty {
            let decl: &'a StructDecl = self.structs[owner.as_str()];
            let (mut tests, mut fields, mut hints) = (String::new(), Vec::new(), Vec::new());
            let mut ordered = Vec::new();
            for field in &decl.fields {
                let field_ty = self.written(&field.ty)?;
                ordered.push((holds_many(&field_ty), field, field_ty));
            }
            ordered.sort_by_key(|(many, _, _)| *many);
            let mut singles = 0;
            for (many, field, field_ty) in ordered {
                let Some(holds) = self.holds(&field_ty, span)? else { continue };
                if !many {
                    singles += 1;
                }
                let _ = write!(tests, " if ({holds}(&v->m_{})) return {};", field.name, fields.len());
                fields.push(c_string(&format!("{}.{}", short_name(owner), field.name)));
                let mut text = self.text(field.ty.span).to_string();
                for (alias, decl) in &self.aliases {
                    text = crate::interp::replace_word(&text, short_name(alias), self.text(decl.ty.span));
                }
                hints.push(c_string(&match text.contains("shared ") {
                    true => format!("the side that does not own is `weak`: `{}`", text.replace("shared ", "weak ")),
                    false => "the side that does not own is `weak`".to_string(),
                }));
            }
            if !fields.is_empty() {
                let base = mangle(ty).expect("it has a C type");
                let ctype = self.ctype(ty, span)?;
                let _ = writeln!(self.glue_protos, "static int sg_through_{base}(const void* value);");
                let _ = writeln!(self.glue, "static int sg_through_{base}(const void* value) {{ const {ctype}* v = value;{tests} return -1; }}");
                let _ = writeln!(self.glue, "static const char* const sg_fields_{base}[] = {{ {} }};", fields.join(", "));
                let _ = writeln!(self.glue, "static const char* const sg_hints_{base}[] = {{ {} }};", hints.join(", "));
                through = (format!("sg_through_{base}"), format!("sg_fields_{base}"), format!("sg_hints_{base}"), singles);
            }
        }
        let _ = writeln!(self.glue_protos, "static const sg_kind {name};");
        let _ = writeln!(self.glue, "static const sg_kind {name} = {{ {}, {}, {}, {}, {} }};", c_string(&shown), through.0, through.1, through.2, through.3);
        Ok(format!("&{name}"))
    }

    /// Whether a value of this type can own a `shared` value somewhere inside it; `seen`: the
    /// structs and enums on the way, so that a type that holds itself is looked at once.
    fn may_hold(&self, ty: &Ty, seen: &mut Vec<String>) -> bool {
        match ty {
            Ty::Shared(..) => true,
            Ty::Ptr(inner) | Ty::Nullable(inner) | Ty::Array(inner, _) | Ty::List(inner) => self.may_hold(inner, seen),
            Ty::Map(_, value) => self.may_hold(value, seen),
            Ty::Result(ok, error) => self.may_hold(ok, seen) || self.may_hold(error, seen),
            Ty::Struct(name) | Ty::Enum(name) => {
                if seen.contains(name) {
                    return false;
                }
                seen.push(name.clone());
                let fields: Vec<&FieldDecl> = match self.structs.get(name.as_str()) {
                    Some(decl) => decl.fields.iter().collect(),
                    None => self.enums[name.as_str()].variants.iter().flat_map(|variant| &variant.fields).collect(),
                };
                fields.iter().any(|field| self.written(&field.ty).is_ok_and(|field| self.may_hold(&field, seen)))
            }
            _ => false,
        }
    }

    /// The helper that tells whether a value of this type owns a `shared` value somewhere
    /// inside it, for the leak report; `None` if it never can.
    fn holds(&mut self, ty: &Ty, span: Span) -> Res<Option<String>> {
        if !self.may_hold(ty, &mut Vec::new()) {
            return Ok(None);
        }
        // A `T*?` and a `shared T?` are the `T*` and the `shared T`, `NULL` for `null`.
        if let Ty::Nullable(inner) = ty {
            if !is_option(ty) {
                return self.holds(inner, span);
            }
        }
        let name = format!("sg_holds_{}", mangle(ty).expect("it has a C type"));
        if !self.made.insert(name.clone()) {
            return Ok(Some(name));
        }
        let ctype = self.ctype(ty, span)?;
        let _ = writeln!(self.glue_protos, "static bool {name}({ctype} const* v);");
        let body = match ty {
            Ty::Shared(..) => "return *v != NULL;".to_string(),
            Ty::Ptr(inner) => format!("return *v != NULL && {}(*v);", self.holds(inner, span)?.expect("it may hold one")),
            Ty::Nullable(inner) => format!("return v->has && {}(&v->value);", self.holds(inner, span)?.expect("it may hold one")),
            Ty::List(item) => format!("for (int64_t i = 0; i < v->len; i++) if ({}(&v->ptr[i])) return true; return false;", self.holds(item, span)?.expect("it may hold one")),
            Ty::Array(item, length) => format!("for (int64_t i = 0; i < {length}; i++) if ({}(&v->items[i])) return true; return false;", self.holds(item, span)?.expect("it may hold one")),
            Ty::Map(_, value) => {
                let _ = self.ctype(ty, span)?;
                format!("for (int64_t i = 0; i < v->len; i++) if ({}(&v->entries[i].m_value)) return true; return false;", self.holds(value, span)?.expect("it may hold one"))
            }
            Ty::Struct(owner) => {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                let mut tests = String::new();
                for field in &decl.fields {
                    let field_ty = self.written(&field.ty)?;
                    if let Some(holds) = self.holds(&field_ty, span)? {
                        let _ = write!(tests, "if ({holds}(&v->m_{})) return true; ", field.name);
                    }
                }
                format!("{tests}return false;")
            }
            Ty::Enum(_) | Ty::Result(..) => {
                let variants = self.variants(ty, span)?.expect("an enum or a `Result`");
                let mut cases = String::new();
                for (index, fields) in variants.iter().enumerate() {
                    let mut tests = String::new();
                    for (field, field_ty, _) in fields {
                        if let Some(holds) = self.holds(field_ty, span)? {
                            let _ = write!(tests, "if ({holds}(&v->u.v{index}.m_{field})) return true; ");
                        }
                    }
                    if !tests.is_empty() {
                        let _ = write!(cases, "case {index}: {tests}break; ");
                    }
                }
                format!("switch (v->tag) {{ {cases}default: break; }} return false;")
            }
            _ => "return false;".to_string(),
        };
        let _ = writeln!(self.glue, "static bool {name}({ctype} const* v) {{ {body} }}");
        Ok(Some(name))
    }

    fn full(&self, name: &str, at: Span) -> Option<String> {
        let known = |full: &str| self.structs.contains_key(full) || self.enums.contains_key(full) || self.aliases.contains_key(full) || self.interfaces.contains_key(full);
        let file = self.files.iter().find(|file| at.start <= file.end)?;
        let own = if file.module.is_empty() || name.contains('.') { name.to_string() } else { format!("{}.{name}", file.module) };
        if known(&own) {
            return Some(own);
        }
        // The built-in `TextError`, `NumberError`, `IoError` and `Cancelled` are seen from every
        // module with nothing written.
        if name == "TextError" || name == "NumberError" || name == "IoError" || name == "Cancelled" {
            return Some(format!("{}.{name}", crate::source::STD_MODULE));
        }
        // So are the types of the language's own module.
        if crate::source::std_types().any(|std| std == name) {
            let full = format!("{}.{name}", crate::source::STD_MODULE);
            if known(&full) {
                return Some(full);
            }
        }
        let public = |full: &str| {
            let alias = || self.aliases.get(full).map(|decl| decl.public).or_else(|| self.interfaces.get(full).map(|decl| decl.public));
            self.structs.get(full).map(|decl| decl.public).or_else(|| self.enums.get(full).map(|decl| decl.public)).or_else(alias) == Some(true)
        };
        file.uses.iter().map(|(used, _)| format!("{used}.{name}")).find(|full| public(full))
    }

    /// A type as it is written in a signature or a field.
    fn written(&self, ty: &TypeExpr) -> Res<Ty> {
        // `std.StreamReader` is the language's type; `StreamReader` is the program's where it has
        // one of that name, as the checker found (choices 2250, 2251).
        let language;
        let mut own = false;
        let ty = match ty.name.strip_prefix("std.") {
            Some(rest) if crate::check::is_builtin_name(rest) && !crate::check::ERROR_TYPES.contains(&rest) => {
                language = TypeExpr { name: rest.to_string(), ..ty.clone() };
                &language
            }
            None if crate::check::is_builtin_name(&ty.name) && !crate::check::is_reserved_type(&ty.name) => {
                own = self.full(&ty.name, ty.span).is_some_and(|full| module_of(&full) != crate::source::STD_MODULE);
                ty
            }
            _ => ty,
        };
        let unknown = || not_yet(ty.span, &format!("the type `{}`", self.text(ty.span)));
        // A field of a struct made of a tuple, and a tuple written in the program: the struct.
        if let Some(field) = crate::tuples::field(&ty.name, self.tuple_structs) {
            return Ok(field.clone());
        }
        // A type parameter in a copy of a generic function: the type in its place.
        let placed = type_arg(&ty.name).and_then(|place| self.type_args.get(place));
        // A generic struct or union written with its types: the copy of it the checker made
        // for them.
        let made = match ty.args.is_empty() {
            true => None,
            false => self.instances.get(&(ty.span.start, ty.span.end, crate::ast::first_type_arg(ty))),
        };
        let mut found = match (Ty::from_name(&ty.name).filter(|_| !own), ty.args.as_slice()) {
            (_, _) if placed.is_some() => placed.expect("tested").clone(),
            (_, _) if made.is_some() => {
                let made = made.expect("tested");
                match self.enums.contains_key(made.as_str()) {
                    true => Ty::Enum(made.clone()),
                    false => Ty::Struct(made.clone()),
                }
            }
            (None, items) if is_tuple(&ty.name) => {
                let items = items.iter().map(|item| self.written(item)).collect::<Res<Vec<Ty>>>()?;
                crate::tuples::named(&items, self.tuple_structs).ok_or_else(unknown)?
            }
            (None, [ok, error]) if ty.name == "Result" => Ty::Result(Box::new(self.written(ok)?), Box::new(self.written(error)?)),
            (None, [item]) if ty.name == "List" => Ty::List(Box::new(self.written(item)?)),
            (None, [result]) if ty.name == "Task" => Ty::Task(Box::new(self.written(result)?)),
            (None, [item]) if ty.name == "HashSet" => Ty::Set(Box::new(self.written(item)?)),
            (None, [item]) if ty.name == "Channel" => Ty::Channel(Box::new(self.written(item)?)),
            (None, [item]) if ty.name == "Sender" => Ty::Sender(Box::new(self.written(item)?)),
            (None, [key, value]) if ty.name == "HashMap" => Ty::Map(Box::new(self.written(key)?), Box::new(self.written(value)?)),
            (None, [params @ .., ret]) if ty.name == "Func" || ty.name == "CFunc" => {
                let params = params.iter().map(|param| self.written(param)).collect::<Res<Vec<Ty>>>()?;
                match ty.name.as_str() {
                    "Func" => Ty::Func(params, Box::new(self.written(ret)?)),
                    _ => Ty::CFunc(params, Box::new(self.written(ret)?)),
                }
            }
            (Some(base @ (Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Void | Ty::Str | Ty::Formatter | Ty::Reader(_) | Ty::Writer | Ty::Source | Ty::Token | Ty::Group | Ty::Listener(_) | Ty::Socket(_) | Ty::CString)), []) => base,
            (None, []) => match self.full(&ty.name, ty.span) {
                // An alias is the type it names; the checker has seen that it ends.
                Some(full) if self.aliases.contains_key(full.as_str()) => self.written(&self.aliases[full.as_str()].ty)?,
                Some(full) if self.interfaces.contains_key(full.as_str()) => Ty::Interface(full),
                Some(full) if self.structs.contains_key(full.as_str()) => Ty::Struct(full),
                Some(full) => Ty::Enum(full),
                None => return Err(unknown()),
            },
            _ => return Err(unknown()),
        };
        // `shared Node?`: the holder goes around the type before `?` does, as in the checker;
        // `shared locked T` is a `shared` value around a `locked T`.
        let held = |holder: Holder, inner: Ty| {
            let inner = if ty.locked { Ty::Locked(Box::new(inner)) } else { inner };
            match holder {
                Holder::Shared => Ty::Shared(Box::new(inner), ty.checked),
                Holder::Weak => Ty::Weak(Box::new(inner), ty.checked),
            }
        };
        let mut holder = ty.holder;
        for (position, suffix) in ty.suffixes.iter().enumerate() {
            if *suffix == Suffix::Nullable {
                if let Some(word) = holder.take() {
                    found = held(word, found);
                }
            }
            found = match suffix {
                Suffix::Pointer => Ty::Ptr(Box::new(found)),
                Suffix::Nullable => Ty::Nullable(Box::new(found)),
                // `vector byte[16]`: the first count makes the vector (2413).
                Suffix::Array(length) if ty.vector && position == 0 => Ty::Vector(Box::new(found), *length),
                Suffix::Named(_, at) if ty.vector && position == 0 => Ty::Vector(Box::new(found), self.sizes[&at.start]),
                Suffix::Array(length) => Ty::Array(Box::new(found), *length),
                Suffix::Named(_, at) => Ty::Array(Box::new(found), self.sizes[&at.start]),
                Suffix::Slice => Ty::Slice(Box::new(found)),
            };
            if mangle(&found).is_none() {
                return Err(unknown());
            }
        }
        // `raw byte`: the checker has seen that no `?` follows it.
        for _ in 0..ty.raw {
            found = Ty::Raw(Box::new(found));
        }
        if let Some(word) = holder {
            found = held(word, found);
        }
        Ok(match ty.mode {
            Some(Mode::Read) => Ty::Read(Box::new(found)),
            Some(Mode::Ref) => Ty::Ref(Box::new(found)),
            None => found,
        })
    }

    /// The width and the type of the bit field a place is, if it is an integer one.
    fn bit_field(&self, place: &Expr) -> Option<(u64, IntTy)> {
        let ExprKind::Field { recv, index, .. } = &place.kind else { return None };
        let mut ty = recv.ty.strip_borrow();
        while let Some(inner) = pointee(ty) {
            ty = inner;
        }
        let Ty::Struct(name) = ty else { return None };
        let field = &self.structs.get(name.as_str())?.fields[*index];
        match (field.bits, &place.ty) {
            (Some((width, _)), Ty::Int(int)) => Some((width, *int)),
            _ => None,
        }
    }

    /// What `find` gives for the struct or the enum `name`, found once for each question and
    /// kept (`asked`).
    fn once(&self, question: &'static str, name: &str, find: impl FnOnce() -> bool) -> bool {
        if let Some(found) = self.asked.borrow().get(&(question, name.to_string())) {
            return *found;
        }
        let found = find();
        self.asked.borrow_mut().insert((question, name.to_string()), found);
        found
    }

    /// Whether a value of this type owns something that is freed when it ends.
    fn droppable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Str | Ty::Ptr(_) | Ty::Shared(..) | Ty::Weak(..) | Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Reader(_) | Ty::Writer | Ty::Task(_) | Ty::Source | Ty::Token | Ty::Listener(_) | Ty::Socket(_) | Ty::CString => true,
            Ty::Channel(_) | Ty::Sender(_) | Ty::Group => true,
            Ty::Entry(key, value) => self.droppable(key) || self.droppable(value),
            Ty::Nullable(inner) | Ty::Array(inner, _) => self.droppable(inner),
            Ty::Result(ok, error) => self.droppable(ok) || self.droppable(error),
            // An `IoError` owns the paths it names (2443).
            Ty::Enum(name) if name == crate::check::IO_ERROR => true,
            Ty::Struct(name) => self.once("drops", name, || {
                let decl = self.structs[name.as_str()];
                decl.disposable() || decl.fields.iter().any(|field| self.written(&field.ty).is_ok_and(|ty| self.droppable(&ty)))
            }),
            Ty::Enum(name) => self.once("drops", name, || {
                let mut fields = self.enums[name.as_str()].variants.iter().flat_map(|variant| &variant.fields);
                fields.any(|field| self.written(&field.ty).is_ok_and(|ty| self.droppable(&ty)))
            }),
            _ => false,
        }
    }

    /// Whether a value of this type can hold, through what it owns, another value of its own type
    /// (a tree, a chain, a JSON value). Such a type has a drop that counts how deep it is,
    /// `sg_dropd_...`, and a step, `sg_step_...`, of the list on the heap that drops what is left
    /// of a value past `SG_DEEP` calls (choice 2692, `runtime/deep.c`); every other type is
    /// dropped as before. What a `Task`, a channel or a `weak` value holds is not looked through.
    fn deep(&self, ty: &Ty) -> bool {
        let ty = unpointed(ty);
        // The type behind an `IShape*` is not known where it is dropped.
        if matches!(ty, Ty::Ptr(inner) if matches!(**inner, Ty::Interface(_))) {
            return true;
        }
        let Some(name) = mangle(ty) else { return false };
        self.once("deep", &name, || self.droppable(ty) && self.reaches(ty, &name))
    }

    /// Whether a value of the type `from` owns, at some depth, a value of the type named `name`.
    fn reaches(&self, from: &Ty, name: &str) -> bool {
        let mut seen = HashSet::new();
        let mut left = self.owned_parts(from);
        while let Some(ty) = left.pop() {
            let ty = unpointed(&ty).clone();
            let Some(found) = mangle(&ty) else { continue };
            if found == name {
                return true;
            }
            if seen.insert(found) {
                left.extend(self.owned_parts(&ty));
            }
        }
        false
    }

    /// The types of the values a value of this type owns and drops with itself.
    fn owned_parts(&self, ty: &Ty) -> Vec<Ty> {
        match ty {
            Ty::List(item) | Ty::Array(item, _) | Ty::Set(item) | Ty::Ptr(item) | Ty::Nullable(item) => vec![(**item).clone()],
            Ty::Shared(inner, _) => match &**inner {
                Ty::Locked(held) => vec![(**held).clone()],
                inner => vec![inner.clone()],
            },
            Ty::Map(key, value) | Ty::Result(key, value) => vec![(**key).clone(), (**value).clone()],
            Ty::Struct(name) => match self.structs.get(name.as_str()) {
                Some(decl) if !decl.opaque => decl.fields.iter().filter_map(|field| self.written(&field.ty).ok()).collect(),
                _ => Vec::new(),
            },
            Ty::Enum(name) => match self.enums.get(name.as_str()) {
                Some(decl) => decl.variants.iter().flat_map(|variant| &variant.fields).filter_map(|field| self.written(&field.ty).ok()).collect(),
                None => Vec::new(),
            },
            // What an `IShape*` owns is a value of any type that has the interface.
            Ty::Interface(name) => self.having(name),
            _ => Vec::new(),
        }
    }

    /// The table of the type `from` for the interface `interface`, by its C name: one static
    /// block for each pair the code names (choice 2928). It is written once every body is
    /// (`interfaces_written`), with the tables of the type for the interfaces under this one,
    /// whose addresses it holds.
    fn table(&mut self, from: &Ty, interface: &str, span: Span) -> Res<String> {
        let to = Ty::Interface(interface.to_string());
        let (Some(of), Some(named), true) = (mangle(from), mangle(&to), matches!(from, Ty::Struct(_) | Ty::Enum(_))) else {
            return Err(not_yet(span, &format!("a `{from}` used as a `{}`", short_name(interface))));
        };
        let name = format!("sg_tab_{of}_{named}");
        if self.made.insert(name.clone()) {
            self.need(&to, span)?;
            self.tables.push((from.clone(), interface.to_string()));
            let decl: &'a InterfaceDecl = self.interfaces[interface];
            for under in &decl.under {
                self.table(from, under, span)?;
            }
        }
        Ok(name)
    }

    /// Writes, once every body is written, what the values of interfaces need (choice 2928).
    /// For each interface the code holds a value of: its table type, which is the size and the
    /// alignment of the type behind a value, what drops it (at once, and as a step of the list
    /// of deep values), its name, one address for each method in the order of
    /// `InterfaceDecl::table`, and the addresses of the tables of the same type for the
    /// interfaces under it; and for each method, what calls it through the two words of a
    /// value. For each table the code names: what its addresses point at, a function for each
    /// method that takes the value where it lies and calls the method of the type (one that
    /// takes `this` by value moves the value out and frees its block first), and the table.
    fn interfaces_written(&mut self) -> Res<()> {
        let mut at = 0;
        while at < self.dyns.len() {
            let full = self.dyns[at].clone();
            at += 1;
            let decl: &'a InterfaceDecl = self.interfaces[full.as_str()];
            let name = mangle(&Ty::Interface(full.clone())).expect("an interface has a C name");
            let mut members = String::new();
            for (slot, (of, place)) in decl.table.iter().enumerate() {
                let method: &'a Func = &self.interfaces[of.as_str()].methods[*place];
                let (ret, params) = self.method_ctypes(method)?;
                let taken: String = params.iter().map(|param| format!(", {param}")).collect();
                let _ = write!(members, " {ret} (*m{slot})(void*{taken});");
                let named: String = params.iter().enumerate().map(|(index, param)| format!(", {param} a{index}")).collect();
                let passed: String = (0..params.len()).map(|index| format!(", a{index}")).collect();
                let caller = interface_caller(&full, &method.name);
                let gives = if ret == "void" { "" } else { "return " };
                let _ = writeln!(self.glue_protos, "static inline {ret} {caller}(sg_{name} self{named});");
                let _ = writeln!(self.glue, "static inline {ret} {caller}(sg_{name} self{named}) {{ {gives}self.table->m{slot}(self.at{passed}); }}");
            }
            for (place, under) in decl.under.iter().enumerate() {
                let _ = write!(members, " const sg_T_{}* i{place};", mangle(&Ty::Interface(under.clone())).expect("an interface has a C name"));
            }
            let _ = writeln!(
                self.late_types,
                "struct sg_T_{name} {{ size_t size; size_t align; void (*drop)(void*, int); sg_deep_next (*step)(sg_deep*, void*, int64_t); const char* name;{members} }};"
            );
        }
        let mut at = 0;
        while at < self.tables.len() {
            let (ty, interface) = self.tables[at].clone();
            at += 1;
            let (Ty::Struct(owner) | Ty::Enum(owner)) = &ty else { unreachable!("a table is of a struct, a union or an enum") };
            let decl: &'a InterfaceDecl = self.interfaces[interface.as_str()];
            let span = decl.name_span;
            let (of, to) = (mangle(&ty).expect("it has a C name"), mangle(&Ty::Interface(interface.clone())).expect("an interface has a C name"));
            let target = self.ctype(&ty, span)?;
            // What drops a value of the type where it lies: once for the type.
            if self.made.insert(format!("sg_td_{of}")) {
                let (deep, drops) = (self.deep(&ty), self.droppable(&ty));
                let drop = match (deep, drops) {
                    (true, _) => format!("sg_dropd_{of}(({target}*)p, d);"),
                    (false, true) => format!("(void)d; sg_drop_{of}(({target}*)p);"),
                    (false, false) => "(void)p; (void)d;".to_string(),
                };
                let step = match (deep, drops) {
                    (true, _) => format!("return sg_step_{of}(s, p, i);"),
                    (false, true) => format!("(void)s; (void)i; sg_drop_{of}(({target}*)p); return SG_DEEP_DONE;"),
                    (false, false) => "(void)s; (void)p; (void)i; return SG_DEEP_DONE;".to_string(),
                };
                let _ = writeln!(self.glue_protos, "static void sg_td_{of}(void* p, int d);\nstatic sg_deep_next sg_ts_{of}(sg_deep* s, void* p, int64_t i);");
                let _ = writeln!(self.glue, "static void sg_td_{of}(void* p, int d) {{ {drop} }}\nstatic sg_deep_next sg_ts_{of}(sg_deep* s, void* p, int64_t i) {{ {step} }}");
            }
            let mut entries = String::new();
            for (of_interface, place) in &decl.table {
                let method: &'a Func = &self.interfaces[of_interface.as_str()].methods[*place];
                let through = format!("sg_tm_{of}_{}", method.name);
                let _ = write!(entries, ", {through}");
                if !self.made.insert(through.clone()) {
                    continue;
                }
                let called = method_cname(owner, &method.name);
                if self.left_out.contains(&format!("{owner}.{}", method.name)) || self.tracked.contains(&called) {
                    return Err(not_yet(span, &format!("the method `{}` of `{}` called through `{}`", method.name, short_name(owner), short_name(&interface))));
                }
                let (ret, params) = self.method_ctypes(method)?;
                let named: String = params.iter().enumerate().map(|(index, param)| format!(", {param} a{index}")).collect();
                let passed: String = (0..params.len()).map(|index| format!(", a{index}")).collect();
                let gives = if ret == "void" { "" } else { "return " };
                let body = match method.this {
                    // The value leaves the heap and its block is freed, as when the method is
                    // called on a `T*`.
                    Some(This::Value) => format!("{target} v = *({target}*)p; sg_free_as(p, {target}); {gives}{called}(v{passed});"),
                    _ => format!("{gives}{called}(({target}*)p{passed});"),
                };
                let _ = writeln!(self.glue_protos, "static {ret} {through}(void* p{named});");
                let _ = writeln!(self.glue, "static {ret} {through}(void* p{named}) {{ {body} }}");
            }
            let under: String = decl.under.iter().map(|under| format!(", &sg_tab_{of}_{}", mangle(&Ty::Interface(under.clone())).expect("an interface has a C name"))).collect();
            let shown = c_string(&ty.to_string());
            let _ = writeln!(self.glue_protos, "static const sg_T_{to} sg_tab_{of}_{to};");
            let _ = writeln!(self.glue, "static const sg_T_{to} sg_tab_{of}_{to} = {{ sizeof({target}), _Alignof({target}), sg_td_{of}, sg_ts_{of}, {shown}{entries}{under} }};");
        }
        Ok(())
    }

    /// The C types a method of an interface gives and takes after `this`, as the interface
    /// declares them.
    fn method_ctypes(&mut self, method: &Func) -> Res<(String, Vec<String>)> {
        let ret = self.written(&method.ret)?;
        let ret = self.ctype(&ret, method.ret.span)?;
        let mut params = Vec::new();
        for param in &method.params {
            let ty = self.written(&param.ty)?;
            params.push(self.ctype(&ty, param.ty.span)?);
        }
        Ok((ret, params))
    }

    /// The types of the program that have an interface of its own.
    fn having(&self, interface: &str) -> Vec<Ty> {
        let ty = |name: &String| match self.structs.contains_key(name.as_str()) {
            true => Ty::Struct(name.clone()),
            false => Ty::Enum(name.clone()),
        };
        self.implementors.get(interface).into_iter().flatten().map(ty).collect()
    }

    /// The C statement that drops what is at `place` inside the drop of a type that holds itself:
    /// a value of such a type one call deeper, any other as everywhere.
    fn drop_deeper(&self, ty: &Ty, place: &str) -> String {
        match self.deep(ty) {
            true => format!("sg_dropd_{}(&{place}, d + 1);", mangle(ty).expect("what is dropped has a C type")),
            false => self.drop_of(ty, place),
        }
    }

    /// A part of a step of the list that drops a deep value (see `staged`): the value at `place`,
    /// put on the list when its type holds itself, dropped at once when it does not.
    fn step_part(&self, ty: &Ty, place: &str) -> (bool, String) {
        if !self.deep(ty) {
            return (false, format!("{} ", self.drop_of(ty, place)));
        }
        let name = mangle(ty).expect("what is dropped has a C type");
        // A value held where it is (a struct, an enum, a `T?`, a `Result`, an array) is gone into
        // by a call: no type holds itself without a block between, so these calls are as deep as
        // the type is written. A value in a block of its own is given back to the loop.
        match unpointed(ty) {
            Ty::Struct(_) | Ty::Enum(_) | Ty::Nullable(_) | Ty::Result(..) | Ty::Array(..) => (true, format!("return sg_step_{name}(s, &{place}, 0);")),
            _ => (true, format!("return (sg_deep_next){{ sg_step_{name}, &{place} }};")),
        }
    }

    /// The C that drops the value at `place` inside a step of the list (see `staged`): given back
    /// to be dropped next when its type holds itself, at once when it does not, nothing when it
    /// owns nothing.
    fn deep_step_of(&self, ty: &Ty, place: &str) -> String {
        if !self.droppable(ty) {
            return String::new();
        }
        match self.step_part(ty, place) {
            (true, step) => step,
            (false, drop) => drop,
        }
    }

    /// Writes, once, the list that drops a deep value (`DEEP_RUNTIME`) and the prototypes of the
    /// drop that counts and of the step of the type `name`, whose value is a `{ctype}`; `kind`
    /// says how the drop is written (`static`, `static inline`, `SG_DEEP_PART`).
    fn deep_protos(&mut self, name: &str, ctype: &str, from: bool, kind: &str) {
        self.made.insert("deep".to_string());
        let _ = writeln!(self.glue_protos, "static sg_deep_next sg_step_{name}(sg_deep* s, void* p, int64_t i);");
        match from {
            true => {
                let _ = writeln!(self.glue_protos, "{kind} void sg_dropd_from_{name}({ctype}* v, int64_t from, int d);\nSG_DEEP_PART void sg_dropd_{name}({ctype}* v, int d);");
            }
            false => {
                let _ = writeln!(self.glue_protos, "{kind} void sg_dropd_{name}({ctype}* v, int d);");
            }
        }
    }

    /// Whether a value of this type owns a `StreamWriter`, which writes its block and closes
    /// its file when it is dropped. `seen`: the structs and enums looked into, for a type that
    /// holds itself.
    fn owns_writer(&self, ty: &Ty, seen: &mut Vec<String>) -> bool {
        match ty {
            Ty::Writer => true,
            // Behind an interface: a value of any type that has it.
            Ty::Interface(name) => {
                if seen.contains(name) {
                    return false;
                }
                seen.push(name.clone());
                self.having(name).iter().any(|ty| self.owns_writer(ty, seen))
            }
            Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Locked(inner) | Ty::List(inner) | Ty::Set(inner) | Ty::Nullable(inner) | Ty::Array(inner, _) | Ty::Task(inner) => {
                self.owns_writer(inner, seen)
            }
            Ty::Map(key, value) | Ty::Entry(key, value) | Ty::Result(key, value) => self.owns_writer(key, seen) || self.owns_writer(value, seen),
            Ty::Struct(name) | Ty::Enum(name) => {
                if seen.contains(name) {
                    return false;
                }
                seen.push(name.clone());
                let fields: Vec<&FieldDecl> = match self.structs.get(name.as_str()) {
                    Some(decl) => decl.fields.iter().collect(),
                    None => self.enums[name.as_str()].variants.iter().flat_map(|variant| &variant.fields).collect(),
                };
                fields.into_iter().any(|field| self.written(&field.ty).is_ok_and(|ty| self.owns_writer(&ty, seen)))
            }
            _ => false,
        }
    }

    /// Whether a value that owns a writer, or a borrow of one, is anywhere in the body: a
    /// variable, a temporary or a value a call gives. A writer comes only from `File`, which
    /// an async function does not call, so one dropped there, or by a function it calls, is
    /// reached through such a value.
    fn mentions_writer(&self, body: &Block) -> bool {
        body.iter().any(|stmt| self.stmt_mentions_writer(stmt, true))
    }

    /// The same for one statement; without `whole`, only the expressions a statement with a
    /// body has before it (`if`, `while`, `for`): what is inside has its own statements.
    fn stmt_mentions_writer(&self, stmt: &Stmt, whole: bool) -> bool {
        let mut found = false;
        let mut each = |expr: &Expr| {
            if !found {
                found = self.owns_writer(&reached(&expr.ty), &mut Vec::new());
            }
        };
        match (&stmt.kind, whole) {
            (StmtKind::If { cond, .. } | StmtKind::While { cond, .. }, false) => crate::waits::walk_expr(cond, &mut each, &mut |_| {}),
            (StmtKind::For { from, to, .. }, false) => {
                crate::waits::walk_expr(from, &mut each, &mut |_| {});
                crate::waits::walk_expr(to, &mut each, &mut |_| {});
            }
            (StmtKind::ForEach { iter: value, .. } | StmtKind::As { value, .. }, false) => crate::waits::walk_expr(value, &mut each, &mut |_| {}),
            (StmtKind::Lock { items, token, .. }, false) => {
                if let Some(token) = token {
                    crate::waits::walk_expr(token, &mut each, &mut |_| {});
                }
                for item in items {
                    crate::waits::walk_expr(&item.value, &mut each, &mut |_| {});
                }
            }
            (StmtKind::Unsafe(_), false) => {}
            _ => crate::waits::walk_stmt(stmt, &mut each, &mut |_| {}),
        }
        found
    }

    /// Where an async function that may drop a writer awaits the closing of those it dropped
    /// (`sg_closing_run` on a thread of input and output), in the order they were dropped.
    fn closing_line(&self) -> Option<String> {
        let loc = self.closing.as_ref()?;
        Some(format!(
            "if (sg_job_now->closing) {{ sg_closing_io sg_cl = {{ .list = sg_job_now->closing }}; sg_job_now->closing = NULL; \
             sg_io_start(&sg_cl.io, sg_closing_run, {loc}); SG_RESUME(0); if (!sg_io_done(&sg_cl.io)) return false; }}"
        ))
    }

    /// Whether the code being written is inside a `lock` block, which does not wait.
    fn in_lock(&self) -> bool {
        self.scopes.iter().flatten().any(|local| local.name == "lock")
    }

    /// The C statement that drops what is at `place`.
    /// The group a method of a `TaskGroup` is called on: lent, or taken (`whenAll`), through as
    /// many borrows as it is reached by.
    fn group_of(&mut self, recv: &'a Expr, takes: bool) -> Res<String> {
        let place = format!("(*{})", self.list_address(recv)?);
        Ok(match takes {
            true => self.move_of(&Ty::Group, &place),
            false => place,
        })
    }

    /// The `cleanup` attribute of a variable of a function that does not wait, in a program that
    /// unwinds (`unwinds`), so that a panic unwinding through it drops what it holds.
    fn cleanup(&mut self, cname: &str, ty: &Ty) -> String {
        if !self.unwinds || self.awaits.is_some() || !self.droppable(ty) {
            return String::new();
        }
        self.cleaned.insert(cname.to_string());
        format!(" __attribute__((cleanup(sg_drop_{})))", mangle(ty).expect("what is dropped has a C type"))
    }

    fn drop_of(&self, ty: &Ty, place: &str) -> String {
        let name = mangle(ty).expect("what is dropped has a C type");
        // An async function that unwinds leaves the place as a move does, so that a panic later
        // in its frame does not drop it again; and the frame drops each such place it has.
        if self.unwinds && self.awaits.is_some() {
            self.frame_dropped(place, ty);
            return format!("SG_DROP_OUT({name}, {place});");
        }
        format!("sg_drop_{name}(&{place});")
    }

    /// A place of the frame of the async function being written that holds what it drops: one
    /// of its variables, which `a_unwind_...` drops as a panic unwinds the frame.
    fn frame_dropped(&self, place: &str, ty: &Ty) {
        let named = place.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && place.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let mut drops = self.frame_drops.borrow_mut();
        if named && !drops.iter().any(|(cname, _)| cname == place) {
            drops.push((place.to_string(), ty.clone()));
        }
    }

    /// The C expression that takes the value out of `place` and leaves it empty.
    fn move_of(&self, ty: &Ty, place: &str) -> String {
        format!("sg_move_{}(&{place})", mangle(ty).expect("what is moved has a C type"))
    }

    /// The address of what the static `name` holds, as a `T*`: where it lies, or, for one whose
    /// value is found where it is first used, what gives it once it is found. For `static
    /// locked`, the value behind its lock.
    fn static_at(&mut self, name: &str, span: Span) -> Res<String> {
        self.statics_used.insert(name.to_string());
        let decl = self.statics[name];
        if decl.locked {
            self.made.insert("shared".to_string());
            self.made.insert("threads".to_string());
        }
        let cname = static_cname(name);
        Ok(match (&decl.value, decl.locked) {
            // Kept with what the program only reads, and lent as a borrow that only reads.
            (Some(_), false) if !self.holds_atomic(&decl.ty) => {
                let ctype = self.ctype(&self.written(&decl.ty)?, span)?;
                format!("(({ctype}*)&{cname})")
            }
            (Some(_), false) => format!("(&{cname})"),
            (Some(value), true) if self.set_up_late(&self.written(&decl.ty)?, value) => {
                self.made.insert("statics".to_string());
                format!("{cname}_at({})", self.loc(span))
            }
            (Some(_), true) => format!("(&{cname}.value)"),
            (None, _) => {
                self.made.insert("statics".to_string());
                format!("{cname}_at({})", self.loc(span))
            }
        })
    }

    /// Whether a value of the type written has atomic values in it, which are written where they
    /// lie. The C type of an atomic value is the type it holds, so the words written are looked at.
    fn holds_atomic(&self, ty: &TypeExpr) -> bool {
        if ty.atomic.is_some() {
            return true;
        }
        if ty.holder.is_some() || ty.raw > 0 || ty.suffixes.iter().any(|suffix| matches!(suffix, Suffix::Pointer | Suffix::Nullable)) {
            return false;
        }
        match self.full(&ty.name, ty.span) {
            Some(full) => match (self.structs.get(full.as_str()), self.enums.get(full.as_str())) {
                (Some(decl), _) => self.once("atomic", &full, || decl.fields.iter().any(|field| self.holds_atomic(&field.ty))),
                (_, Some(decl)) => self.once("atomic", &full, || decl.variants.iter().flat_map(|variant| &variant.fields).any(|field| self.holds_atomic(&field.ty))),
                _ => false,
            },
            None => false,
        }
    }

    /// Whether a `static locked` value known when the program is compiled has its lock set up
    /// where it is first used: an array of zeros of a page or more (choice 2657). The lock and
    /// the counts in front of a locked value are not zeros, so written with them the whole
    /// value lies in the file of the program, 128 MB for sixteen million `long`; set up by the
    /// program, the lock, the counts and the zeros are memory the system gives when it starts.
    /// A smaller value keeps its lock in the data, with nothing asked where it is locked.
    fn set_up_late(&self, ty: &Ty, value: &ConstVal) -> bool {
        zero_data(ty, value) && crate::check::value_layout(ty, self.layouts).is_none_or(|(size, _)| size >= LATE_BYTES)
    }

    /// What defines a static the code reads: its value, in the data of the program, and for one
    /// found where it is first used, what finds it once; and what lets it go at the end of a
    /// build that counts its leaks, as `drops`.
    fn static_def(&mut self, name: &str, drops: &mut String) -> Res<String> {
        let decl = self.statics[name];
        let ty = self.written(&decl.ty)?;
        let ctype = self.ctype(&ty, decl.ty.span)?;
        let cname = static_cname(name);
        let shown = c_string(decl.local.as_deref().unwrap_or_else(|| short_name(name)));
        let mut out = String::new();
        let init = match &decl.value {
            Some(value) => Some(self.const_init(&ty, value)?),
            None => None,
        };
        // A `static locked` value lies after a lock and the counts of a `shared` value, so that
        // `lock` finds its mutex in front of it, as for `new shared locked`. One found where it
        // is first used, and a large one of zeros, is written with no value at all, and what
        // finds it sets the lock and the counts up first (`set_up_late`): nothing of it lies
        // in the file of the program.
        let late = decl.locked && decl.value.as_ref().is_some_and(|value| self.set_up_late(&ty, value));
        match (decl.locked, &init) {
            (true, Some(init)) if !late => {
                let _ = writeln!(out, "static struct {{ sg_mutex m; sg_rc rc; {ctype} value; }} {cname} = {{ .m = {{ .m = SG_MTX_INIT }}, .rc = {{ 1, 1 }}, .value = {init} }};");
            }
            (true, _) => {
                let _ = writeln!(out, "static struct {{ sg_mutex m; sg_rc rc; {ctype} value; }} {cname};");
            }
            // An array of zeros takes no room in the file, as a const of zeros (2655).
            (false, Some(_)) if decl.value.as_ref().is_some_and(|value| zero_data(&ty, value)) => {
                let _ = writeln!(out, "static {ctype} {cname};");
            }
            (false, Some(init)) if !self.holds_atomic(&decl.ty) => {
                let _ = writeln!(out, "static const {ctype} {cname} = {init};");
            }
            (false, Some(init)) => {
                let _ = writeln!(out, "static {ctype} {cname} = {init};");
            }
            (false, None) => {
                let _ = writeln!(out, "static {ctype} {cname};");
            }
        }
        if decl.locked {
            let _ = writeln!(out, "_Static_assert(__builtin_offsetof(__typeof__({cname}), value) == sizeof(sg_mutex) + sizeof(sg_rc), \"a static locked value is aligned to at most 16 bytes\");");
        }
        if init.is_none() || late {
            let value = if decl.locked { format!("{cname}.value") } else { cname.clone() };
            let func = format!("f_{}", cname_of_init(&decl.init));
            // A function of the language's own module is told where it was called from: here,
            // where the static was first used.
            let call = match self.tracked.contains(&func) {
                true => format!("{func}(loc)"),
                false => format!("{func}(); (void)loc"),
            };
            let set_up = match decl.locked {
                true => format!("{cname}.m = (sg_mutex){{ .m = SG_MTX_INIT }}; {cname}.rc = (sg_rc){{ 1, 1 }}; "),
                false => String::new(),
            };
            // The zeros of a value known already are there: only the lock is set up.
            let found = match late {
                true => "(void)loc;".to_string(),
                false => format!("{value} = {call};"),
            };
            let _ = writeln!(out, "static sg_once {cname}_once = {{ 0, NULL, {shown} }};");
            let _ = writeln!(out, "static void {cname}_find(const char* loc) {{ {set_up}{found} }}");
            let _ = writeln!(
                out,
                "static inline {ctype}* {cname}_at(const char* loc) {{\n    if (__builtin_expect(__atomic_load_n(&{cname}_once.state, __ATOMIC_ACQUIRE) != 2, 0)) sg_once_run(&{cname}_once, {cname}_find, loc);\n    return &{value};\n}}"
            );
            if !late && self.droppable(&ty) {
                let drop = self.drop_of(&ty, &value);
                let _ = writeln!(drops, "    if ({cname}_once.state == 2) {{ {drop} }}");
            }
        }
        Ok(out)
    }

    /// What a const of an array, a struct or an enum holds, as the braces of C give it.
    fn const_init(&mut self, ty: &Ty, value: &ConstVal) -> Res<String> {
        Ok(match (ty, value) {
            // An array of zeros is written as its first item alone: C fills what is not written
            // with zeros (choice 2655).
            _ if zero_data(ty, value) => self.zero_init(ty, value)?,
            (Ty::Array(..), ConstVal::Bytes(bytes)) => bytes_init(bytes),
            // An array of one value: of bytes, the text of C that `embed` has; of anything else,
            // the value written once and repeated.
            (Ty::Array(..), ConstVal::Fill(one, count)) => match **one {
                ConstVal::Int(IntTy::Byte, byte) => bytes_init(&vec![byte as u8; *count]),
                _ => {
                    let Ty::Array(item, _) = ty else { unreachable!("matched above") };
                    let one = self.const_init(item, one)?;
                    let mut out = String::with_capacity((one.len() + 2) * *count + 8);
                    out.push_str("{ { ");
                    for at in 0..*count {
                        if at > 0 {
                            out.push_str(", ");
                        }
                        out.push_str(&one);
                    }
                    out.push_str(" } }");
                    out
                }
            },
            (Ty::Array(item, _), ConstVal::Array(items)) => {
                let items = items.iter().map(|each| self.const_init(item, each)).collect::<Res<Vec<String>>>()?;
                format!("{{ {{ {} }} }}", items.join(", "))
            }
            (Ty::Struct(name), ConstVal::Struct(_, fields)) => {
                let decl: &'a StructDecl = self.structs[name.as_str()];
                let mut inits = Vec::new();
                for (field, value) in decl.fields.iter().zip(fields) {
                    let field_ty = self.written(&field.ty)?;
                    inits.push(format!(".m_{} = {}", field.name, self.const_init(&field_ty, value)?));
                }
                format!("{{ {} }}", inits.join(", "))
            }
            // A set of flags: its bits stand where the variant of another enum does.
            (Ty::Enum(_), ConstVal::Enum(_, bits, _)) if self.flags(ty).is_some() => format!("{{ .tag = {} }}", self.tag(ty, *bits)),
            (Ty::Enum(_), ConstVal::Enum(_, index, fields)) => {
                let variants = self.variants(ty, Span::new(0, 0))?.expect("an enum of the program");
                let mut values = Vec::new();
                for ((_, field_ty, _), value) in variants[*index].iter().zip(fields) {
                    values.push(self.const_init(field_ty, value)?);
                }
                match values.is_empty() {
                    true => format!("{{ .tag = {} }}", self.tag(ty, *index)),
                    false => format!("{{ .tag = {index}, .u.v{index} = {{ {} }} }}", values.join(", ")),
                }
            }
            (_, scalar) => const_scalar(scalar),
        })
    }

    /// An array of zeros (`zero_data`) as C is given it: its first item, in the braces of the
    /// struct that holds the array and of the array, and so on down its rows. GCC takes the
    /// short `{ 0 }` for a mistake where the braces of what lies inside are left out
    /// (`-Wmissing-braces`), so each is written.
    fn zero_init(&mut self, ty: &Ty, value: &ConstVal) -> Res<String> {
        let Ty::Array(item, _) = ty else { unreachable!("an array of zeros") };
        let first = match value {
            ConstVal::Fill(one, _) => Some(&**one),
            ConstVal::Array(items) => items.first(),
            _ => None,
        };
        let inner = match (first, &**item) {
            (Some(first), Ty::Array(..)) if zero_data(item, first) => self.zero_init(item, first)?,
            (Some(first), _) => self.const_init(item, first)?,
            // The bytes of a file.
            (None, _) => "0".to_string(),
        };
        Ok(format!("{{ {{ {inner} }} }}"))
    }

    /// The tag of a variant: where it is written among the variants, or for an enum with
    /// numbers its number.
    fn tag(&self, ty: &Ty, index: usize) -> String {
        if let Ty::Enum(owner) = ty {
            let decl = self.enums[owner.as_str()];
            if let Some((numbers, _)) = decl.numbers {
                // A set of flags, which a const holds, has its bits where a variant stands.
                if decl.flags.is_some() {
                    return int_literal(index as i128, numbers);
                }
                return int_literal(crate::check::variant_numbers(decl, self.consts)[index], numbers);
            }
        }
        index.to_string()
    }

    /// The integer type of a `flags enum` and every bit a value of it may have.
    fn flags(&self, ty: &Ty) -> Option<(IntTy, i128)> {
        let Ty::Enum(owner) = ty else { return None };
        let decl = self.enums.get(owner.as_str())?;
        decl.flags?;
        Some((decl.numbers?.0, crate::check::flag_bits(decl, self.consts)))
    }

    /// What `match` and `is` see of an enum or a `Result`: for each variant, the name and the
    /// type of every value it carries. `None` for any other type. `span`: where to point for
    /// a `Result`, whose variants are written nowhere.
    fn variants(&self, ty: &Ty, span: Span) -> Res<Option<Vec<Carried>>> {
        match ty {
            Ty::Enum(name) => {
                let decl = self.enums[name.as_str()];
                let fields = |variant: &VariantDecl| variant.fields.iter().map(|field| Ok((field.name.clone(), self.written(&field.ty)?, field.ty.span))).collect();
                Ok(Some(decl.variants.iter().map(fields).collect::<Res<_>>()?))
            }
            Ty::Result(ok, error) => {
                let value = if **ok == Ty::Void { Vec::new() } else { vec![("value".to_string(), (**ok).clone(), span)] };
                Ok(Some(vec![value, vec![("cause".to_string(), (**error).clone(), span)]]))
            }
            _ => Ok(None),
        }
    }

    /// The types of the items of a tuple, which is a struct of C here (see `tuples`).
    fn tuple_items(&self, ty: &Ty) -> Vec<Ty> {
        let Ty::Struct(owner) = ty else { unreachable!("the checker allows a tuple pattern only for a tuple") };
        let number: usize = owner.strip_prefix(crate::tuples::PREFIX).and_then(|number| number.parse().ok()).expect("a struct made of a tuple");
        self.tuple_structs[number].0.clone()
    }

    /// Whether a struct or an enum wrote this method itself.
    fn own_method(&self, owner: &str, method: &str) -> bool {
        let methods = match self.structs.get(owner) {
            Some(decl) => &decl.methods,
            None => &self.enums[owner].methods,
        };
        methods.iter().any(|func| func.name == method)
    }

    /// The helper that writes a value of this type as text into a `Formatter`, written once:
    /// a struct field by field (or by its own `format`), an enum as its variant, a list
    /// between brackets. Text inside is quoted.
    fn shower(&mut self, ty: &Ty, span: Span) -> Res<String> {
        if let Ty::Nullable(inner) = ty {
            if matches!(**inner, Ty::Ptr(_) | Ty::Shared(..)) {
                return self.shower(inner, span);
            }
        }
        let name = mangle(ty).ok_or_else(|| not_yet(span, &format!("writing a `{ty}` as text")))?;
        let helper = format!("sg_show_{name}");
        let ctype = self.ctype(ty, span)?;
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let _ = writeln!(self.glue_protos, "static void {helper}(sg_string* out, {ctype} const* v);");
        let mut body = String::new();
        match ty {
            Ty::Int(ty) => {
                let (_, cast, put) = int_shown(*ty);
                let _ = write!(body, "{put}(out, ({cast})*v);");
            }
            Ty::Float(ty) => {
                let _ = write!(body, "{}(out, *v);", float_put(*ty));
            }
            Ty::Bool => body.push_str("if (*v) sg_put(out, \"true\", 4); else sg_put(out, \"false\", 5);"),
            Ty::Char => body.push_str("sg_put_quoted_char(out, *v);"),
            Ty::Str => body.push_str("sg_put_quoted(out, sg_view(v));"),
            // A `T*` and a `T*?` are one C type and share this helper, so it knows `null`. A
            // `shared T` is written as what it points to.
            Ty::Ptr(inner) | Ty::Shared(inner, _) => {
                let _ = write!(body, "if (*v) {}(out, *v); else sg_put(out, \"null\", 4);", self.shower(inner, span)?);
            }
            Ty::Nullable(inner) if is_option(ty) => {
                let _ = write!(body, "if (v->has) {}(out, &v->value); else sg_put(out, \"null\", 4);", self.shower(inner, span)?);
            }
            Ty::Nullable(_) => unreachable!("a `T*?` has the name of the `T*`"),
            Ty::Struct(owner) | Ty::Enum(owner) if self.own_method(owner, "format") => {
                let _ = write!(body, "f_{}_format(({ctype}*)v, out);", cname(owner));
            }
            // A tuple: `(1, "one")`, the items in their order (choice 2748).
            Ty::Struct(owner) if owner.starts_with(crate::tuples::PREFIX) => {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                body.push_str("sg_put(out, \"(\", 1);");
                for (position, field) in decl.fields.iter().enumerate() {
                    let field_ty = self.written(&field.ty)?;
                    if position > 0 {
                        body.push_str(" sg_put(out, \", \", 2);");
                    }
                    let _ = write!(body, " {}", self.show_at(&field_ty, &format!("v->m_{}", field.name), span)?);
                }
                body.push_str(" sg_put(out, \")\", 1);");
            }
            Ty::Struct(owner) => {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                // A struct without fields is written by its name alone, as in Rust.
                if decl.fields.is_empty() {
                    body.push_str(&put_text(short_name(crate::types::base_name(owner))));
                    body.push_str(" (void)v;");
                } else {
                    // One made of a generic struct is written by the name of that struct (2829).
                    body.push_str(&put_text(&format!("{} {{ ", short_name(crate::types::base_name(owner)))));
                    for (position, field) in decl.fields.iter().enumerate() {
                        let field_ty = self.written(&field.ty)?;
                        let text = format!("{}{} = ", if position == 0 { "" } else { ", " }, field.name);
                        // A bit field has no address, and a field of a `packed` struct may lie
                        // where its type cannot be reached through a pointer: a copy of it is.
                        let shown = match copied(decl, field) {
                            true => format!("{{ {} f = v->m_{}; {} }}", self.ctype(&field_ty, span)?, field.name, self.show_at(&field_ty, "f", span)?),
                            false => self.show_at(&field_ty, &format!("v->m_{}", field.name), span)?,
                        };
                        let _ = write!(body, " {} {shown}", put_text(&text));
                    }
                    body.push_str(" sg_put(out, \" }\", 2);");
                }
            }
            // An `IoError` is a sentence (1537): `not found`, `invalid text at byte 812`.
            // The paths it names go first: `nope.txt: not found` (2443).
            Ty::Enum(owner) if owner == "std.IoError" => {
                // A path is a name from outside: what of it is not seen or drives the terminal is
                // written by its code (2649).
                body.push_str("if (v->path) { sg_put_plain(out, (const char*)v->path->bytes, v->path->len); sg_put(out, \": \", 2); } switch (v->tag) {");
                for (index, text) in crate::check::IO_ERROR_TEXTS.iter().enumerate() {
                    let _ = write!(body, " case {index}: {}", put_text(text));
                    match index {
                        4 => body.push_str(" sg_put_int(out, (long long)v->u.v4.m_position);"),
                        5 => body.push_str(" sg_put_int(out, (long long)v->u.v5.m_code);"),
                        _ => {}
                    }
                    body.push_str(" break;");
                }
                body.push_str(" default: break; }");
            }
            // A set of flags: the names of its flags, each one bit, as `|` would join them, and
            // `none` for the set with no flag (choice 2720).
            Ty::Enum(owner) if self.enums[owner.as_str()].flags.is_some() => {
                let decl = self.enums[owner.as_str()];
                let (numbers, _) = decl.numbers.expect("a `flags enum` names its integer type");
                body.push_str("bool first = true;");
                for (variant, number) in decl.variants.iter().zip(crate::check::variant_numbers(decl, self.consts)) {
                    if number & (number - 1) == 0 {
                        let _ = write!(body, " if (v->tag & {}) {{ if (!first) sg_put(out, \" | \", 3); {} first = false; }}", int_literal(number, numbers), put_text(&variant.name));
                    }
                }
                let _ = write!(body, " if (first) {}", put_text("none"));
            }
            Ty::Enum(_) | Ty::Result(..) => {
                let variants = self.variants(ty, span)?.expect("an enum or a `Result`");
                let words: Vec<String> = match ty {
                    Ty::Enum(owner) => self.enums[owner.as_str()].variants.iter().map(|variant| variant.name.clone()).collect(),
                    _ => vec!["Ok".to_string(), "Error".to_string()],
                };
                body.push_str("switch (v->tag) {");
                for (index, (word, fields)) in words.iter().zip(&variants).enumerate() {
                    let _ = write!(body, " case {}: {}", self.tag(ty, index), put_text(&format!("{word}{}", if fields.is_empty() { "" } else { "(" })));
                    for (position, (field, field_ty, _)) in fields.iter().enumerate() {
                        if position > 0 {
                            body.push_str(" sg_put(out, \", \", 2);");
                        }
                        let _ = write!(body, " {}", self.show_at(field_ty, &format!("v->u.v{index}.m_{field}"), span)?);
                    }
                    body.push_str(if fields.is_empty() { " break;" } else { " sg_put(out, \")\", 1); break;" });
                }
                body.push_str(" default: break; }");
            }
            // A list of borrows (1732) is written as what its items point at.
            Ty::List(item) => {
                let _ = write!(
                    body,
                    "sg_put(out, \"[\", 1); for (int64_t i = 0; i < v->len; i++) {{ if (i) sg_put(out, \", \", 2); {} }} sg_put(out, \"]\", 1);",
                    self.show_at(item, "v->ptr[i]", span)?
                );
            }
            // An array and a window are written like a list.
            Ty::Array(item, _) | Ty::Slice(item) => {
                let (count, items) = match ty {
                    Ty::Array(_, length) => (length.to_string(), "items"),
                    _ => ("v->len".to_string(), "ptr"),
                };
                let _ = write!(
                    body,
                    "sg_put(out, \"[\", 1); for (int64_t i = 0; i < {count}; i++) {{ if (i) sg_put(out, \", \", 2); {} }} sg_put(out, \"]\", 1);",
                    self.show_at(item, &format!("v->{items}[i]"), span)?
                );
            }
            Ty::Map(key, value) => {
                let (key, value) = (self.show_at(key, "v->entries[i].m_key", span)?, self.show_at(value, "v->entries[i].m_value", span)?);
                let _ = write!(body, "sg_put(out, \"{{\", 1); for (int64_t i = 0; i < v->len; i++) {{ if (i) sg_put(out, \", \", 2); {key} sg_put(out, \": \", 2); {value} }} sg_put(out, \"}}\", 1);");
            }
            Ty::Set(key) => {
                let key = self.show_at(key, "v->entries[i].m_key", span)?;
                let _ = write!(body, "sg_put(out, \"{{\", 1); for (int64_t i = 0; i < v->len; i++) {{ if (i) sg_put(out, \", \", 2); {key} }} sg_put(out, \"}}\", 1);");
            }
            other => return Err(not_yet(span, &format!("writing a `{other}` as text"))),
        }
        let _ = writeln!(self.glue, "static void {helper}(sg_string* out, {ctype} const* v) {{ {body} }}");
        Ok(helper)
    }

    /// The C statement that writes what is at `place`: a field of a struct or of a variant.
    /// A field that borrows is written like the value it points at.
    fn show_at(&mut self, ty: &Ty, place: &str, span: Span) -> Res<String> {
        match ty {
            _ if is_text_view(ty) => Ok(format!("sg_put_quoted(out, {place});")),
            // A window is a value of its own: it is written from where it is kept.
            _ if is_window(ty) => Ok(format!("{}(out, &{place});", self.shower(flat(ty).strip_borrow(), span)?)),
            Ty::Read(inner) if is_option(inner) => {
                let Ty::Nullable(held) = &**inner else { unreachable!("an option is a `T?`") };
                let shown = self.show_at(&Ty::Read(held.clone()), place, span)?;
                Ok(format!("if ({}) {{ {shown} }} else sg_put(out, \"null\", 4);", self.lent_holds(inner, place)))
            }
            Ty::Read(inner) | Ty::Ref(inner) => Ok(format!("{}(out, {place});", self.shower(inner, span)?)),
            _ => Ok(format!("{}(out, &{place});", self.shower(ty, span)?)),
        }
    }

    /// The C test that what is at `a` and at `b` is equal; see `show_at`.
    fn same_at(&mut self, ty: &Ty, a: &str, b: &str, span: Span) -> Res<String> {
        match ty {
            _ if is_text_view(ty) => Ok(format!("sg_eq({a}, {b})")),
            _ if is_window(ty) => Ok(format!("{}(&{a}, &{b})", self.equaler(flat(ty).strip_borrow(), span)?)),
            Ty::Read(inner) if is_option(inner) => {
                let Ty::Nullable(held) = &**inner else { unreachable!("an option is a `T?`") };
                let same = self.same_at(&Ty::Read(held.clone()), a, b, span)?;
                let (has_a, has_b) = (self.lent_holds(inner, a), self.lent_holds(inner, b));
                Ok(format!("({has_a} == {has_b} && (!{has_a} || {same}))"))
            }
            Ty::Read(inner) | Ty::Ref(inner) => Ok(format!("{}({a}, {b})", self.equaler(inner, span)?)),
            _ => Ok(format!("{}(&{a}, &{b})", self.equaler(ty, span)?)),
        }
    }

    /// The helper that tells whether two values of this type are equal, written once: a
    /// struct by its own `equals` or field by field, an enum by its variant and what it
    /// carries, a list item by item.
    fn equaler(&mut self, ty: &Ty, span: Span) -> Res<String> {
        if let Ty::Nullable(inner) = ty {
            if matches!(**inner, Ty::Ptr(_) | Ty::Shared(..)) {
                return self.equaler(inner, span);
            }
        }
        let name = mangle(ty).ok_or_else(|| not_yet(span, &format!("`==` on `{ty}`")))?;
        let helper = format!("sg_same_{name}");
        let ctype = self.ctype(ty, span)?;
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let _ = writeln!(self.glue_protos, "static bool {helper}({ctype} const* a, {ctype} const* b);");
        let mut body = String::new();
        match ty {
            Ty::Int(_) | Ty::Bool | Ty::Char => body.push_str("return *a == *b;"),
            Ty::Float(_) => body.push_str("return sg_feq(*a, *b);"),
            Ty::Str => body.push_str("return sg_eq(sg_view(a), sg_view(b));"),
            // Two `shared` values are equal when what they point to is (`same` asks whether
            // they are one).
            Ty::Ptr(inner) | Ty::Shared(inner, _) => {
                let _ = write!(body, "return (*a == NULL) == (*b == NULL) && (*a == NULL || {}(*a, *b));", self.equaler(inner, span)?);
            }
            Ty::Nullable(inner) if is_option(ty) => {
                let _ = write!(body, "return a->has == b->has && (!a->has || {}(&a->value, &b->value));", self.equaler(inner, span)?);
            }
            Ty::Nullable(_) => unreachable!("a `T*?` has the name of the `T*`"),
            Ty::Struct(owner) | Ty::Enum(owner) if self.own_method(owner, "equals") => {
                let _ = write!(body, "return f_{}_equals(({ctype}*)a, ({ctype}*)b);", cname(owner));
            }
            Ty::Struct(owner) => {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                for field in &decl.fields {
                    let field_ty = self.written(&field.ty)?;
                    match copied(decl, field) {
                        true => {
                            let held = self.ctype(&field_ty, span)?;
                            let same = self.same_at(&field_ty, "fa", "fb", span)?;
                            let _ = write!(body, "{{ {held} fa = a->m_{0}, fb = b->m_{0}; if (!{same}) return false; }} ", field.name);
                        }
                        false => {
                            let _ = write!(body, "if (!{}) return false; ", self.same_at(&field_ty, &format!("a->m_{}", field.name), &format!("b->m_{}", field.name), span)?);
                        }
                    }
                }
                body.push_str("return true;");
            }
            Ty::Enum(_) | Ty::Result(..) => {
                let variants = self.variants(ty, span)?.expect("an enum or a `Result`");
                body.push_str("if (a->tag != b->tag) return false; switch (a->tag) {");
                for (index, fields) in variants.iter().enumerate() {
                    if fields.is_empty() {
                        continue;
                    }
                    let _ = write!(body, " case {index}:");
                    for (field, field_ty, _) in fields {
                        let _ = write!(body, " if (!{}) return false;", self.same_at(field_ty, &format!("a->u.v{index}.m_{field}"), &format!("b->u.v{index}.m_{field}"), span)?);
                    }
                    body.push_str(" break;");
                }
                body.push_str(" default: break; } return true;");
            }
            Ty::Array(item, length) => {
                let _ = write!(body, "for (int64_t i = 0; i < {length}; i++) if (!{}(&a->items[i], &b->items[i])) return false; return true;", self.equaler(item, span)?);
            }
            // Two lists are equal when they hold the same items, and two windows when they show
            // them, wherever those are kept.
            Ty::List(item) | Ty::Slice(item) => {
                let _ = write!(
                    body,
                    "if (a->len != b->len) return false; for (int64_t i = 0; i < a->len; i++) if (!{}) return false; return true;",
                    self.same_at(item, "a->ptr[i]", "b->ptr[i]", span)?
                );
            }
            // Two tables are equal when they hold the same, in whatever order.
            Ty::Map(_, value) => {
                let same = self.same_at(value, "a->entries[i].m_value", "b->entries[at].m_value", span)?;
                let _ = write!(
                    body,
                    "if (a->len != b->len) return false; for (int64_t i = 0; i < a->len; i++) {{ int64_t at = sg_find_{name}(b, sg_kof_{name}(&a->entries[i].m_key)); if (at < 0 || !{same}) return false; }} return true;"
                );
            }
            Ty::Set(_) => {
                let _ = write!(
                    body,
                    "if (a->len != b->len) return false; for (int64_t i = 0; i < a->len; i++) if (sg_find_{name}(b, sg_kof_{name}(&a->entries[i].m_key)) < 0) return false; return true;"
                );
            }
            other => return Err(not_yet(span, &format!("`==` on `{other}`"))),
        }
        // A struct with no fields, or an enum whose variants hold nothing, compares nothing.
        for side in ["b", "a"] {
            if !mentions(&body, side) {
                body.insert_str(0, &format!("(void){side}; "));
            }
        }
        let _ = writeln!(self.glue, "static bool {helper}({ctype} const* a, {ctype} const* b) {{ {body} }}");
        Ok(helper)
    }

    /// The helper that makes a copy of a value for `.clone()` made by the language (choice 1818):
    /// `static T sg_copy_<type>(T const* a)`. What owns nothing is copied as it is; a text, a list,
    /// a table, a `T*`, and the fields and the variants that own, are copied part by part; a
    /// `shared` value is one more owner, a `weak` one one more looker.
    fn cloner(&mut self, ty: &Ty, span: Span) -> Res<String> {
        if let Ty::Nullable(inner) = ty {
            if !is_option(ty) {
                return self.cloner(inner, span);
            }
        }
        let name = mangle(ty).ok_or_else(|| not_yet(span, &format!("`clone` of `{ty}`")))?;
        let helper = format!("sg_copy_{name}");
        let ctype = self.ctype(ty, span)?;
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let _ = writeln!(self.glue_protos, "static {ctype} {helper}({ctype} const* a);");
        let mut body = String::new();
        if !self.droppable(ty) && !self.clones_itself(ty) {
            body.push_str("return *a;");
        } else {
            match ty {
                Ty::Str => body.push_str("return sg_clone(sg_view(a));"),
                Ty::Shared(..) => {
                    let _ = write!(body, "return ({ctype})sg_rc_share((void*)*a);");
                }
                Ty::Weak(..) => {
                    let _ = write!(body, "return ({ctype})sg_rc_weaken((void*)*a);");
                }
                Ty::Ptr(inner) => {
                    let copy = self.copy_at(inner, "(*a)", span)?;
                    let _ = write!(body, "if (!*a) return NULL; return sg_new_{name}({copy});");
                }
                Ty::Nullable(inner) => {
                    let copy = self.copy_at(inner, "&a->value", span)?;
                    let _ = write!(body, "{ctype} out = *a; if (a->has) out.value = {copy}; return out;");
                }
                Ty::Struct(owner) | Ty::Enum(owner) if self.own_method(owner, "clone") => {
                    let _ = write!(body, "return f_{}_clone(({ctype}*)a);", cname(owner));
                }
                Ty::Struct(owner) => {
                    let decl: &'a StructDecl = self.structs[owner.as_str()];
                    let _ = write!(body, "{ctype} out = *a; ");
                    for field in &decl.fields {
                        let field_ty = self.written(&field.ty)?;
                        if self.droppable(&field_ty) || self.clones_itself(&field_ty) {
                            let copy = self.copy_at(&field_ty, &format!("&a->m_{}", field.name), span)?;
                            let _ = write!(body, "out.m_{} = {copy}; ", field.name);
                        }
                    }
                    body.push_str("return out;");
                }
                Ty::Enum(_) | Ty::Result(..) => {
                    let variants = self.variants(ty, span)?.expect("an enum or a `Result`");
                    let _ = write!(body, "{ctype} out = *a; switch (a->tag) {{");
                    for (index, fields) in variants.iter().enumerate() {
                        let mut case = String::new();
                        for (field, field_ty, _) in fields {
                            if self.droppable(field_ty) || self.clones_itself(field_ty) {
                                let copy = self.copy_at(field_ty, &format!("&a->u.v{index}.m_{field}"), span)?;
                                let _ = write!(case, " out.u.v{index}.m_{field} = {copy};");
                            }
                        }
                        if !case.is_empty() {
                            let _ = write!(body, " case {index}:{case} break;");
                        }
                    }
                    body.push_str(" default: break; } return out;");
                }
                Ty::List(item) => {
                    let copy = self.copy_at(item, "&a->ptr[i]", span)?;
                    let _ = write!(
                        body,
                        "{ctype} out = {{ 0 }}; if (a->len > 0) {{ out.ptr = sg_alloc((size_t)a->len * sizeof(*out.ptr), _Alignof(__typeof__(*out.ptr))); if (!out.ptr) abort(); for (int64_t i = 0; i < a->len; i++) out.ptr[i] = {copy}; out.len = out.cap = a->len; }} return out;"
                    );
                }
                Ty::Array(item, length) => {
                    let copy = self.copy_at(item, "&a->items[i]", span)?;
                    let _ = write!(body, "{ctype} out = *a; for (int64_t i = 0; i < {length}; i++) out.items[i] = {copy}; return out;");
                }
                Ty::Map(key, value) => {
                    let key_copy = self.copy_at(key, "&a->entries[i].m_key", span)?;
                    let value_copy = self.copy_at(value, "&a->entries[i].m_value", span)?;
                    let _ = write!(body, "{ctype} out = {{ 0 }}; for (int64_t i = 0; i < a->len; i++) sg_put_{name}(&out, {key_copy}, {value_copy}); return out;");
                }
                Ty::Set(key) => {
                    let key_copy = self.copy_at(key, "&a->entries[i].m_key", span)?;
                    let _ = write!(body, "{ctype} out = {{ 0 }}; for (int64_t i = 0; i < a->len; i++) sg_put_{name}(&out, {key_copy}); return out;");
                }
                other => return Err(not_yet(span, &format!("`clone` of `{other}`"))),
            }
        }
        let _ = writeln!(self.glue, "static {ctype} {helper}({ctype} const* a) {{ {body} }}");
        Ok(helper)
    }

    /// Whether a copy of a value of this type calls a `clone` the program wrote: its own, or one of
    /// what it holds.
    fn clones_itself(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(owner) | Ty::Enum(owner) if self.own_method(owner, "clone") => true,
            Ty::Struct(owner) => self.once("clones", owner, || {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                decl.fields.iter().any(|field| self.written(&field.ty).is_ok_and(|field_ty| self.clones_itself(&field_ty)))
            }),
            Ty::Ptr(inner) | Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) | Ty::Array(inner, _) => self.clones_itself(inner),
            Ty::Map(key, value) => self.clones_itself(key) || self.clones_itself(value),
            _ => false,
        }
    }

    /// A copy of the value at the pointer `at`, of the type `ty`: the value itself when it owns nothing.
    fn copy_at(&mut self, ty: &Ty, at: &str, span: Span) -> Res<String> {
        if !self.droppable(ty) && !self.clones_itself(ty) {
            return Ok(format!("(*{at})"));
        }
        Ok(format!("{}({at})", self.cloner(ty, span)?))
    }

    /// The pointer a `shared` or a `weak` value is (or a `T?` of one, or a borrow of one), only
    /// looked at: `share`, `weak` and `same` do not move it. Its type, behind the borrows.
    fn counted(&mut self, expr: &'a Expr) -> Res<(String, Ty)> {
        let of = expr.ty.strip_borrow().clone();
        let place = match expr.ty.is_borrow() && !expr.is_place() {
            true => format!("(*{})", self.value(expr)?),
            false => self.look(expr)?,
        };
        Ok((place, of))
    }

    /// A pointer to a value that is only looked at: `read x`, or a value kept for the statement.
    fn pointer(&mut self, expr: &'a Expr) -> Res<String> {
        // A window is not a pointer to its items: it is pointed at where it is kept.
        if expr.ty.is_borrow() && !expr.is_place() && !is_wide(&expr.ty) {
            return self.value(expr);
        }
        // What a field of a `packed` struct holds is looked at in a copy (see `address`).
        if self.in_packed(expr) {
            return self.address(expr);
        }
        Ok(format!("(&{})", self.look(expr)?))
    }

    /// The items an expression is, borrows or points at, as a window: where they are and how
    /// many. A window is given as it is; a list or an array gives a window onto all of it.
    fn window(&mut self, expr: &'a Expr) -> Res<String> {
        if is_window(&expr.ty) {
            return self.value(expr);
        }
        let mut core = expr.ty.strip_borrow();
        while let Some(inner) = pointee(core) {
            core = inner;
        }
        let (Ty::List(item) | Ty::Array(item, _)) = core else { return Err(not_yet(expr.span, &format!("a `{}` used as a slice", expr.ty))) };
        let slice = Ty::Slice(item.clone());
        let ctype = self.ctype(&slice, expr.span)?;
        let from = self.ctype(core, expr.span)?;
        let address = self.list_address(expr)?;
        match core {
            Ty::Array(_, length) => Ok(format!("(({ctype}){{ {address}->items, {length} }})")),
            _ => {
                let helper = format!("sg_all_{}", mangle(core).expect("it has a C type"));
                if self.made.insert(helper.clone()) {
                    let _ = writeln!(self.glue, "static inline {ctype} {helper}(const {from}* v) {{ return ({ctype}){{ v->ptr, v->len }}; }}");
                }
                Ok(format!("{helper}({address})"))
            }
        }
    }

    /// `data.indexOf(read part)` of bytes: where the run first lies, found by the search of a
    /// text, `sg_find` (choice 1843). The receiver, a list, an array or a slice, is looked at as a
    /// slice.
    fn find_run(&mut self, recv: &'a Expr, args: &'a [Expr], expr: &'a Expr) -> Res<String> {
        let bytes = Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
        let given = self.ctype(&bytes, expr.span)?;
        if self.made.insert("sg_find_run".to_string()) {
            let _ = writeln!(
                self.glue,
                "static inline int64_t sg_find_run({given} h, {given} n) {{ return sg_find((sg_str){{ h.ptr, h.len }}, (sg_str){{ n.ptr, n.len }}); }}"
            );
            self.sigs.insert("sg_find_run".to_string(), vec![bytes.clone()]);
        }
        let before = self.mark();
        let window = self.window(recv)?;
        let receiver = self.part(recv, &bytes, window, before);
        let called = self.call("sg_find_run".to_string(), Some(receiver), args, false, &Ty::Int(IntTy::Long))?;
        let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
        Ok(format!("({{ int64_t {temp} = {called}; (({ctype}){{ {temp} >= 0, {temp} }}); }})"))
    }

    /// Writes, once, the helpers of a window that are needed only where they are used: `get`
    /// (it gives a look at an item, or `null`) and the search behind `indexOf` and `contains`.
    fn window_helper(&mut self, slice: &Ty, what: &str, span: Span) -> Res<String> {
        let Ty::Slice(item) = slice else { unreachable!("only called for a slice") };
        let missing = || not_yet(span, &format!("`{what}` on a `{slice}`"));
        let name = mangle(slice).ok_or_else(missing)?;
        let helper = format!("sg_{what}_{name}");
        let (window, held) = (self.ctype(slice, span)?, self.ctype(item, span)?);
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        match what {
            "get" => {
                let option = Ty::Nullable(item.clone());
                if mangle(&option).is_none() {
                    return Err(missing());
                }
                let option_c = self.ctype(&option, span)?;
                let _ = match is_option(&option) {
                    // A look at the item where it is: a pointer to it, or none.
                    true => {
                        let lent_c = self.ctype(&Ty::Read(Box::new(option.clone())), span)?;
                        let at = if **item == Ty::Str { "sg_view(&v.ptr[at])" } else { "&v.ptr[at]" };
                        writeln!(
                            self.glue,
                            "static inline {lent_c} {helper}({window} v, int64_t at) {{ if ((uint64_t)at >= (uint64_t)v.len) return {}; return {at}; }}",
                            self.lent_none(&option)
                        )
                    }
                    false => writeln!(self.glue, "static inline {option_c} {helper}({window} v, int64_t at) {{ if ((uint64_t)at >= (uint64_t)v.len) return NULL; return v.ptr[at]; }}"),
                };
                self.sigs.insert(helper.clone(), vec![Ty::Int(IntTy::Nint)]);
            }
            // The position of the first item that is equal, or -1.
            "index" => {
                let (given, equal) = match &**item {
                    Ty::Int(_) | Ty::Bool | Ty::Char => (held.clone(), "v.ptr[i] == item".to_string()),
                    Ty::Float(_) => (held.clone(), "sg_feq(v.ptr[i], item)".to_string()),
                    Ty::Str => ("sg_str".to_string(), "sg_eq(sg_view(&v.ptr[i]), item)".to_string()),
                    // A list of borrows (1732) is given a borrow, and compares what they point at.
                    Ty::Read(_) => (held.clone(), self.same_at(item, "v.ptr[i]", "item", span)?),
                    _ => (format!("{held} const*"), format!("{}(&v.ptr[i], item)", self.equaler(item, span)?)),
                };
                // A byte is looked for by `memchr`, many at a time (a head of HTTP is read so).
                if matches!(&**item, Ty::Int(IntTy::Byte | IntTy::Sbyte)) {
                    let _ = writeln!(
                        self.glue,
                        "static inline int64_t {helper}({window} v, {given} item) {{ if (v.len <= 0) return -1; const {held}* p = memchr(v.ptr, (unsigned char)item, (size_t)v.len); return p ? (int64_t)(p - v.ptr) : -1; }}"
                    );
                } else {
                    let _ = writeln!(
                        self.glue,
                        "static inline int64_t {helper}({window} v, {given} item) {{ for (int64_t i = 0; i < v.len; i++) if ({equal}) return i; return -1; }}"
                    );
                }
                let key = if **item == Ty::Str { Ty::Read(item.clone()) } else { (**item).clone() };
                self.sigs.insert(helper.clone(), vec![key]);
            }
            // The items in order where they are, in the list or the array that the window
            // looks at; the same merge sort as a list's.
            "sort" => {
                let compare = self.item_compare(item, slice, span)?;
                let _ = writeln!(self.glue, "static void {helper}({window} v) {{ sg_sort(v.ptr, v.len, sizeof({held}), {compare}, NULL); }}");
                self.sigs.insert(helper.clone(), Vec::new());
            }
            "reverse" => {
                let _ = writeln!(
                    self.glue,
                    "static inline void {helper}({window} v) {{ for (int64_t i = 0, j = v.len - 1; i < j; i++, j--) {{ {held} item = v.ptr[i]; v.ptr[i] = v.ptr[j]; v.ptr[j] = item; }} }}"
                );
                self.sigs.insert(helper.clone(), Vec::new());
            }
            // The items are `ICopyable`, so a copy of their bytes is a copy of them; the two
            // windows may look at one place (choice 1609), so the bytes are moved as `memmove`
            // moves them.
            "copyFrom" => {
                let _ = writeln!(
                    self.glue,
                    "static inline void {helper}(const char* loc, {window} v, {window} from) {{ if (v.len != from.len) sg_panicf(loc, \"`copyFrom` is given %lld item(s) to copy over %lld\\n  the two have the same length: copy over a window of as many, `xs[a..a + n].copyFrom(ys)`\", (long long)from.len, (long long)v.len); \
                     if (v.len) memmove(v.ptr, from.ptr, (size_t)v.len * sizeof({held})); }}"
                );
                self.sigs.insert(helper.clone(), vec![Ty::Read(Box::new(slice.clone()))]);
            }
            // The first place whose item is not less than the value (`upper`: greater than it),
            // found by halving with one test of the order at each step; `binarySearch` gives it
            // if the item there is equal, and -1 otherwise. A list's are the same on its window.
            "bound" => {
                let (given, order) = match &**item {
                    Ty::Int(_) | Ty::Char => (held.clone(), "((v.ptr[i] > item) - (v.ptr[i] < item))".to_string()),
                    Ty::Float(_) => (held.clone(), "sg_fcmp(v.ptr[i], item)".to_string()),
                    Ty::Str => ("sg_str".to_string(), "sg_cmp(sg_view(&v.ptr[i]), item)".to_string()),
                    Ty::Read(_) => (held.clone(), format!("{}(&v.ptr[i], &item, NULL)", self.item_compare(item, slice, span)?)),
                    _ => (format!("{held} const*"), format!("{}(&v.ptr[i], item, NULL)", self.item_compare(item, slice, span)?)),
                };
                let _ = writeln!(
                    self.glue,
                    "static inline int64_t {helper}({window} v, {given} item, bool upper, bool equal) {{ int64_t low = 0, count = v.len; \
                     while (count > 0) {{ int64_t half = count / 2, i = low + half; int c = {order}; \
                     if (upper ? c <= 0 : c < 0) {{ low = i + 1; count -= half + 1; }} else count = half; }} \
                     if (!equal) return low; if (low == v.len) return -1; int64_t i = low; return {order} == 0 ? low : -1; }}"
                );
            }
            "binarySearch" | "lowerBound" | "upperBound" => {
                let bound = self.window_helper(slice, "bound", span)?;
                let given = match &**item {
                    Ty::Int(_) | Ty::Char | Ty::Float(_) | Ty::Read(_) => held.clone(),
                    Ty::Str => "sg_str".to_string(),
                    _ => format!("{held} const*"),
                };
                let (upper, equal) = (what == "upperBound", what == "binarySearch");
                let _ = writeln!(self.glue, "static inline int64_t {helper}({window} v, {given} item) {{ return {bound}(v, item, {upper}, {equal}); }}");
                let key = if **item == Ty::Str { Ty::Read(item.clone()) } else { (**item).clone() };
                self.sigs.insert(helper.clone(), vec![key]);
            }
            _ => unreachable!("the helpers are named here"),
        }
        Ok(helper)
    }

    /// The test `l op r` on two pointers to values of a struct, an enum, a `Result` or a list:
    /// `==` and `!=` by the helper of the type, the others by the `compare` the struct wrote.
    fn compared(&mut self, op: BinOp, ty: &Ty, l: &str, r: &str, span: Span) -> Res<String> {
        match (op, ty) {
            (BinOp::Eq, _) => Ok(format!("{}({l}, {r})", self.equaler(ty, span)?)),
            (BinOp::Ne, _) => Ok(format!("(!{}({l}, {r}))", self.equaler(ty, span)?)),
            // `compare` takes `read this`, a pointer that is not `const` in C; the sides may be
            // (`assert` keeps them so), and the method only reads them.
            (_, Ty::Struct(owner) | Ty::Enum(owner)) if self.own_method(owner, "compare") => {
                let held = self.ctype(ty, span)?;
                Ok(format!("(f_{}_compare(({held}*){l}, ({held}*){r}) {} 0)", cname(owner), op.symbol()))
            }
            // Two `shared` values are put in order as what they point to is.
            (_, Ty::Shared(inner, _)) => self.compared(op, inner, &format!("(*{l})"), &format!("(*{r})"), span),
            _ => Err(not_yet(span, &format!("`{}` on `{ty}`", op.symbol()))),
        }
    }

    /// The helper that hashes a key of this type on top of the hash `h` of what came before
    /// it, written once: a struct field after field, an enum its variant and what it carries.
    fn hasher(&mut self, ty: &Ty, span: Span) -> Res<String> {
        // A `T*?` has the name of the `T*`, whose helper hashes `null` too.
        if let Ty::Nullable(inner) = ty {
            if matches!(**inner, Ty::Ptr(_)) {
                return self.hasher(inner, span);
            }
        }
        let name = mangle(ty).ok_or_else(|| not_yet(span, &format!("a `{ty}` as a key")))?;
        let helper = format!("sg_hash_{name}");
        let ctype = self.ctype(ty, span)?;
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let _ = writeln!(self.glue_protos, "static uint64_t {helper}({ctype} const* v, uint64_t h);");
        let mut body = String::new();
        match ty {
            Ty::Int(_) | Ty::Bool | Ty::Char => body.push_str("return sg_hash_word(h, (uint64_t)*v);"),
            Ty::Str => body.push_str("return sg_hash_bytes(h, v->ptr, v->len);"),
            // What a `T*` owns, as `==` compares it; `null` for a `T*?`.
            Ty::Ptr(inner) => {
                let _ = write!(body, "return *v == NULL ? sg_hash_word(h, 0) : {}(*v, sg_hash_word(h, 1));", self.hasher(inner, span)?);
            }
            Ty::Nullable(inner) if is_option(ty) => {
                let _ = write!(body, "return v->has ? {}(&v->value, sg_hash_word(h, 1)) : sg_hash_word(h, 0);", self.hasher(inner, span)?);
            }
            Ty::Struct(owner) => {
                let decl: &'a StructDecl = self.structs[owner.as_str()];
                for field in &decl.fields {
                    let field_ty = self.written(&field.ty)?;
                    match copied(decl, field) {
                        true => {
                            let _ = write!(body, "{{ {} f = v->m_{}; h = {}(&f, h); }} ", self.ctype(&field_ty, span)?, field.name, self.hasher(&field_ty, span)?);
                        }
                        false => {
                            let _ = write!(body, "h = {}(&v->m_{}, h); ", self.hasher(&field_ty, span)?, field.name);
                        }
                    }
                }
                body.push_str("return h;");
            }
            Ty::Enum(_) => {
                let variants = self.variants(ty, span)?.expect("an enum");
                body.push_str("h = sg_hash_word(h, v->tag); switch (v->tag) {");
                for (index, fields) in variants.iter().enumerate().filter(|(_, fields)| !fields.is_empty()) {
                    let _ = write!(body, " case {index}:");
                    for (field, field_ty, _) in fields {
                        let _ = write!(body, " h = {}(&v->u.v{index}.m_{field}, h);", self.hasher(field_ty, span)?);
                    }
                    body.push_str(" break;");
                }
                body.push_str(" default: break; } return h;");
            }
            // A list is hashed as the window onto all of it, as it is looked up (choice 1853).
            Ty::List(item) => {
                let window = self.ctype(&Ty::Slice(item.clone()), span)?;
                let _ = write!(body, "return {}(({window}){{ v->ptr, v->len }}, h);", self.window_hasher(item, span)?);
            }
            other => return Err(not_yet(span, &format!("a `{other}` as a key"))),
        }
        let _ = writeln!(self.glue, "static uint64_t {helper}({ctype} const* v, uint64_t h) {{ {body} }}");
        Ok(helper)
    }

    /// The helper that hashes the items a window shows, on top of `h`: bytes as text is hashed,
    /// other items one by one after their number, so that the key of a list is the same
    /// whether it is the list or a slice of a buffer that holds the same items.
    fn window_hasher(&mut self, item: &Ty, span: Span) -> Res<String> {
        let slice = Ty::Slice(Box::new(item.clone()));
        let name = mangle(&slice).ok_or_else(|| not_yet(span, &format!("a `List<{item}>` as a key")))?;
        let helper = format!("sg_hash_{name}");
        let window = self.ctype(&slice, span)?;
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let body = match item {
            Ty::Int(IntTy::Byte) => "return sg_hash_bytes(h, (const uint8_t*)v.ptr, v.len);".to_string(),
            _ => format!("h = sg_hash_word(h, (uint64_t)v.len); for (int64_t i = 0; i < v.len; i++) h = {}(&v.ptr[i], h); return h;", self.hasher(item, span)?),
        };
        let _ = writeln!(self.glue_protos, "static uint64_t {helper}({window} v, uint64_t h);");
        let _ = writeln!(self.glue, "static uint64_t {helper}({window} v, uint64_t h) {{ {body} }}");
        Ok(helper)
    }

    /// A key as a table takes it to look something up: a number as it is, text as a look at
    /// it, anything else through a pointer.
    fn key(&mut self, table: &Ty, arg: &'a Expr) -> Res<String> {
        let (Ty::Map(key, _) | Ty::Set(key)) = table else { unreachable!("only called for a table") };
        match &**key {
            Ty::Int(_) | Ty::Bool | Ty::Char => self.value(arg),
            Ty::Str => self.view(arg),
            Ty::List(_) => self.window(arg),
            _ => self.pointer(arg),
        }
    }

    /// A search of items for one that is looked at where it is (`pointer`): the items first,
    /// then the one searched for (see `in_order`).
    fn by_pointer(&mut self, helper: &str, receiver: Part, arg: &'a Expr, item: &Ty) -> Res<String> {
        let before = self.mark();
        let value = self.pointer(arg)?;
        let part = self.part(arg, &Ty::Read(Box::new(item.clone())), value, before);
        let (values, names) = self.in_order(vec![receiver, part])?;
        Ok(sequence(&names, format!("{helper}({}, {})", values[0], values[1])))
    }

    /// The key a method of a table is given, as one of the values of the call (see `key`).
    fn key_part(&mut self, table: &Ty, arg: &'a Expr) -> Res<Part> {
        let (Ty::Map(key, _) | Ty::Set(key)) = table else { unreachable!("only called for a table") };
        let before = self.mark();
        let value = self.key(table, arg)?;
        let ty = match &**key {
            Ty::Int(_) | Ty::Bool | Ty::Char => (**key).clone(),
            Ty::List(item) => Ty::Read(Box::new(Ty::Slice(item.clone()))),
            _ => Ty::Read(key.clone()),
        };
        Ok(self.part(arg, &ty, value, before))
    }

    /// Writes, once, the helpers of a table that give a `V?` (`get` and `remove` of a map) and
    /// the one that needs a copy of the key (`getOrAdd`).
    fn table_helper(&mut self, table: &Ty, what: &str, span: Span) -> Res<String> {
        let Ty::Map(key, value) = table else { return Err(not_yet(span, &format!("`{what}` on a `{table}`"))) };
        let name = mangle(table).ok_or_else(|| not_yet(span, &format!("the type `{table}`")))?;
        let helper = format!("sg_{what}_{name}");
        let (key_c, value_c) = (self.ctype(key, span)?, self.ctype(value, span)?);
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let given = match &**key {
            Ty::Int(_) | Ty::Bool | Ty::Char => key_c.clone(),
            Ty::Str => "sg_str".to_string(),
            Ty::List(item) => self.ctype(&Ty::Slice(item.clone()), span)?,
            _ => format!("{key_c} const*"),
        };
        if what == "getOrAdd" {
            // The key is only lent; if it has to be kept, the table keeps a copy.
            let copy = match &**key {
                Ty::Int(_) | Ty::Bool | Ty::Char => "key".to_string(),
                Ty::Str => "sg_clone(key)".to_string(),
                // A list of its own, made of the items the window shows.
                Ty::List(item) => {
                    let each = self.copy_at(item, "&key.ptr[i]", span)?;
                    format!(
                        "({{ {key_c} copy = {{ NULL, 0, 0 }}; if (key.len > 0) {{ copy.ptr = sg_reserve(copy.ptr, &copy.cap, key.len, sizeof *copy.ptr, _Alignof(__typeof__(*copy.ptr))); \
                         for (int64_t i = 0; i < key.len; i++) copy.ptr[i] = {each}; copy.len = key.len; }} copy; }})"
                    )
                }
                other if !self.droppable(other) => "*key".to_string(),
                other => return Err(not_yet(span, &format!("`getOrAdd` with a key of the type `{other}`"))),
            };
            let drop = if self.droppable(value) { self.drop_of(value, "value") } else { String::new() };
            let _ = writeln!(
                self.glue,
                "static inline {value_c}* {helper}(sg_{name}* m, {given} key, {value_c} value) {{ int64_t entry = sg_find_{name}(m, key); \
                 if (entry >= 0) {{ {drop} return &m->entries[entry].m_value; }} sg_put_{name}(m, {copy}, value); return &m->entries[m->len - 1].m_value; }}"
            );
            return Ok(helper);
        }
        let option = Ty::Nullable(value.clone());
        if mangle(&option).is_none() {
            return Err(not_yet(span, &format!("`{what}` on a `{table}`")));
        }
        let option_c = self.ctype(&option, span)?;
        let (some, none) = match is_option(&option) {
            true => (format!("({option_c}){{ true, m->entries[entry].m_value }}"), format!("({option_c}){{ false }}")),
            false => ("m->entries[entry].m_value".to_string(), "NULL".to_string()),
        };
        // The key is freed once the entry is out: taking it out reads the key.
        let drop_key = if self.droppable(key) { self.drop_of(key, "gone") } else { String::new() };
        let _ = match what {
            // A look at the value: the map still owns it.
            // A look at the value where it is: a pointer to it, or none.
            "get" if is_option(&option) => {
                let lent_c = self.ctype(&Ty::Read(Box::new(option.clone())), span)?;
                let at = if **value == Ty::Str { "sg_view(&m->entries[entry].m_value)" } else { "&m->entries[entry].m_value" };
                writeln!(
                    self.glue,
                    "static inline {lent_c} {helper}(const sg_{name}* m, {given} key) {{ int64_t entry = sg_find_{name}(m, key); if (entry < 0) return {}; return {at}; }}",
                    self.lent_none(&option)
                )
            }
            "get" => writeln!(
                self.glue,
                "static inline {option_c} {helper}(const sg_{name}* m, {given} key) {{ int64_t entry = sg_find_{name}(m, key); if (entry < 0) return {none}; return {some}; }}"
            ),
            _ => writeln!(
                self.glue,
                "static inline {option_c} {helper}(sg_{name}* m, {given} key) {{ int64_t entry = sg_find_{name}(m, key); if (entry < 0) return {none}; \
                 {option_c} out = {some}; {key_c} gone = m->entries[entry].m_key; sg_take_{name}(m, entry); {drop_key} (void)gone; return out; }}"
            ),
        };
        Ok(helper)
    }

    /// Writes, once, the helpers of a list that are needed only where they are used: `get`
    /// and `removeLast` (they give a `T?`), and searching and sorting for the items that can
    /// be compared here (integers, `bool` and text). `what`: the helper asked for.
    fn list_helper(&mut self, list: &Ty, what: &str, span: Span) -> Res<String> {
        let Ty::List(item) = list else { unreachable!("only called for a list") };
        let missing = || not_yet(span, &format!("`{what}` on a `{list}`"));
        let name = mangle(list).ok_or_else(missing)?;
        let helper = format!("sg_{what}_{name}");
        let (list_c, held) = (self.ctype(list, span)?, self.ctype(item, span)?);
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let nint = Ty::Int(IntTy::Nint);
        match what {
            // On a list of borrows (1732) the borrow itself, or none: a `read T?`.
            "get" | "pop" if matches!(**item, Ty::Read(_)) => {
                let option = Ty::Nullable(Box::new(item.strip_borrow().clone()));
                let lent_c = self.ctype(&Ty::Read(Box::new(option.clone())), span)?;
                let none = self.lent_none(&option);
                let _ = match what {
                    "get" => writeln!(self.glue, "static inline {lent_c} {helper}(const {list_c}* v, int64_t at) {{ if ((uint64_t)at >= (uint64_t)v->len) return {none}; return v->ptr[at]; }}"),
                    _ => writeln!(self.glue, "static inline {lent_c} {helper}({list_c}* v) {{ if (v->len == 0) return {none}; v->len--; return v->ptr[v->len]; }}"),
                };
                self.sigs.insert(helper.clone(), if what == "get" { vec![nint] } else { Vec::new() });
            }
            "get" | "pop" => {
                let option = Ty::Nullable(item.clone());
                if mangle(&option).is_none() {
                    return Err(missing());
                }
                let option_c = self.ctype(&option, span)?;
                let (some, none) = match is_option(&option) {
                    true => (format!("({option_c}){{ true, {{}} }}"), format!("({option_c}){{ false }}")),
                    false => ("{}".to_string(), "NULL".to_string()),
                };
                let _ = match what {
                    // What is given is a look at the item where it is: a pointer to it, or none.
                    "get" if is_option(&option) => {
                        let lent_c = self.ctype(&Ty::Read(Box::new(option.clone())), span)?;
                        let at = if **item == Ty::Str { "sg_view(&v->ptr[at])" } else { "&v->ptr[at]" };
                        writeln!(
                            self.glue,
                            "static inline {lent_c} {helper}(const {list_c}* v, int64_t at) {{ if ((uint64_t)at >= (uint64_t)v->len) return {}; return {at}; }}",
                            self.lent_none(&option)
                        )
                    }
                    "get" => writeln!(
                        self.glue,
                        "static inline {option_c} {helper}(const {list_c}* v, int64_t at) {{ if ((uint64_t)at >= (uint64_t)v->len) return {none}; return {}; }}",
                        some.replace("{}", "v->ptr[at]")
                    ),
                    _ => writeln!(
                        self.glue,
                        "static inline {option_c} {helper}({list_c}* v) {{ if (v->len == 0) return {none}; v->len--; return {}; }}",
                        some.replace("{}", "v->ptr[v->len]")
                    ),
                };
                self.sigs.insert(helper.clone(), if what == "get" { vec![nint] } else { Vec::new() });
            }
            // The position of the first item that is equal, or -1.
            "index" => {
                let (given, equal) = match &**item {
                    Ty::Int(_) | Ty::Bool | Ty::Char => (held.clone(), "v->ptr[i] == item".to_string()),
                    Ty::Float(_) => (held.clone(), "sg_feq(v->ptr[i], item)".to_string()),
                    Ty::Str => ("sg_str".to_string(), "sg_eq(sg_view(&v->ptr[i]), item)".to_string()),
                    // A list of borrows (1732) is given a borrow, and compares what they point at.
                    Ty::Read(_) => (held.clone(), self.same_at(item, "v->ptr[i]", "item", span)?),
                    // Any other item is compared through a pointer, by the helper of its type.
                    _ => (format!("{held} const*"), format!("{}(&v->ptr[i], item)", self.equaler(item, span)?)),
                };
                if matches!(&**item, Ty::Int(IntTy::Byte | IntTy::Sbyte)) {
                    let _ = writeln!(
                        self.glue,
                        "static inline int64_t {helper}(const {list_c}* v, {given} item) {{ if (v->len <= 0) return -1; const {held}* p = memchr(v->ptr, (unsigned char)item, (size_t)v->len); return p ? (int64_t)(p - v->ptr) : -1; }}"
                    );
                } else {
                    let _ = writeln!(
                        self.glue,
                        "static inline int64_t {helper}(const {list_c}* v, {given} item) {{ for (int64_t i = 0; i < v->len; i++) if ({equal}) return i; return -1; }}"
                    );
                }
                let key = if **item == Ty::Str { Ty::Read(item.clone()) } else { (**item).clone() };
                self.sigs.insert(helper.clone(), vec![key]);
            }
            "sort" => {
                let compare = self.item_compare(item, list, span)?;
                let _ = writeln!(
                    self.glue,
                    "static void {helper}({list_c}* v) {{ sg_sort(v->ptr, v->len, sizeof({held}), {compare}, NULL); }}"
                );
                self.sigs.insert(helper.clone(), Vec::new());
            }
            // The items are `ICopyable`, so a copy of their bytes is a copy of them; the checker
            // has seen that they do not lie in the list itself.
            // `<= 0`, though a window is never shorter: GCC then knows the length of the copy is
            // not negative (it refused `Memory.view`'s, checked when the program runs).
            "addAll" => {
                let slice = Ty::Slice(item.clone());
                let window = self.ctype(&slice, span)?;
                let _ = writeln!(
                    self.glue,
                    "static inline void {helper}({list_c}* v, {window} items) {{ if (items.len <= 0) return; \
                     if (items.len > v->cap - v->len) v->ptr = sg_reserve(v->ptr, &v->cap, v->len + items.len, sizeof({held}), _Alignof({held})); \
                     memcpy(v->ptr + v->len, items.ptr, (size_t)items.len * sizeof({held})); v->len += items.len; }}"
                );
                self.sigs.insert(helper.clone(), vec![Ty::Read(Box::new(slice))]);
            }
            _ => unreachable!("the helpers are named here"),
        }
        Ok(helper)
    }

    /// The function `sg_sort` compares two items of this type with, written once.
    fn item_compare(&mut self, item: &Ty, holder: &Ty, span: Span) -> Res<String> {
        let name = mangle(item).ok_or_else(|| not_yet(span, &format!("putting the items of a `{holder}` in order")))?;
        let helper = format!("sg_order_{name}");
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let held = self.ctype(item, span)?;
        let compare = match item {
            Ty::Int(_) | Ty::Char => format!("{held} x = *(const {held}*)a, y = *(const {held}*)b; return (x > y) - (x < y);"),
            Ty::Float(_) => format!("return sg_fcmp(*(const {held}*)a, *(const {held}*)b);"),
            Ty::Str => "return sg_cmp(sg_view((const sg_string*)a), sg_view((const sg_string*)b));".to_string(),
            Ty::Struct(owner) | Ty::Enum(owner) if self.own_method(owner, "compare") => format!("return f_{}_compare(({held}*)a, ({held}*)b);", cname(owner)),
            // A list of borrows (1732) is put in the order of what its items point at.
            _ if is_text_view(item) => "return sg_cmp(*(const sg_str*)a, *(const sg_str*)b);".to_string(),
            Ty::Read(inner) => format!("return {}(*(const void* const*)a, *(const void* const*)b, NULL);", self.item_compare(inner, holder, span)?),
            _ => return Err(not_yet(span, &format!("putting the items of a `{holder}` in order"))),
        };
        let _ = writeln!(self.glue, "static int {helper}(const void* a, const void* b, const void* by) {{ (void)by; {compare} }}");
        Ok(helper)
    }

    /// An item of a list, an array or a window, at the pointer `at`, as the function of `sortBy`
    /// or of a search by a function takes it (`param`): copied when it can be, lent otherwise.
    fn item_given(&mut self, item: &Ty, param: &Ty, at: &str, span: Span) -> Res<String> {
        let held = self.ctype(item, span)?;
        if param == item {
            return Ok(format!("(*(const {held}*)({at}))"));
        }
        if *item == Ty::Str {
            return Ok(format!("sg_view((const sg_string*)({at}))"));
        }
        if is_option(item) {
            return self.lend(&format!("(({held}*)({at}))"), item, span);
        }
        Ok(format!("(({held}*)({at}))"))
    }

    /// The function `sg_sort` compares two items with for `sortBy` (2438): the function of the
    /// program itself when it is named there, so that the C compiler can put it in place as it
    /// puts a `compare`; a function value is reached through `by`, a pointer to it.
    fn by_compare(&mut self, item: &Ty, holder: &Ty, func: &Ty, named: Option<&str>, span: Span) -> Res<String> {
        let missing = || not_yet(span, &format!("putting the items of a `{holder}` in order"));
        let Ty::Func(params, _) = func else { unreachable!("the checker gives `sortBy` a function") };
        let item_name = mangle(item).ok_or_else(missing)?;
        let (helper, callee) = match named {
            Some(name) => (format!("sg_by_{}_{item_name}", cname(name)), format!("f_{}", cname(name))),
            None => {
                let func_c = self.ctype(func, span)?;
                (format!("sg_byv_{}_{item_name}", mangle(func).ok_or_else(missing)?), format!("(*(const {func_c}*)by)"))
            }
        };
        if !self.made.insert(helper.clone()) {
            return Ok(helper);
        }
        let (a, b) = (self.item_given(item, &params[0], "a", span)?, self.item_given(item, &params[1], "b", span)?);
        let _ = writeln!(self.glue, "static int {helper}(const void* a, const void* b, const void* by) {{ (void)by; return {callee}({a}, {b}); }}");
        Ok(helper)
    }

    /// `sortBy(f)` on a window: the items in order where they are, by `f` (2438).
    fn sort_by_helper(&mut self, slice: &Ty, func: &Ty, named: Option<&str>, span: Span) -> Res<String> {
        let Ty::Slice(item) = slice else { unreachable!("only called for a slice") };
        let missing = || not_yet(span, &format!("`sortBy` on a `{slice}`"));
        let window_name = mangle(slice).ok_or_else(missing)?;
        let compare = self.by_compare(item, slice, func, named, span)?;
        let helper = format!("sg_sortby_{window_name}_{compare}");
        let (window, held, func_c) = (self.ctype(slice, span)?, self.ctype(item, span)?, self.ctype(func, span)?);
        if self.made.insert(helper.clone()) {
            match named {
                Some(_) => {
                    let _ = writeln!(self.glue, "static void {helper}({window} v) {{ sg_sort(v.ptr, v.len, sizeof({held}), {compare}, NULL); }}");
                }
                None => {
                    let _ = writeln!(self.glue, "static void {helper}({window} v, {func_c} f) {{ sg_sort(v.ptr, v.len, sizeof({held}), {compare}, &f); }}");
                }
            }
        }
        self.sigs.insert(helper.clone(), if named.is_some() { Vec::new() } else { vec![func.clone()] });
        Ok(helper)
    }

    /// `binarySearchBy`, `lowerBoundBy` and `upperBoundBy` of `(key, f)` on a window (2439,
    /// 2440): the steps of `binarySearch` and the others, each comparison `f(item, key)`. The
    /// helper is `inline`, so a function named at the call is called as itself.
    fn bound_by_helper(&mut self, slice: &Ty, func: &Ty, what: &str, span: Span) -> Res<String> {
        let Ty::Slice(item) = slice else { unreachable!("only called for a slice") };
        let Ty::Func(params, _) = func else { unreachable!("the checker gives the search a function") };
        let missing = || not_yet(span, &format!("`{what}` on a `{slice}`"));
        let base = format!("{}_{}", mangle(slice).ok_or_else(missing)?, mangle(func).ok_or_else(missing)?);
        let (window, func_c, key_c) = (self.ctype(slice, span)?, self.ctype(func, span)?, self.ctype(&params[1], span)?);
        let bound = format!("sg_boundby_{base}");
        if self.made.insert(bound.clone()) {
            let at = self.item_given(item, &params[0], "&v.ptr[i]", span)?;
            let _ = writeln!(
                self.glue,
                "static inline int64_t {bound}({window} v, {key_c} key, {func_c} f, bool upper, bool equal) {{ int64_t low = 0, count = v.len; \
                 while (count > 0) {{ int64_t half = count / 2, i = low + half; int c = f({at}, key); \
                 if (upper ? c <= 0 : c < 0) {{ low = i + 1; count -= half + 1; }} else count = half; }} \
                 if (!equal) return low; if (low == v.len) return -1; int64_t i = low; return f({at}, key) == 0 ? low : -1; }}"
            );
        }
        let helper = format!("sg_{what}_{base}");
        if self.made.insert(helper.clone()) {
            let (upper, equal) = (what == "upperBoundBy", what == "binarySearchBy");
            let _ = writeln!(self.glue, "static inline int64_t {helper}({window} v, {key_c} key, {func_c} f) {{ return {bound}(v, key, f, {upper}, {equal}); }}");
        }
        self.sigs.insert(helper.clone(), vec![params[1].clone(), func.clone()]);
        Ok(helper)
    }

    /// A pointer to the list, the table or the array that `recv` is, borrows or points at.
    /// What a `for` that lends the items goes over, as `list_address`; a `shared` value that
    /// owns them and is handed to the loop (`for word in words`) is kept beside the statement
    /// and let go when the loop ends.
    fn loop_address(&mut self, iter: &'a Expr) -> Res<String> {
        // A `shared checked` one is opened for the loop once it is kept.
        let (owner, how) = match &iter.kind {
            ExprKind::Open { inner, how } => (&**inner, Some(*how)),
            _ => (iter, None),
        };
        if !(owner.moved && matches!(owner.ty, Ty::Shared(..))) {
            return self.list_address(iter);
        }
        let (value, ctype, temp) = (self.value(owner)?, self.ctype(&owner.ty, owner.span)?, self.temp());
        self.pre.push(format!("{ctype} {temp} = {value};"));
        self.post.push(self.drop_of(&owner.ty, &temp));
        Ok(match how.and_then(|how| self.opening(&temp, how, owner)) {
            Some(open) => format!("({open}, {temp})"),
            None => temp,
        })
    }

    /// The names the helpers of a type of an end of a channel have, which are the runtime's.
    fn chan_names(&mut self, ty: &Ty) {
        self.made.insert("chan".to_string());
        self.made.insert("tasks".to_string());
        let Some(name) = mangle(ty) else { return };
        if !self.made.insert(name.clone()) {
            return;
        }
        let drop = if matches!(ty, Ty::Sender(_)) { "sg_chan_drop_sender" } else { "sg_chan_drop_receiver" };
        let _ = writeln!(self.glue_protos, "#define sg_drop_{name} {drop}\n#define sg_move_{name} sg_chan_move");
    }

    /// What drops an item left in a channel of `item`, as a C function of a `void*`: `NULL` for
    /// an item that owns nothing.
    fn chan_item_drop(&mut self, item: &Ty) -> String {
        if !self.droppable(item) {
            return "NULL".to_string();
        }
        let name = format!("sg_chan_item_{}", mangle(item).expect("an item of a channel has a C type"));
        if self.made.insert(name.clone()) {
            let held = self.ctype(item, Span::new(0, 0)).expect("the type of the item is known");
            let _ = writeln!(self.glue_protos, "static void {name}(void* p);");
            let _ = writeln!(self.glue, "static void {name}(void* p) {{ {} }}", self.drop_of(item, &format!("(*({held}*)p)")));
        }
        name
    }

    /// What a send or a receive gives, from how it went (`gave`: 1, 0, or -1 for a cancel) and
    /// the item received into `slot`: a `bool` or a `T?`, in a `Result` when a token is given.
    fn chan_gives(&mut self, call: ChanCall, told: bool, item: &Ty, gave: &str, slot: &str, span: Span) -> Res<String> {
        let plain = match call {
            ChanCall::Send => Ty::Bool,
            _ => Ty::Nullable(Box::new(item.clone())),
        };
        let plain_c = self.ctype(&plain, span)?;
        let value = match call {
            ChanCall::Send => format!("(({gave}) == 1)"),
            _ if is_option(&plain) => format!("(({gave}) == 1 ? ({plain_c}){{ .has = true, .value = {slot} }} : ({plain_c}){{ .has = false }})"),
            _ => format!("(({gave}) == 1 ? {slot} : NULL)"),
        };
        if !told {
            return Ok(value);
        }
        let gives = self.ctype(&Ty::Result(Box::new(plain), Box::new(Ty::Struct("std.Cancelled".to_string()))), span)?;
        Ok(format!("(({gave}) < 0 ? ({gives}){{ .tag = 1 }} : ({gives}){{ .tag = 0, .u.v0 = {{ {value} }} }})"))
    }

    /// The methods of the ends of a channel in code that is not async: a send or a receive
    /// waits on this thread.
    fn chan_call(&mut self, call: ChanCall, told: bool, recv: &'a Expr, args: &'a [Expr], expr: &'a Expr) -> Res<String> {
        let address = self.list_address(recv)?;
        let after = self.pre.len();
        let chan = format!("(*{address})");
        let (Ty::Channel(item) | Ty::Sender(item)) = chan_end(&recv.ty) else { unreachable!("the checker calls these on an end of a channel") };
        match call {
            ChanCall::Sender => return Ok(format!("sg_chan_more({chan}, true)")),
            ChanCall::Clone => return Ok(format!("sg_chan_more({chan}, {})", matches!(chan_end(&recv.ty), Ty::Sender(_)))),
            _ => {}
        }
        let held = self.ctype(&item, expr.span)?;
        let sends = call == ChanCall::Send;
        // The value sent is computed before the token, as it is written before it.
        let sent = match sends {
            true => Some(self.value_as(&args[0], &item)?),
            false => None,
        };
        let token = match told {
            true => format!("(*{})", self.value(&args[usize::from(sends)])?),
            false => "NULL".to_string(),
        };
        let (slot, gave, loc) = (self.temp(), self.temp(), self.loc(expr.span));
        let start = match sent {
            // The end of the channel is found before the value is computed.
            Some(value) => {
                let end = format!("{}*", self.ctype(&chan_end(&recv.ty), recv.span)?);
                let address = self.receiver_first(&end, address, after);
                format!("{end} {slot}c = {address}; {held} {slot} = {value}; int {gave} = sg_chan_send(*{slot}c, &{slot}, {token}, {loc});")
            }
            None => format!("{held} {slot}; int {gave} = sg_chan_receive({chan}, &{slot}, {token}, {loc});"),
        };
        let gives = self.chan_gives(call, told, &item, &gave, &slot, expr.span)?;
        Ok(format!("({{ {start} {gives}; }})"))
    }

    /// Whether a place lies in a field of a `packed` struct: the field, an item of an array
    /// in it, or a field of a struct in it.
    fn in_packed(&self, place: &Expr) -> bool {
        match &place.kind {
            ExprKind::Field { recv, .. } => {
                let mut owner = recv.ty.strip_borrow();
                while let Ty::Ptr(inner) = owner {
                    owner = inner;
                }
                let packed = matches!(owner, Ty::Struct(name) if self.structs.get(name.as_str()).is_some_and(|decl| decl.layout.packed.is_some()));
                packed || self.in_packed(recv)
            }
            ExprKind::Index { recv, kind: IndexKind::Array, .. } => matches!(recv.ty, Ty::Array(..)) && self.in_packed(recv),
            _ => false,
        }
    }

    fn list_address(&mut self, recv: &'a Expr) -> Res<String> {
        let mut boxes = 0;
        let mut behind = recv.ty.strip_borrow();
        while let Some(inner) = pointee(behind) {
            (behind, boxes) = (inner, boxes + 1);
        }
        let mut address = match recv.is_place() {
            true => self.address(recv)?,
            false if recv.ty.is_borrow() => self.value(recv)?,
            false => format!("(&{})", self.look(recv)?),
        };
        for _ in 0..boxes {
            address = format!("(*{address})");
        }
        Ok(address)
    }

    fn struct_decl(&mut self, decl: &'a StructDecl, done: &mut Vec<&'a str>) -> Res<()> {
        if done.contains(&decl.name.as_str()) {
            return Ok(());
        }
        done.push(&decl.name);
        // A type of C is only pointed at: its struct stays incomplete.
        if decl.opaque {
            return Ok(());
        }
        let name = &cname(&decl.name);
        let (mut fields, mut drops, mut forgets) = (String::new(), String::new(), String::new());
        // The drop that counts how deep it is and the parts of its step, for a struct that holds
        // itself (`deep`).
        let (mut deep_drops, mut steps) = (String::new(), Vec::new());
        // A field that borrows is a pointer (or, for text, a pointer and a length) to what
        // someone else owns: it is never freed here. The checker has seen that it does not
        // outlive its owner.
        // `uint _ : 4`: bits C leaves empty, before the field they are written in front of.
        let mut gaps: Vec<(usize, String)> = Vec::new();
        for gap in &decl.layout.gaps {
            let ty = self.written(&gap.ty)?;
            gaps.push((gap.before, format!("    {} : {};\n", self.ctype(&ty, gap.ty.span)?, gap.bits)));
        }
        let gaps_before = |at: usize| gaps.iter().filter(|(before, _)| *before == at).map(|(_, text)| text.as_str()).collect::<String>();
        for (position, field) in decl.fields.iter().enumerate() {
            let ty = self.written(&field.ty)?;
            let mut held = Vec::new();
            held_types(&ty, &mut held);
            for inner in held {
                self.type_decl(inner, done)?;
            }
            fields.push_str(&gaps_before(position));
            // `align(16)` on a field (choice 2374); C takes the largest of several `_Alignas`.
            let aligned = field.align.map(|(align, _)| format!("_Alignas({align}) ")).unwrap_or_default();
            match field.bits {
                Some((width, _)) => {
                    let _ = writeln!(fields, "    {} m_{} : {width};", self.ctype(&ty, field.ty.span)?, field.name);
                }
                // An atomic value is aligned to its size, where its type may be aligned to less.
                None if matches!(ty, Ty::Atomic(_)) => {
                    let ctype = self.ctype(&ty, field.ty.span)?;
                    let _ = writeln!(fields, "    {aligned}_Alignas(sizeof({ctype})) {ctype} m_{};", field.name);
                }
                None => {
                    let _ = writeln!(fields, "    {aligned}{} m_{};", self.ctype(&ty, field.ty.span)?, field.name);
                }
            }
            if self.droppable(&ty) {
                let place = format!("v->m_{}", field.name);
                let _ = writeln!(drops, "    {}", self.drop_of(&ty, &place));
                let _ = writeln!(deep_drops, "    {}", self.drop_deeper(&ty, &place));
                steps.push(self.step_part(&ty, &place));
                let _ = writeln!(forgets, "    (void){};", self.move_of(&ty, &place));
            }
        }
        // An `IDisposable` value knows whether it was moved out of its place, which then holds
        // nothing to dispose of: a value is made with the byte at 0, so every way of making one
        // gives a live value.
        if decl.disposable() {
            let _ = writeln!(fields, "    uint8_t sg_gone;");
            // A `dispose` left out of the C (one that needs what this system does not run yet)
            // has no value to run on: nothing makes one there.
            let call = match self.left_out.contains(&format!("{}.dispose", decl.name)) {
                true => String::new(),
                false => format!("    f_{name}_dispose(v);\n"),
            };
            drops.insert_str(0, &format!("    if (v->sg_gone) return;\n    v->sg_gone = 1;\n{call}"));
            deep_drops.insert_str(0, &format!("    if (v->sg_gone) return;\n    v->sg_gone = 1;\n{call}"));
            steps.insert(0, (false, format!("if (v->sg_gone) return SG_DEEP_DONE; v->sg_gone = 1; {} ", call.trim())));
            let _ = writeln!(forgets, "    v->sg_gone = 1;");
        }
        fields.push_str(&gaps_before(decl.fields.len()));
        // A struct with no fields holds one byte, as in C++ (C has no such struct; GCC and Clang
        // give it the size 0, which a list of them divided by): `Memory.sizeOf` is 1, in the
        // interpreter too (`raw::shape_for`), and C and C++ lay out a struct that holds it alike
        // (choice 1335).
        if fields.is_empty() {
            fields.push_str("    char sg_empty;\n");
        }
        // A union, `align(N)` and `packed`, as every compiler of C reads them.
        let kind = if decl.layout.union { "union" } else { "struct" };
        let aligned = decl.layout.align.map(|(align, _)| format!(" SG_ALIGNED({align})")).unwrap_or_default();
        match decl.layout.packed {
            Some((pack, _)) => {
                let _ = writeln!(self.types, "#pragma pack(push, {pack})\n{kind}{aligned} S_{name} {{\n{fields}}};\n#pragma pack(pop)");
            }
            None => {
                let _ = writeln!(self.types, "{kind}{aligned} S_{name} {{\n{fields}}};");
            }
        }
        // What frees the struct, and what takes it out of a place and leaves that place empty.
        let ty = Ty::Struct(decl.name.clone());
        if self.deep(&ty) {
            self.deep_protos(&format!("S_{name}"), &format!("S_{name}"), false, "SG_DEEP_PART");
            let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_S_{name}(S_{name}* v, int d) {{\n{deep_drops}}}");
            let _ = writeln!(self.glue, "static sg_deep_next sg_step_S_{name}(sg_deep* s, void* p, int64_t i) {{ (void)s; S_{name}* v = p; {} return SG_DEEP_DONE; }}", staged(&format!("sg_step_S_{name}"), &steps));
            drops = format!("    sg_dropd_S_{name}(v, 0);\n");
        }
        if !drops.is_empty() {
            let _ = writeln!(self.glue_protos, "static inline void sg_drop_S_{name}(S_{name}* v);\nstatic inline S_{name} sg_move_S_{name}(S_{name}* v);");
            let _ = writeln!(self.glue, "static inline void sg_drop_S_{name}(S_{name}* v) {{\n{drops}}}");
            let _ = writeln!(self.glue, "static inline S_{name} sg_move_S_{name}(S_{name}* v) {{\n    S_{name} out = *v;\n{forgets}    return out;\n}}");
        }
        Ok(())
    }

    /// The struct or the enum of this name, written before what holds it.
    fn type_decl(&mut self, name: &str, done: &mut Vec<&'a str>) -> Res<()> {
        if let Some(decl) = self.structs.get(name).copied() {
            return self.struct_decl(decl, done);
        }
        let decl: &'a EnumDecl = self.enums[name];
        self.enum_decl(decl, done)
    }

    /// The C type of the tag of an enum. A release build has the integer, `plain`. A debug
    /// build has an enum of C of the same size, whose words are the variants (`T_Shape_Circle`
    /// for `Shape.Circle`), so that a debugger shows a variant by its name (choice 2490): of one
    /// byte, so only an enum whose tag is one byte has it; with `T_Shape_moved`, 255, for the
    /// place a value was taken out of, in an enum without numbers. How the enum is made one
    /// byte is the C compiler's (`SG_TAG`, see `DEBUG_NAMES`): `packed`, or on Windows the
    /// integer written as its type. An enum whose words would meet those of another (an enum
    /// `A_B` beside a variant `B` of an enum `A`) keeps the integer.
    fn tag_type(&mut self, decl: &EnumDecl, name: &str, plain: &str) -> String {
        // A set of flags is seldom one word of an enum of C.
        if !self.debug || decl.flags.is_some() || decl.numbers.is_some_and(|(numbers, _)| numbers.bits() != 8) {
            return plain.to_string();
        }
        let numbers = decl.numbers.map(|_| crate::check::variant_numbers(decl, self.consts));
        let ty = format!("T_{name}");
        let mut words = vec![ty.clone()];
        let mut list = String::new();
        for (index, variant) in decl.variants.iter().enumerate() {
            let word = format!("{ty}_{}", variant.name);
            let value = numbers.as_ref().map_or(index as i128, |numbers| numbers[index]);
            let _ = write!(list, "{word} = {value}, ");
            words.push(word);
        }
        if numbers.is_none() {
            let word = format!("{ty}_moved");
            let _ = write!(list, "{word} = {MOVED_TAG}, ");
            words.push(word);
        }
        let mut seen = HashSet::new();
        if words.iter().any(|word| self.tag_words.contains(word) || !seen.insert(word.as_str())) {
            return plain.to_string();
        }
        self.tag_words.extend(words);
        let list = list.trim_end_matches(", ");
        let _ = writeln!(
            self.types,
            "SG_TAG_BEGIN typedef SG_TAG({ty}, {plain}) {{ {list} }} {ty}; SG_TAG_END\n_Static_assert(sizeof({ty}) == 1, \"the tag of an enum is one byte\");"
        );
        ty
    }

    /// An enum: a tag that says which variant it is and, for the variants that carry values,
    /// a union with room for the largest of them.
    fn enum_decl(&mut self, decl: &'a EnumDecl, done: &mut Vec<&'a str>) -> Res<()> {
        if done.contains(&decl.name.as_str()) {
            return Ok(());
        }
        done.push(&decl.name);
        if decl.variants.len() >= MOVED_TAG {
            return Err(not_yet(decl.name_span, "an enum with this many variants"));
        }
        let name = &cname(&decl.name);
        let (mut members, mut cases) = (String::new(), String::new());
        // The drop that counts how deep it is and the step, for an enum that holds itself (`deep`).
        let (mut deep_cases, mut step_cases) = (String::new(), String::new());
        for (index, variant) in decl.variants.iter().enumerate() {
            let (mut fields, mut drops) = (String::new(), String::new());
            let (mut deep_drops, mut steps) = (String::new(), Vec::new());
            for field in &variant.fields {
                let ty = self.written(&field.ty)?;
                let mut held = Vec::new();
                held_types(&ty, &mut held);
                for inner in held {
                    self.type_decl(inner, done)?;
                }
                let _ = write!(fields, "{} m_{}; ", self.ctype(&ty, field.ty.span)?, field.name);
                if self.droppable(&ty) {
                    let place = format!("v->u.v{index}.m_{}", field.name);
                    let _ = write!(drops, "{} ", self.drop_of(&ty, &place));
                    let _ = write!(deep_drops, "{} ", self.drop_deeper(&ty, &place));
                    steps.push(self.step_part(&ty, &place));
                }
            }
            if !fields.is_empty() {
                let _ = writeln!(members, "        struct {{ {fields}}} v{index};");
            }
            if !drops.is_empty() {
                let _ = writeln!(cases, "    case {index}: {drops}break;");
                let _ = writeln!(deep_cases, "    case {index}: {deep_drops}break;");
                let _ = writeln!(step_cases, "    case {index}: {{ {} }} break;", staged(&format!("sg_step_E_{name}"), &steps));
            }
        }
        let union = if members.is_empty() { String::new() } else { format!("    union {{\n{members}    }} u;\n") };
        // An enum with numbers is the number of its variant, in its integer type.
        let tag = decl.numbers.map_or("uint8_t", |(numbers, _)| int_ctype(numbers));
        let tag = self.tag_type(decl, name, tag);
        // An `IoError` owns the paths it names, one block after its variant, `NULL` when it names
        // none (choices 2443 to 2447); `==` and `match` do not look at it.
        let io = decl.name == crate::check::IO_ERROR;
        let path = if io { "    struct sg_io_path* path;\n" } else { "" };
        let _ = writeln!(self.types, "struct E_{name} {{\n    {tag} tag;\n{union}{path}}};");
        if io {
            // The paths an error names are one block: the text written in front of what went
            // wrong (`a.txt -> b.txt`), and the length of the first, which `path()` gives (2446).
            let _ = writeln!(
                self.types,
                "struct sg_io_path {{ int64_t len; int64_t first; uint8_t bytes[]; }};\n\
                 static inline sg_str sg_io_path_of(const struct sg_io_path* p) {{ return p ? (sg_str){{ p->bytes, p->first }} : SG_NO_STR; }}"
            );
        }
        // What frees the values of the variant it is, and what takes the enum out of a place:
        // the place is left with a tag that is no variant.
        if !io && self.deep(&Ty::Enum(decl.name.clone())) {
            self.deep_protos(&format!("E_{name}"), &format!("E_{name}"), false, "SG_DEEP_PART");
            let _ = writeln!(self.glue, "SG_DEEP_PART void sg_dropd_E_{name}(E_{name}* v, int d) {{\n    switch (v->tag) {{\n{deep_cases}    default: break;\n    }}\n}}");
            let _ = writeln!(self.glue, "static sg_deep_next sg_step_E_{name}(sg_deep* s, void* p, int64_t i) {{\n    (void)s;\n    E_{name}* v = p;\n    switch (v->tag) {{\n{step_cases}    default: break;\n    }}\n    return SG_DEEP_DONE;\n}}");
            let _ = writeln!(self.glue_protos, "static void sg_drop_E_{name}(E_{name}* v);\nstatic inline E_{name} sg_move_E_{name}(E_{name}* v);");
            let _ = writeln!(self.glue, "static void sg_drop_E_{name}(E_{name}* v) {{ sg_dropd_E_{name}(v, 0); }}");
            let _ = writeln!(self.glue, "static inline E_{name} sg_move_E_{name}(E_{name}* v) {{ E_{name} out = *v; v->tag = {MOVED_TAG}; return out; }}");
            return Ok(());
        }
        if !cases.is_empty() || io {
            let (freed, emptied) = if io { ("free(v->path); v->path = NULL;\n    ", " v->path = NULL;") } else { ("", "") };
            let _ = writeln!(self.glue_protos, "static void sg_drop_E_{name}(E_{name}* v);\nstatic inline E_{name} sg_move_E_{name}(E_{name}* v);");
            let _ = writeln!(self.glue, "static void sg_drop_E_{name}(E_{name}* v) {{\n    {freed}switch (v->tag) {{\n{cases}    default: break;\n    }}\n}}");
            let _ = writeln!(self.glue, "static inline E_{name} sg_move_E_{name}(E_{name}* v) {{ E_{name} out = *v; v->tag = {MOVED_TAG};{emptied} return out; }}");
        }
        Ok(())
    }

    // ---- functions and statements ----

    /// Where a program starts. An error that `main` ends with is written out, and the program
    /// ends with the exit code 1.
    fn start(&mut self, main: &Func) -> Res<String> {
        // `main(List<string> args)`: the words after the program's name, looked at where the
        // system keeps them (a text of capacity 0 owns nothing); a word that is not UTF-8 is
        // made text in a block of its own (`sg_name_escape`, choice 1950).
        let (head, call) = match main.params.is_empty() {
            true => ("static int sg_main(int argc, char** argv) {\n    (void)argc;\n    (void)argv;\n    sg_start(NULL, NULL);\n    SG_LIVE_MAIN();\n".to_string(), "f_main()".to_string()),
            false => {
                let list = self.ctype(&Ty::List(Box::new(Ty::Str)), main.name_span)?;
                (
                    format!(
                        "static int sg_main(int argc, char** argv) {{\n    sg_start(&argc, &argv);\n    SG_LIVE_MAIN();\n    {list} args = {{ malloc(sizeof(sg_string) * (size_t)(argc > 1 ? argc - 1 : 1)), argc > 1 ? argc - 1 : 0, argc > 1 ? argc - 1 : 0 }};\n    \
                         if (!args.ptr) abort();\n    \
                         for (int i = 1; i < argc; i++) {{\n        int64_t n = (int64_t)strlen(argv[i]);\n        \
                         int64_t m; uint8_t* escaped = sg_name_escape((const uint8_t*)argv[i], n, &m);\n        \
                         args.ptr[i - 1] = escaped ? (sg_string){{ escaped, m, m + 1 }} : SG_LIT(argv[i], n);\n    }}\n"
                    ),
                    "f_main(args)".to_string(),
                )
            }
        };
        // An async `main` is a task that starts on the main thread, which then waits for it.
        let call = match main.is_async {
            true => {
                let task = Ty::Task(Box::new(self.written(&main.ret)?));
                self.ctype(&task, main.name_span)?;
                self.sites.push(if self.unwinds { "{ NULL, NULL, false }" } else { "{ NULL, NULL }" }.to_string());
                let site = format!("&sg_site_{}", self.sites.len() - 1);
                let args = call.strip_prefix("f_main(").expect("a call of `main`").trim_end_matches(')');
                let args = if args.is_empty() { String::new() } else { format!(", {args}") };
                format!("sg_wait_{}(a_start_main({site}{args}), NULL)", mangle(&task).expect("a task has a C name"))
            }
            false => call,
        };
        Ok(match self.written(&main.ret)? {
            ret @ Ty::Result(..) => {
                let Ty::Result(_, error) = &ret else { unreachable!("matched above") };
                let cause = "result.u.v1.m_cause";
                let ctype = self.ctype(&ret, main.ret.span)?;
                let mut drop = if self.droppable(error) { self.drop_of(error, cause) } else { String::new() };
                let mut shown = String::new();
                let (format, values) = match &**error {
                    Ty::Str => ("%.*s", format!("{cause}.len, (const char*){cause}.ptr")),
                    Ty::Int(ty) => (int_shown(*ty).0, format!("({}){cause}", int_shown(*ty).1)),
                    Ty::Bool => ("%s", format!("{cause} ? \"true\" : \"false\"")),
                    Ty::Char => {
                        shown = format!("char text[4]; int64_t text_n = sg_utf8(text, {cause});\n        ");
                        ("%.*s", "text_n, text".to_string())
                    }
                    // A struct or an enum is written by the helper of its type.
                    other => {
                        shown = format!("sg_string text = SG_LIT(\"\", 0); {}(&text, &{cause});\n        ", self.shower(other, main.ret.span)?);
                        drop = format!("sg_drop_string(&text); {drop}");
                        ("%.*s", "text.len, (const char*)text.ptr".to_string())
                    }
                };
                format!(
                    "{head}    {ctype} result = {call};\n    if (result.tag != 0) {{\n        int out_code = sg_main_failing();\n        {shown}\
                     sg_etold(\"error: {format}\\n\", {values});\n        sg_main_failed(out_code);\n        {drop}\n        return 1;\n    }}\n{LEAKS}    return 0;\n}}\n{MAIN_ON_STACK}"
                )
            }
            _ => format!("{head}    {call};\n{LEAKS}    return 0;\n}}\n{MAIN_ON_STACK}"),
        })
    }

    /// A `test` block: a function that takes nothing and gives nothing. An error that a `try`
    /// in it meets is written and ends the test (see `ExprKind::Try`).
    fn test(&mut self, test: &'a TestDecl, number: usize, protos: &mut String, bodies: &mut String) -> Res<()> {
        let head = format!("static void t_{number}(void)");
        self.written_in = format!("t_{number}");
        let _ = writeln!(protos, "{head};");
        self.line_mark(test.name_span, bodies);
        let _ = writeln!(bodies, "{head} {{");
        self.ret = Ty::Void;
        self.temps = 0;
        self.cleaned.clear();
        self.scopes = vec![streams()];
        self.in_test = true;
        let mut body = String::new();
        let written = self.stmts(&test.body, 1, &mut body);
        self.in_test = false;
        written?;
        if !ends_by_leaving(&test.body) {
            for line in self.drops(0) {
                let _ = writeln!(body, "    {line}");
            }
        }
        self.scopes.clear();
        self.declare_guards(bodies);
        if let Some(far) = far_output(&body) {
            body = far;
        }
        if self.debug {
            body = nodebug_temps(&body);
        }
        bodies.push_str(&body);
        bodies.push_str("}\n");
        bodies.push_str(C_LINES);
        bodies.push('\n');
        Ok(())
    }

    /// The type of `this` in a method that takes it: the struct or the enum, or the value that
    /// holds it (`read FolderRef this`), lent or by value.
    fn this_param(&mut self, func: &Func, owner: Option<&str>) -> Res<Option<Ty>> {
        let (Some(this), Some(owner)) = (func.this, owner) else { return Ok(None) };
        let owner_ty = match self.structs.contains_key(owner) {
            true => Ty::Struct(owner.to_string()),
            false => Ty::Enum(owner.to_string()),
        };
        // `read FolderRef this`: the `shared` value that holds the struct.
        let owner_ty = match &func.this_ty {
            Some(written) => self.written(written)?,
            None => owner_ty,
        };
        Ok(Some(match this {
            This::Value => owner_ty,
            This::Read => Ty::Read(Box::new(owner_ty)),
            This::Ref => Ty::Ref(Box::new(owner_ty)),
        }))
    }

    fn func(&mut self, func: &'a Func, owner: Option<&str>, protos: &mut String, bodies: &mut String) -> Res<()> {
        // A copy of an iterator function returns how the loop it gives to ended, not a value.
        let ret = match self.copy {
            Some(_) => Ty::Void,
            None => self.written(&func.ret)?,
        };
        let plain = match owner {
            Some(owner) => method_cname(owner, &func.name),
            None => format!("f_{}", cname(&func.name)),
        };
        let name = match self.copy {
            Some(id) => format!("{plain}_y{id}"),
            None => plain.clone(),
        };
        let mut params = Vec::new();
        let mut scope = streams();
        if let Some(ty) = self.this_param(func, owner)? {
            params.push(format!("{} v_this", self.ctype(&ty, func.name_span)?));
            scope.push(Local { name: "this".to_string(), cname: "v_this".to_string(), ty, gone: false, drop: None });
        }
        self.frame = 0;
        // In a program that unwinds, a parameter the function owns is taken into a variable that
        // drops it by C's `cleanup`, as a panic unwinds the function too.
        let mut owned = Vec::new();
        for param in &func.params {
            let ty = self.written(&param.ty)?;
            let ctype = self.ctype(&ty, param.ty.span)?;
            match self.unwinds && self.droppable(&ty) {
                true => {
                    params.push(format!("{ctype} sg_p_{}", param.name));
                    owned.push((ctype, param.name.clone(), ty.clone()));
                }
                false => params.push(format!("{ctype} v_{}", param.name)),
            }
            self.on_stack(&ty);
            scope.push(Local { name: param.name.clone(), cname: format!("v_{}", param.name), ty, gone: false, drop: None });
        }
        self.at = self.tracked.contains(&plain);
        if self.at {
            params.push("const char* sg_caller".to_string());
        }
        if let Some(id) = self.copy {
            params.push(format!("struct sg_E{id}* sg_y"));
        }
        // The C names of the parameters, to tell which the body never uses.
        let params_c: Vec<String> = params.iter().filter_map(|param| param.rsplit(' ').next().map(str::to_string)).collect();
        let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
        let ret_c = match self.copy {
            Some(_) => "int".to_string(),
            None => self.ctype(&ret, func.ret.span)?,
        };
        // A small function is offered to the C compiler to put in the place of its calls, which
        // it may still not do (choice 2297): clang at `-O2` leaves a function called from a few
        // places apart unless it is told, even one of four lines.
        let inline = if small_body(&func.body) { "inline " } else { "" };
        let mut head = format!("static {inline}{ret_c} {name}({params})");
        // The head of a copy of an iterator function is written once its body is: whether the
        // copy is put into the loop it was made for depends on what the body holds.
        if self.copy.is_none() {
            let _ = writeln!(protos, "{head};");
        }
        self.copy_passes = false;
        // A quiet function's calls of C do not give the block of the output (choice 2406):
        // what calls it gives it first, through `_given` after the arguments are computed, or
        // the function gives it where it starts when it is reached otherwise.
        let full = owner.map_or_else(|| func.name.clone(), |owner| format!("{owner}.{}", func.name));
        if self.copy.is_none() && self.quiet.given_before_call(&full) {
            let given = format!("static inline {ret_c} {name}_given({params})");
            let call = format!("{name}({})", params_c.join(", "));
            let ends = if ret_c == "void" { format!("{call};") } else { format!("return {call};") };
            let _ = writeln!(protos, "{given};");
            let _ = writeln!(bodies, "{given} {{ sg_out_give(); {ends} }}");
        }
        self.clean = self.quiet.is_quiet(&full);
        let mut text = String::new();
        self.ret = ret;
        self.temps = 0;
        self.cleaned.clear();
        self.scopes = vec![scope];
        self.in_func = name.clone();
        self.written_in = name.clone();
        let mut body = String::new();
        for (ctype, param, ty) in owned {
            let attr = self.cleanup(&format!("v_{param}"), &ty);
            let _ = writeln!(body, "    {ctype} v_{param}{attr} = sg_p_{param};");
        }
        if self.clean && self.quiet.gives_at_start(&full) {
            body.push_str("    sg_out_give();\n");
        }
        let written = self.stmts(&func.body, 1, &mut body);
        self.clean = false;
        written?;
        // A copy of an iterator function is called from one place, the loop it was made for,
        // and is put there, so that the C compiler sees the loop whole (see `for_iterator`).
        // One that gives the items of another on may be the function it goes over, called
        // from itself: it is left a function.
        if self.copy.is_some() {
            if !self.copy_passes {
                head = format!("__attribute__((always_inline)) static inline {ret_c} {name}({params})");
            }
            let _ = writeln!(protos, "{head};");
        }
        if self.written_stmts.is_some() {
            let shown = match owner {
                Some(owner) => format!("{}.{}", short_name(owner), func.name),
                None => short_name(&func.name).to_string(),
            };
            let full = owner.map_or_else(|| func.name.clone(), |owner| format!("{owner}.{}", func.name));
            self.func_bodies.push((name.clone(), if full.starts_with("std.") { format!("std:{shown}") } else { shown }, body.clone()));
        }
        // What the function was given by value and still owns at its end.
        if !ends_by_leaving(&func.body) {
            for line in self.drops(0) {
                let _ = writeln!(body, "    {line}");
            }
            // An iterator function that ends has given every item: the loop goes on after it.
            if self.copy.is_some() {
                body.push_str("    return 0;\n");
            }
        }
        self.scopes.clear();
        // A parameter SG lets the function leave unused is used in C too, so C does not warn.
        let unused: String = params_c.iter().filter(|param| !mentions(&body, param)).map(|param| format!("    (void){param};\n")).collect();
        body.insert_str(0, &unused);
        self.at = false;
        self.declare_guards(&mut text);
        text.push_str(&body);
        if let Some(far) = far_output(&text) {
            text = far;
        }
        if self.debug {
            text = nodebug_temps(&text);
        }
        // A frame that no thread's stack holds is an error on every machine (choice 1346): it
        // could not run, and Windows on Arm builds none above 256 MB.
        if self.frame > FRAME_LIMIT {
            return Err(Diag::error(func.name_span, format!("the values of `{}` may take more than 256 MB of its stack", func.name))
                .note("its parameters, its variables and the values it makes are counted; a thread of SG has 8 MB of stack, and the C compiler of Windows on Arm builds no function whose frame passes 256 MB")
                .hint("a `List<T>` keeps its items on the heap, as many as the memory holds"));
        }
        // A frame that may be larger than a page is made after the stack below was touched
        // (see `sg_probe_stack`): the function is the body, called through a small one.
        if self.frame >= PROBE_FROM {
            let inner = format!("{name}_body");
            // Kept apart: inlined, its frame would be made before the touching.
            let _ = writeln!(protos, "__attribute__((noinline)) static {ret_c} {inner}({params});");
            let call = format!("{inner}({})", params_c.join(", "));
            let bytes = self.frame.saturating_add(PROBE_SPARE).min(crate::check::VALUE_BYTES);
            let ends = match ret_c.as_str() {
                "void" => format!("{call};"),
                _ => format!("return {call};"),
            };
            self.line_mark(func.name_span, bodies);
            let _ = writeln!(bodies, "{head} {{\n    sg_probe_stack({bytes}u);\n    {ends}\n}}\n");
            self.line_mark(func.name_span, bodies);
            let _ = writeln!(bodies, "__attribute__((noinline)) static {ret_c} {inner}({params}) {{");
        } else {
            self.line_mark(func.name_span, bodies);
            let _ = writeln!(bodies, "{head} {{");
        }
        bodies.push_str(&text);
        bodies.push_str("}\n");
        bodies.push_str(C_LINES);
        bodies.push('\n');
        Ok(())
    }

    /// An async function, written as a machine. Its parameters, its variables, its temporaries
    /// and the frames of the async functions it awaits are kept in a frame (`F_f`), and
    /// `a_poll_f` runs it from where it last stopped until it ends (`true`; what it returns is in
    /// `sg_ret`) or has to wait (`false`). Each `await` is a numbered place to come back to (an
    /// `SG_RESUME` mark, see `hoisted`), and the function starts with a jump to the place it
    /// stopped at. `a_init_f` puts the arguments in a frame; `a_start_f` makes a task of a frame
    /// and starts it (see `sg_job_start`).
    fn async_func(&mut self, func: &'a Func, owner: Option<&str>, protos: &mut String, bodies: &mut String) -> Res<()> {
        let ret = self.written(&func.ret)?;
        let name = match owner {
            Some(owner) => cname(&format!("{owner}.{}", func.name)),
            None => cname(&func.name),
        };
        let mut params = Vec::new();
        let mut scope = streams();
        if let Some(ty) = self.this_param(func, owner)? {
            params.push((self.ctype(&ty, func.name_span)?, "v_this".to_string()));
            scope.push(Local { name: "this".to_string(), cname: "v_this".to_string(), ty, gone: false, drop: None });
        }
        for param in &func.params {
            let ty = self.written(&param.ty)?;
            params.push((self.ctype(&ty, param.ty.span)?, format!("v_{}", param.name)));
            scope.push(Local { name: param.name.clone(), cname: format!("v_{}", param.name), ty, gone: false, drop: None });
        }
        // A function of the language's own module keeps where the program called it in its
        // frame, as a function that does not wait has it as its last parameter.
        self.at = self.tracked.contains(&format!("a_init_{name}"));
        if self.at {
            params.push(("const char*".to_string(), "sg_caller".to_string()));
        }
        self.ret = ret.clone();
        self.temps = 0;
        self.cleaned.clear();
        self.closing = None;
        if scope.iter().any(|local| self.owns_writer(&local.ty, &mut Vec::new())) || self.mentions_writer(&func.body) {
            self.made.extend(["closing".to_string(), "async io".to_string(), "tasks".to_string()]);
            self.closing = Some(self.loc(func.name_span));
        }
        self.scopes = vec![scope];
        self.awaits = Some(vec![func.name_span]);
        self.exit_blocks.clear();
        self.frame_drops.borrow_mut().clear();
        if self.unwinds {
            for local in &self.scopes[0] {
                if self.droppable(&local.ty) && params.iter().any(|(_, cname)| *cname == local.cname) {
                    self.frame_dropped(&local.cname, &local.ty);
                }
            }
        }
        let mut body = String::new();
        let written = self.stmts(&func.body, 1, &mut body);
        if written.is_ok() && !ends_by_leaving(&func.body) {
            for line in self.drops(0) {
                let _ = writeln!(body, "    {line}");
            }
            if ret == Ty::Void {
                body.push_str("    return true;\n");
            }
        }
        for block in std::mem::take(&mut self.exit_blocks) {
            body.push_str(&block);
        }
        self.scopes.clear();
        self.closing = None;
        self.at = false;
        let awaits = self.awaits.take().expect("set above");
        written?;
        // The borrows of `shared checked` values, one on each line.
        let mut guards = String::new();
        for guard in std::mem::take(&mut self.guard_decls) {
            let _ = writeln!(guards, "    sg_guard {guard} = {{ 0 }};");
        }
        self.guards.clear();
        let hoisted = hoisted(&format!("{guards}{body}")).map_err(|at| match awaits.get(at) {
            Some(span) if at > 0 => not_yet(*span, "`await` in this part of a statement").hint("give the value a name first: `var x = await ...`"),
            Some(_) => not_yet(func.name_span, "an async function that leaves from inside an expression while a task it started is not awaited").hint("await the task first"),
            None => not_yet(func.name_span, "this async function"),
        })?;

        // The frame. The frames of awaited calls and the delays awaited in place are used one
        // at a time, so they share their room.
        let frame = format!("F_{name}");
        let (mut fields, mut shared, mut deps) = (String::from("    int sg_state;\n"), String::new(), Vec::new());
        if ret != Ty::Void {
            let _ = writeln!(fields, "    {} sg_ret;", self.ctype(&ret, func.ret.span)?);
        }
        let (mut defines, mut undefines) = (String::new(), String::new());
        for (ctype, cname) in &params {
            let _ = writeln!(fields, "    {ctype} {cname};");
            let _ = writeln!(defines, "#define {cname} (sg_f->{cname})");
            let _ = writeln!(undefines, "#undef {cname}");
        }
        for field in &hoisted.fields {
            let line = format!("{} {}{};", field.ty, field.name, field.array);
            if field.ty.starts_with("F_") || field.ty.starts_with("sg_io_") || field.ty == "sg_delay" {
                if let Some(held) = field.ty.strip_prefix("F_") {
                    deps.push(held.to_string());
                }
                let _ = write!(shared, " {line}");
                let _ = writeln!(defines, "#define {0} (sg_f->sg_u.{0})", field.name);
            } else {
                let _ = writeln!(fields, "    {line}");
                let _ = writeln!(defines, "#define {0} (sg_f->{0})", field.name);
            }
            let _ = writeln!(undefines, "#undef {}", field.name);
        }
        if !shared.is_empty() {
            let _ = writeln!(fields, "    union {{{shared} }} sg_u;");
        }

        // The task it becomes when it is called without `await`: the task, then the frame.
        let task_ty = Ty::Task(Box::new(ret.clone()));
        let task = self.ctype(&task_ty, func.name_span)?;
        let task_struct = task.trim_end_matches('*').to_string();
        let job = format!("J_{name}");
        let after = format!("typedef struct {{ {task_struct} base; {frame} frame; }} {job};\n");
        self.frames.push((name.clone(), format!("struct {frame} {{\n{fields}}};\n"), deps, after));

        let poll = format!("static bool a_poll_{name}({frame}* sg_f)");
        let takes: String = params.iter().map(|(ctype, cname)| format!(", {ctype} {cname}")).collect();
        let gives: String = params.iter().map(|(_, cname)| format!(", {cname}")).collect();
        let sets: String = params.iter().map(|(_, cname)| format!(" f->{cname} = {cname};")).collect();
        let init = format!("static inline void a_init_{name}({frame}* f{takes})");
        let start = format!("static {task} a_start_{name}(const sg_site* site{takes})");
        let _ = writeln!(protos, "{poll};\n{init};\n{start};");
        // A frame that unwinds starts empty: a variable not given its value yet is dropped as one
        // moved out.
        let empty = if self.unwinds { " memset(f, 0, sizeof *f);" } else { "" };
        let _ = writeln!(bodies, "{init} {{{empty} f->sg_state = 0;{sets} }}");
        let result = if ret == Ty::Void { "" } else { " j->base.result = j->frame.sg_ret;" };
        // Whether the task is given to a group as it starts, only where a panic unwinds (2632).
        let grouped = if self.unwinds { ", site->grouped" } else { "" };
        let _ = writeln!(bodies, "static bool a_run_{name}(sg_task* t) {{ {job}* j = ({job}*)t; if (!a_poll_{name}(&j->frame)) return false;{result} return true; }}");
        let _ = writeln!(
            bodies,
            "{start} {{\n    {job}* j = sg_alloc(sizeof *j, _Alignof({job}));\n    if (!j) abort();\n    j->base.head.aligned = _Alignof({job}) > 16;\n    a_init_{name}(&j->frame{gives});\n    sg_job_start(&j->base.head, a_run_{name}, site->name, site->at{grouped});\n    return &j->base;\n}}"
        );
        bodies.push_str(&defines);
        let unwound = match self.unwinds {
            true => Some(self.frame_unwind(&name, &frame, &hoisted.fields, &params)?),
            false => None,
        };
        if let Some(unwind) = &unwound {
            bodies.push_str(unwind);
        }
        self.line_mark(func.name_span, bodies);
        let _ = writeln!(bodies, "{poll} {{");
        if unwound.is_some() {
            let _ = writeln!(bodies, "    {frame}* sg_unwound __attribute__((cleanup(a_unwind_{name}), unused)) = sg_f;");
        }
        if hoisted.resumes > 0 {
            bodies.push_str("    switch (sg_f->sg_state) {\n    case 0: break;\n");
            for n in 1..=hoisted.resumes {
                let _ = writeln!(bodies, "    case {n}: goto sg_r{n};");
            }
            bodies.push_str("    }\n");
        }
        bodies.push_str(&hoisted.text);
        bodies.push_str("}\n");
        bodies.push_str(C_LINES);
        bodies.push_str(&undefines);
        bodies.push('\n');
        Ok(())
    }

    /// What the frame of an async function drops as a panic unwinds it (choice 2623): every
    /// variable of it that holds what it drops, the last first, each left as after a move where
    /// it was dropped before (`SG_DROP_OUT`), and empty before it was given a value (`a_init_...`).
    /// The tasks it still holds are let go and handed to the task, which ends once they have
    /// (`sg_left_put`, choice 2633). Run on every way out of the machine, it does nothing but
    /// while a panic unwinds.
    fn frame_unwind(&mut self, name: &str, frame: &str, fields: &[Field], params: &[(String, String)]) -> Res<String> {
        let drops = std::mem::take(&mut *self.frame_drops.borrow_mut());
        let mut text = format!("static void a_unwind_{name}({frame}** sg_g) {{
    if (__builtin_expect(sg_panic_now != 2, 1)) return;
    {frame}* sg_f = *sg_g;
    (void)sg_f;
");
        for (cname, ty) in drops.iter().rev() {
            if !fields.iter().any(|field| field.name == *cname) && !params.iter().any(|(_, param)| param == cname) {
                continue;
            }
            let held = mangle(ty).expect("what is dropped has a C type");
            if matches!(ty, Ty::Task(_) | Ty::Group) || is_task_list(ty) {
                self.left_glue(ty, &held);
                let _ = writeln!(text, "    sg_left_put(&{cname}, sg_left_cut_{held}, sg_left_done_{held});");
            } else {
                let _ = writeln!(text, "    sg_drop_{held}(&{cname});");
            }
        }
        text.push_str("}
");
        Ok(text)
    }

    /// How a frame that unwinds lets go of a task, a group or a list of tasks it holds, and waits
    /// for it the async way (`sg_left`): as on a way out with an error (see `drops`).
    fn left_glue(&mut self, ty: &Ty, held: &str) {
        if !self.made.insert(format!("left {held}")) {
            return;
        }
        let (cut, done) = match ty {
            Ty::Task(_) => (
                format!("sg_{held}* t = *(sg_{held}**)place; if (t) sg_task_cut(&t->head);"),
                format!("sg_{held}** v = place; if (*v && !sg_ready(&(*v)->head, NULL)) return false; sg_drop_{held}(v); return true;"),
            ),
            Ty::Group => (
                "sg_tgroup* g = *(sg_tgroup**)place; if (g) sg_tgroup_cut(g);".to_string(),
                format!("sg_tgroup** g = place; if (*g && !sg_tgroup_settled(*g)) return false; sg_drop_{held}(g); return true;"),
            ),
            _ => (
                format!("sg_{held}* v = place; sg_cut_tasks((void* const*)v->ptr, v->len);"),
                format!("sg_{held}* v = place; if (!sg_group_all(v->group, v->len, NULL)) return false; sg_drop_{held}(v); return true;"),
            ),
        };
        let _ = writeln!(self.glue_protos, "static void sg_left_cut_{held}(void* place);\nstatic bool sg_left_done_{held}(void* place);");
        let _ = writeln!(self.glue, "static void sg_left_cut_{held}(void* place) {{ {cut} }}\nstatic bool sg_left_done_{held}(void* place) {{ {done} }}");
    }

    /// The frames of the async functions, each after the frames it holds, and the tasks they
    /// become.
    fn frame_types(&self) -> String {
        let mut out = String::new();
        let mut done: Vec<&str> = Vec::new();
        while done.len() < self.frames.len() {
            let before = done.len();
            for (name, text, deps, _) in &self.frames {
                if !done.contains(&name.as_str()) && deps.iter().all(|dep| done.contains(&dep.as_str())) {
                    out.push_str(text);
                    done.push(name);
                }
            }
            assert!(done.len() > before, "an async function that awaits itself is rejected by the checker");
        }
        for (_, _, _, after) in &self.frames {
            out.push_str(after);
        }
        out
    }

    /// A place an async function comes back to after it waited, written before the statement.
    /// Its number is given when the function is whole (see `hoisted`).
    fn resume_point(&mut self, span: Span) {
        let awaits = self.awaits.as_mut().expect("`await` is only in async functions");
        awaits.push(span);
        let mark = awaits.len() - 1;
        self.pre.push(format!("SG_RESUME({mark});"));
    }

    /// `return v` in the function being written: an async function puts the value in its frame
    /// and says that it has ended.
    fn return_line(&self, value: Option<&str>) -> String {
        // In the body of a loop over an iterator function, written as a function of its own,
        // the function around it returns: the value goes where the loop finds it, and the body
        // says so by its number.
        if let Some(body) = self.body_fns.last() {
            body.leaves.set(true);
            return match value {
                Some(value) => format!("sg_yr{} = {value}; return 2;", body.id),
                None => "return 2;".to_string(),
            };
        }
        // An iterator function that ends lets the loop go on after it.
        if self.copy.is_some() && value.is_none() {
            return "return 0;".to_string();
        }
        match (self.awaits.is_some(), value) {
            (false, Some(value)) => format!("return {value};"),
            (false, None) => "return;".to_string(),
            (true, Some(value)) => format!("sg_f->sg_ret = {value}; return true;"),
            (true, None) => "return true;".to_string(),
        }
    }

    /// A call of a built-in method on a receiver that may have been lent in two steps
    /// (`Opening::Reserve`): then the receiver and the arguments are computed, in order, before
    /// it is lent to change and the method runs.
    fn reserved(&mut self, guard: Option<String>, helper: &str, values: Vec<String>) -> String {
        let Some(guard) = guard else { return format!("{helper}({})", values.join(", ")) };
        let mut lines = String::new();
        let mut names = Vec::new();
        for value in values {
            let temp = self.temp();
            let _ = write!(lines, "__auto_type {temp} = {value}; ");
            names.push(temp);
        }
        format!("({{ {lines}sg_change_reserved(&{guard}); {helper}({}); }})", names.join(", "))
    }

    /// The receiver of a built-in method, written before its arguments, kept in a temporary
    /// when an argument has put lines before the statement since (`after`: the length of `pre`
    /// when the receiver was written). Those lines run first, so without it the argument would
    /// be computed before the receiver, and before the receiver is lent: a change the argument
    /// makes to the `shared checked` value the receiver is in would not be seen, and a call
    /// that gives the receiver would run after the argument. `value` is a look at text, a
    /// window or an address, of the C type `ctype`, which a copy leaves as it is.
    fn receiver_first(&mut self, ctype: &str, value: String, after: usize) -> String {
        if self.pre.len() == after {
            return value;
        }
        let temp = self.temp();
        self.pre.insert(after, format!("{ctype} {temp} = {value};"));
        temp
    }

    /// A text a built-in method is called on and the text it is given, as looks at text, the
    /// receiver first (see `receiver_first`).
    fn text_and_argument(&mut self, recv: &'a Expr, arg: &'a Expr) -> Res<(String, String)> {
        let text = self.view(recv)?;
        let after = self.pre.len();
        let other = self.view(arg)?;
        Ok((self.receiver_first("sg_str", text, after), other))
    }

    /// The borrows of `shared checked` values the function makes, declared at its start with
    /// nothing lent (see `guard_decls`).
    fn declare_guards(&mut self, out: &mut String) {
        if !self.guard_decls.is_empty() {
            let _ = writeln!(out, "    sg_guard {};", self.guard_decls.iter().map(|name| format!("{name} = {{ 0 }}")).collect::<Vec<_>>().join(", "));
        }
        self.guard_decls.clear();
        self.guards.clear();
    }

    /// A new borrow of a `shared checked` value: let go with the statement (its line goes last
    /// in `post`, which is written newest first: before the drop of what the statement made,
    /// as the value may be one of them), and on every way out of the function before that.
    fn new_guard(&mut self) -> String {
        let name = format!("sg_g{}", self.guard_decls.len());
        self.guard_decls.push(name.clone());
        self.guards.push(name.clone());
        let line = format!("sg_unlend(&{name});");
        self.post.push(line.clone());
        let at = self.stmt_scope.filter(|at| *at < self.scopes.len()).unwrap_or(self.scopes.len().wrapping_sub(1));
        if let Some(scope) = self.scopes.get_mut(at) {
            scope.push(Local { name: String::new(), cname: name.clone(), ty: Ty::Void, gone: false, drop: Some(line) });
        }
        name
    }

    /// The borrows made since `from` have ended: they are let go where this line is written,
    /// and no longer at the end of the statement.
    fn end_guards(&mut self, from: usize) -> String {
        let ended: Vec<String> = self.guards.drain(from..).collect();
        let lines: Vec<String> = ended.iter().map(|name| format!("sg_unlend(&{name});")).collect();
        self.post.retain(|line| !lines.contains(line));
        for scope in &mut self.scopes {
            scope.retain(|local| !ended.contains(&local.cname));
        }
        lines.join(" ")
    }

    /// Where what a `shared checked` value holds is reached (`Open`): `pointer` is the value,
    /// as C can name it more than once. The access is checked against the borrows of it in
    /// progress, and one that goes on after it is recorded. Gives the C expression that does it.
    /// A plain `shared` value has no borrows to check (it is opened only to be read, by `read x
    /// as n`): `None`.
    fn opening(&mut self, pointer: &str, how: Opening, holder: &Expr) -> Option<String> {
        if !matches!(holder.ty.strip_borrow(), Ty::Shared(_, true)) {
            return None;
        }
        let mut ty = &holder.ty;
        while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Shared(inner, _) = ty {
            ty = inner;
        }
        let what = c_string(short_name(&ty.to_string()));
        let loc = self.loc(holder.span);
        Some(match how {
            Opening::Look => format!("sg_look({pointer}, {what}, {loc})"),
            Opening::Change => format!("sg_change({pointer}, {what}, {loc})"),
            Opening::Lend | Opening::LendChange | Opening::Reserve => {
                let guard = self.new_guard();
                if how == Opening::Reserve {
                    self.reserving = Some(guard.clone());
                }
                format!("sg_lend(&{guard}, {pointer}, {}, {}, {what}, {loc})", how == Opening::LendChange, how == Opening::Reserve)
            }
        })
    }

    /// Holds back what the statement would free at its end (the values in it that have no
    /// name), for a block whose names point into them: `for x in read make()`. They are
    /// freed where `release` writes the line, and on every way out of the block before that.
    /// The wait of `lock ... when`, with the values locked: the condition is computed with each
    /// name lent to read, and while it fails the locks are let go until a `lock` block on one of
    /// the values ends (`sg_when_sleep` on a thread). An async function returns to wait instead,
    /// and comes back to its `SG_RESUME` mark before the locks are taken (`sg_when_wait`).
    #[allow(clippy::too_many_arguments)]
    fn lock_when(&mut self, when: &'a Expr, at: Span, items: &[LockItem], reads: Vec<(Local, String)>, (links, values, count): (&str, &str, usize), awaited: bool, told: Option<(&str, &str)>, depth: usize, out: &mut String) -> Res<()> {
        let pad = "    ".repeat(depth);
        let inner = format!("{pad}    ");
        let text = |span: Span| self.sources.text[span.start..span.end].to_string();
        let what = crate::interp::lonely_wait(&text(when.span), items, |item| &self.sources.text[item.value.span.start..item.value.span.end]);
        let hint = crate::interp::lonely_hint(&text(items[0].value.span), &items[0].name, &items[0].value.ty);
        let counted = items.iter().all(|item| !matches!(item.value.kind, ExprKind::Static(_)));
        let loc = self.loc(when.span);
        let _ = writeln!(out, "{pad}{{");
        self.scopes.push(Vec::new());
        for (local, line) in reads {
            let _ = writeln!(out, "{inner}{line}");
            self.scopes.last_mut().expect("an open scope").push(local);
        }
        if awaited {
            let _ = writeln!(out, "{inner}sg_when_off({links}, {values}, {count});");
        }
        // The names an `is` gives are seen in the condition only: declared here, set by the test.
        let (cond, _, chained, decls) = self.condition(when, true)?;
        for line in decls {
            let _ = writeln!(out, "{inner}{line}");
        }
        // The place of the wait, as the interpreter shows it, is the statement.
        let waits_at = self.loc(at);
        let args = format!("{links}, {values}, {count}, {counted}, {}, {}, {loc}, {waits_at}", c_string(&what), c_string(&hint));
        // With a token (2386), the wait gives up when it is cancelled: `cut` is set, and the locks
        // are still held.
        let (wait, again) = match (awaited, told) {
            (true, None) => (format!("{{ sg_when_wait({args}); return false; }}"), "if"),
            (false, None) => (format!("sg_when_sleep({args});"), "while"),
            (true, Some((told, cut))) => (format!("{{ if (sg_when_wait_told({args}, &{told})) {cut} = true; else return false; }}"), "if"),
            (false, Some((told, cut))) => (format!("{{ if (sg_when_sleep_told({args}, &{told})) {{ {cut} = true; break; }} }}"), "while"),
        };
        if self.pre.is_empty() && self.post.is_empty() {
            let _ = writeln!(out, "{inner}{again} (!({cond})) {wait}");
        } else {
            let temp = self.temp();
            let body = format!("{inner}    ");
            let (open, close) = match awaited {
                true => ("{", "}"),
                false => ("while (1) {", "}"),
            };
            let _ = writeln!(out, "{inner}{open}");
            self.flush_pre(&body, out);
            let _ = writeln!(out, "{body}bool {temp} = {cond};");
            self.flush_post(&body, out);
            match awaited {
                true => {
                    let _ = writeln!(out, "{body}if (!{temp}) {wait}");
                }
                false => {
                    let _ = writeln!(out, "{body}if ({temp}) break;");
                    let _ = writeln!(out, "{body}{wait}");
                }
            }
            let _ = writeln!(out, "{inner}{close}");
        }
        if let Some((told, _)) = told {
            let _ = writeln!(out, "{inner}sg_when_told_done(&{told});");
        }
        if chained {
            self.scopes.pop();
        }
        self.scopes.pop();
        let _ = writeln!(out, "{pad}}}");
        Ok(())
    }

    fn hold(&mut self) -> Option<String> {
        if self.post.is_empty() {
            return None;
        }
        let line = newest_first(&std::mem::take(&mut self.post));
        self.scopes.push(vec![Local { name: String::new(), cname: String::new(), ty: Ty::Void, gone: false, drop: Some(line.clone()) }]);
        Some(line)
    }

    fn release(&mut self, held: Option<String>, pad: &str, out: &mut String) {
        if let Some(line) = held {
            self.scopes.pop();
            let _ = writeln!(out, "{pad}{line}");
        }
    }

    /// A number or a `bool` that is computed only sometimes (the right side of `&&`, `||`,
    /// `??`), together with the lines it needed before and after it: they cannot stand
    /// before the statement, where they would always run.
    fn enclosed(&mut self, before: (usize, usize), value: String, ty: &Ty, span: Span) -> Res<String> {
        if before == (self.pre.len(), self.post.len()) {
            return Ok(value);
        }
        let pre: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
        // A borrow made in the part is let go with the statement, as in the interpreter: what
        // it lent may still be used by the rest of the statement.
        let (lets_go, post): (Vec<String>, Vec<String>) = self.post.drain(before.1..).partition(|line| lets_go_of_borrow(line));
        self.post.extend(lets_go);
        let post: String = post.into_iter().rev().map(|line| format!("{line} ")).collect();
        let (ctype, temp) = (self.ctype(ty, span)?, self.temp());
        Ok(format!("({{ {pre}{ctype} {temp} = {value}; {post}{temp}; }})"))
    }

    /// The drops for every variable in the scopes from `from` on, innermost and newest first.
    fn drops(&self, from: usize) -> Vec<String> {
        let mut lines = Vec::new();
        // A writer dropped inside a `lock` block is closed once the lock is let go.
        let mut locks = self.scopes.iter().flatten().filter(|local| local.name == "lock").count();
        let mut closes = false;
        for scope in self.scopes[from..].iter().rev() {
            for local in scope.iter().rev() {
                // An async function awaits the closing of a writer where it is dropped.
                if let Some(line) = self.closing_line().filter(|_| closes && locks == 0) {
                    lines.push(line);
                    closes = false;
                }
                match &local.drop {
                    Some(line) => {
                        lines.push(line.clone());
                        if local.name == "lock" {
                            locks -= 1;
                        } else {
                            closes = true;
                        }
                    }
                    // A task is waited for on the way out, which is a way out with an error; an async
                    // function awaits it. It is let go first, so that a wait in it that can say so
                    // ends (1691).
                    None if !local.gone && matches!(local.ty, Ty::Task(_)) && self.awaits.is_some() => {
                        let task = &local.cname;
                        lines.push(format!(
                            "if ({task}) {{ sg_task_cut(&{task}->head); }} SG_RESUME(0); if ({task} && !sg_ready(&{task}->head, NULL)) {{ return false; }} {}",
                            self.drop_of(&local.ty, task)
                        ));
                    }
                    // So is a group of tasks, all of them.
                    None if !local.gone && local.ty == Ty::Group && self.awaits.is_some() => {
                        let group = &local.cname;
                        lines.push(format!(
                            "if ({group}) {{ sg_tgroup_cut({group}); }} SG_RESUME(0); if ({group} && !sg_tgroup_settled({group})) {{ return false; }} {}",
                            self.drop_of(&local.ty, group)
                        ));
                    }
                    // So is a list of tasks, all of them.
                    None if !local.gone && is_task_list(&local.ty) && self.awaits.is_some() => {
                        let list = &local.cname;
                        lines.push(format!(
                            "sg_cut_tasks((void* const*){list}.ptr, {list}.len); SG_RESUME(0); if (!sg_group_all({list}.group, {list}.len, NULL)) {{ return false; }} {}",
                            self.drop_of(&local.ty, list)
                        ));
                    }
                    None if self.cleaned.contains(&local.cname) => {}
                    None if !local.gone && self.droppable(&local.ty) => {
                        lines.push(self.drop_of(&local.ty, &local.cname));
                        closes |= self.owns_writer(&local.ty, &mut Vec::new());
                    }
                    None => {}
                }
            }
        }
        if let Some(line) = self.closing_line().filter(|_| closes && locks == 0) {
            lines.push(line);
        }
        lines
    }

    /// Which variables are known to be moved out, to come back to after a part of the
    /// program that runs only sometimes.
    fn gone(&self) -> Vec<Vec<bool>> {
        self.scopes.iter().map(|scope| scope.iter().map(|local| local.gone).collect()).collect()
    }

    /// After a block: a move made inside it is no longer certain; a value given inside it
    /// (`x = ...`) may be there.
    fn gone_only_if(&mut self, before: &[Vec<bool>]) {
        for (scope, before) in self.scopes.iter_mut().zip(before) {
            for (local, before) in scope.iter_mut().zip(before) {
                local.gone = local.gone && *before;
            }
        }
    }

    /// Back to what was known before a way out of the function was written.
    fn set_gone(&mut self, before: &[Vec<bool>]) {
        for (scope, before) in self.scopes.iter_mut().zip(before) {
            for (local, before) in scope.iter_mut().zip(before) {
                local.gone = *before;
            }
        }
    }

    /// A loop body runs again: what was moved before it may have a value by then.
    fn nothing_gone(&mut self) {
        for local in self.scopes.iter_mut().flatten() {
            local.gone = false;
        }
    }

    fn local_mut(&mut self, name: &str) -> &mut Local {
        self.scopes.iter_mut().rev().find_map(|scope| scope.iter_mut().rev().find(|local| local.name == name)).expect("names are checked before the back end runs")
    }

    /// A value of `ty` the function being written may keep on its stack.
    fn on_stack(&mut self, ty: &Ty) {
        let bytes = match ty {
            Ty::Read(_) | Ty::Ref(_) => 8,
            ty => crate::check::value_layout(ty, self.layouts).map_or(u64::MAX, |(size, _)| size),
        };
        self.frame = self.frame.saturating_add(bytes);
    }

    fn local(&self, name: &str) -> &Local {
        self.scopes.iter().rev().find_map(|scope| scope.iter().rev().find(|local| local.name == name)).expect("names are checked before the back end runs")
    }

    fn declare(&mut self, name: &str, ty: Ty) -> String {
        self.on_stack(&ty);
        self.temps += 1;
        let cname = format!("v_{}_{}", local_cname(name), self.temps);
        if self.unwinds && self.awaits.is_some() && self.droppable(&ty) {
            self.frame_dropped(&cname, &ty);
        }
        self.scopes.last_mut().expect("an open scope").push(Local { name: name.to_string(), cname: cname.clone(), ty, gone: false, drop: None });
        cname
    }

    /// A block: its own scope, and at its end the drops of what it declared.
    fn block(&mut self, block: &'a Block, depth: usize, out: &mut String) -> Res<()> {
        self.block_with(block, depth, out, Vec::new())
    }

    /// A block that starts with names of its own: those of `if x is Circle(r)`. Each comes
    /// with the C line that declares it.
    fn block_with(&mut self, block: &'a Block, depth: usize, out: &mut String, names: Vec<(Local, String)>) -> Res<()> {
        let before = self.gone();
        self.scopes.push(Vec::new());
        for (local, line) in names {
            let _ = writeln!(out, "{}{line}", "    ".repeat(depth));
            self.scopes.last_mut().expect("an open scope").push(local);
        }
        self.stmts(block, depth, out)?;
        if !ends_by_leaving(block) {
            let pad = "    ".repeat(depth);
            for line in self.drops(self.scopes.len() - 1) {
                let _ = writeln!(out, "{pad}{line}");
            }
        }
        self.scopes.pop();
        self.gone_only_if(&before);
        Ok(())
    }

    fn stmts(&mut self, block: &'a Block, depth: usize, out: &mut String) -> Res<()> {
        for stmt in block {
            self.stmt(stmt, depth, out)?;
        }
        Ok(())
    }

    /// Writes the lines that go before the statement and forgets them.
    fn flush_pre(&mut self, pad: &str, out: &mut String) {
        for line in self.pre.drain(..) {
            let _ = writeln!(out, "{pad}{line}");
        }
    }

    /// Writes the lines that go after the statement and forgets them. In the value of an arm,
    /// the borrows of `shared checked` values are kept for the end of the statement.
    fn flush_post(&mut self, pad: &str, out: &mut String) {
        let kept = self.in_arm > 0;
        let mut later = Vec::new();
        // What the statement made ends newest first (choice 2351).
        for line in std::mem::take(&mut self.post).into_iter().rev() {
            match kept && lets_go_of_borrow(&line) {
                true => later.push(line),
                false => {
                    let _ = writeln!(out, "{pad}{line}");
                }
            }
        }
        later.reverse();
        self.post = later;
    }

    /// A statement. What it lent of `shared checked` values is let go at its end (the lines
    /// in `post`); the borrows are then forgotten.
    fn stmt(&mut self, stmt: &'a Stmt, depth: usize, out: &mut String) -> Res<()> {
        let from = self.guards.len();
        let outer = (std::mem::replace(&mut self.stmt_scope, self.scopes.len().checked_sub(1)), std::mem::take(&mut self.in_arm));
        self.reserving = None;
        self.line_mark(stmt.span, out);
        let start = out.len();
        let named = match &stmt.kind {
            StmtKind::While { label: Some(label), .. } | StmtKind::For { label: Some(label), .. } | StmtKind::ForEach { label: Some(label), .. } => {
                let (end, next) = (self.temp(), self.temp());
                self.loop_names.push(NamedLoop { name: label.name.clone(), index: self.loops.len(), end: (end, false), next: (next, false) });
                true
            }
            _ => false,
        };
        // A loop that puts nothing into the block of the output, where the block may hold
        // something of this thread, is given it once before, not at each call of C (2406).
        let quiet_loop = !self.clean && matches!(stmt.kind, StmtKind::While { .. } | StmtKind::For { .. } | StmtKind::ForEach { .. }) && self.quiet.quiet_loop(stmt);
        if quiet_loop {
            let _ = writeln!(out, "{}sg_out_give();", "    ".repeat(depth));
            self.clean = true;
        }
        let written = self.stmt_in(stmt, depth, out);
        if quiet_loop {
            self.clean = false;
        }
        (self.stmt_scope, self.in_arm) = outer;
        if named {
            self.loop_names.pop();
        }
        // What an arm lent and kept for the end of the statement is let go here.
        let pending: Vec<String> = self.guards[from.min(self.guards.len())..].iter().map(|name| format!("sg_unlend(&{name});")).filter(|line| self.post.contains(line)).collect();
        if !pending.is_empty() {
            self.post.retain(|line| !pending.contains(line));
            let _ = writeln!(out, "{}{}", "    ".repeat(depth), pending.join(" "));
        }
        if let (Some(stmts), Some(text)) = (&mut self.written_stmts, out.get(start..)) {
            stmts.push((stmt.span, self.in_func.clone(), text.to_string()));
        }
        self.end_guards(from);
        // The writers the statement dropped are closed before the next one.
        let leaves = matches!(stmt.kind, StmtKind::Return(_) | StmtKind::Break(_) | StmtKind::Continue(_));
        if let Some(line) = self.closing_line().filter(|_| !leaves && !self.in_lock() && self.stmt_mentions_writer(stmt, false)) {
            let _ = writeln!(out, "{}{line}", "    ".repeat(depth));
        }
        written
    }

    fn stmt_in(&mut self, stmt: &'a Stmt, depth: usize, out: &mut String) -> Res<()> {
        let pad = "    ".repeat(depth);
        match &stmt.kind {
            // `read x as n { }`: what the `shared` value holds, lent for the block (the borrow is
            // let go after it, with the statement), under a name.
            // `lock a as x, b as y { }`: each value is taken by its mutex for the block, two or
            // more in the order of their addresses, and given back after the block and on every
            // way out of it (a `Local` whose drop line gives them back). The same value twice
            // is a panic at the second.
            StmtKind::Lock { items, when, awaited, body, token, cancelled } => {
                // The token is lent before the locks are taken (2386).
                let token = match token {
                    Some(token) => {
                        let value = self.value(token)?;
                        let temp = self.temp();
                        self.pre.push(format!("sg_cancel* {temp} = (*{value});"));
                        Some(temp)
                    }
                    None => None,
                };
                let mut pointers = Vec::new();
                let mut names = Vec::new();
                let mut reads = Vec::new();
                for item in items {
                    let Ty::Shared(held, _) = item.value.ty.strip_borrow() else { unreachable!("the checker locks only a `shared locked` value") };
                    let Ty::Locked(held) = &**held else { unreachable!("the checker locks only a `shared locked` value") };
                    let held = (**held).clone();
                    let place = match &item.value.kind {
                        ExprKind::Static(name) => self.static_at(name, item.value.span)?,
                        _ => self.look(&item.value)?,
                    };
                    let temp = self.temp();
                    let ctype = self.ctype(&held, item.value.span)?;
                    self.pre.push(format!("{ctype}* {temp} = {place};"));
                    if when.is_some() {
                        reads.push(self.borrowed_name(&item.name, Ty::Read(Box::new(held.clone())), &format!("(*{temp})"), item.name_span)?);
                    }
                    let (local, mut line) = self.borrowed_name(&item.name, Ty::Ref(Box::new(held)), &format!("(*{temp})"), item.name_span)?;
                    // With `when` the name is used by the condition, and the block may not use it.
                    if when.is_some() {
                        line.push_str(&format!(" (void){};", local.cname));
                    }
                    names.push((local, line));
                    pointers.push(temp);
                }
                for second in 1..items.len() {
                    for first in 0..second {
                        let loc = self.loc(items[second].value.span);
                        let (a, b) = (c_string(&items[first].name), c_string(&items[second].name));
                        self.pre.push(format!("if ((void*){} == (void*){}) sg_lock_twice({a}, {b}, {loc});", pointers[first], pointers[second]));
                    }
                }
                // `when`: the values in a list, and a link for each in the list of its waiters;
                // an async function comes back to take the locks again.
                let mut cancel: Option<(String, String)> = None;
                let waits = match when {
                    Some(_) => {
                        self.made.extend(["when".to_string(), "tasks".to_string()]);
                        let (links, values, count) = (self.temp(), self.temp(), pointers.len());
                        self.pre.push(format!("sg_when_link {links}[{count}];"));
                        self.pre.push(format!("void* {values}[{count}];"));
                        for (at, pointer) in pointers.iter().enumerate() {
                            self.pre.push(format!("{values}[{at}] = {pointer};"));
                        }
                        if let Some(token) = &token {
                            self.made.insert("when told".to_string());
                            let (told, cut) = (self.temp(), self.temp());
                            self.pre.push(format!("sg_when_told {told};"));
                            self.pre.push(format!("sg_when_told_init(&{told}, {token});"));
                            self.pre.push(format!("bool {cut} = false;"));
                            cancel = Some((told, cut));
                        }
                        if *awaited {
                            self.resume_point(stmt.span);
                        }
                        Some((links, values, count))
                    }
                    None => None,
                };
                let take = match pointers.as_slice() {
                    [one] => format!("sg_take({one});"),
                    [a, b] => format!("sg_take_two({a}, {b});"),
                    _ => {
                        let temp = self.temp();
                        format!("void* {temp}[] = {{ {} }}; sg_take_all({temp}, {});", pointers.join(", "), pointers.len())
                    }
                };
                self.pre.push(take);
                self.flush_pre(&pad, out);
                let kept = self.hold();
                let give = pointers.iter().map(|pointer| format!("sg_give({pointer});")).collect::<Vec<_>>().join(" ");
                // Named `lock`, which no variable can be: what it gives back is a lock.
                self.scopes.push(vec![Local { name: "lock".to_string(), cname: String::new(), ty: Ty::Void, gone: false, drop: Some(give.clone()) }]);
                let _ = writeln!(out, "{pad}{{");
                let told = cancel.as_ref().map(|(told, cut)| (told.as_str(), cut.as_str()));
                if let (Some(when), Some((links, values, count))) = (when, waits) {
                    self.lock_when(when, stmt.span, items, reads, (&links, &values, count), *awaited, told, depth + 1, out)?;
                }
                match (&cancel, cancelled) {
                    // Cancelled first: the locks are let go, and `cancelled` runs after the block.
                    (Some((_, cut)), Some(cancelled)) => {
                        let _ = writeln!(out, "{pad}    if ({cut}) {{ {give} }} else {{");
                        self.block_with(body, depth + 2, out, names)?;
                        self.scopes.pop();
                        if !ends_by_leaving(body) {
                            let _ = writeln!(out, "{pad}        {give}");
                        }
                        let _ = writeln!(out, "{pad}    }}");
                        self.release(kept, &format!("{pad}    "), out);
                        let _ = writeln!(out, "{pad}}}");
                        let _ = writeln!(out, "{pad}if ({cut}) {{");
                        self.block(cancelled, depth + 1, out)?;
                        let _ = writeln!(out, "{pad}}}");
                    }
                    _ => {
                        self.block_with(body, depth + 1, out, names)?;
                        self.scopes.pop();
                        if !ends_by_leaving(body) {
                            let _ = writeln!(out, "{pad}    {give}");
                        }
                        self.release(kept, &format!("{pad}    "), out);
                        let _ = writeln!(out, "{pad}}}");
                    }
                }
            }
            // A block of its own: what is declared in it ends with it.
            // A const of a block lies with the others, outside the functions.
            StmtKind::Const { .. } | StmtKind::Static { .. } => {}
            StmtKind::Unsafe(body) => {
                let _ = writeln!(out, "{pad}{{");
                self.block(body, depth + 1, out)?;
                let _ = writeln!(out, "{pad}}}");
            }
            StmtKind::As { mutable, value, name, name_span, body } => {
                let Ty::Shared(held, _) = value.ty.strip_borrow() else { unreachable!("the checker opens only a `shared` value") };
                let held = (**held).clone();
                let place = self.look(value)?;
                let ty = if *mutable { Ty::Ref(Box::new(held)) } else { Ty::Read(Box::new(held)) };
                let named = self.borrowed_name(name, ty, &format!("(*{place})"), *name_span)?;
                self.flush_pre(&pad, out);
                let kept = self.hold();
                let _ = writeln!(out, "{pad}{{");
                self.block_with(body, depth + 1, out, vec![named])?;
                self.release(kept, &format!("{pad}    "), out);
                let _ = writeln!(out, "{pad}}}");
            }
            StmtKind::Let { ty, name, init, .. } => {
                let init = bare(init);
                let ty = match ty {
                    Some(written) => self.written(written)?,
                    None => init.ty.clone(),
                };
                if ty == Ty::Fmt {
                    return self.keep_line(name, init, &pad, out);
                }
                let ctype = self.ctype(&ty, init.span)?;
                // A `match` (or `?:`) writes its value into the variable; the variable is in
                // scope only after it, so an arm that leaves does not drop it.
                if branches(init) {
                    self.temps += 1;
                    let cname = format!("v_{}_{}", local_cname(name), self.temps);
                    let attr = self.cleanup(&cname, &ty);
                    let zero = if attr.is_empty() { "" } else { " = {0}" };
                    let _ = writeln!(out, "{pad}{ctype} {cname}{attr}{zero};");
                    self.branch_stmt(init, &Dest::Place(cname.clone(), ty.clone()), depth, out)?;
                    self.on_stack(&ty);
                    self.scopes.last_mut().expect("an open scope").push(Local { name: name.clone(), cname, ty, gone: false, drop: None });
                    return Ok(());
                }
                let value = self.head_value(init, &ty)?;
                self.flush_pre(&pad, out);
                let cname = self.declare(name, ty.clone());
                let attr = self.cleanup(&cname, &ty);
                let _ = writeln!(out, "{pad}{ctype} {cname}{attr} = {value};");
                self.flush_post(&pad, out);
            }
            StmtKind::Assign { target, op, value, through } => {
                // A `read` variable pointed at something else: the variable itself is assigned.
                let rebound = match &target.kind {
                    ExprKind::Var(name) if !through => Some(self.local(name)).filter(|local| local.ty.is_borrow()).map(|local| (local.cname.clone(), local.ty.clone())),
                    _ => None,
                };
                // A field that borrows is pointed at something else, as a `read` variable is
                // (`slot.text = read other`): the field itself is written, not what it points at.
                let field = match &target.kind {
                    ExprKind::Field { recv, name, .. } if target.ty.is_borrow() => Some((recv, name)),
                    _ => None,
                };
                // The same of an item that borrows (`words[0] = read other`, a `List<read string>`):
                // the item is pointed at something else, and what it pointed at is not dropped
                // (choice 2601).
                let item = matches!(target.kind, ExprKind::Index { .. }) && target.ty.is_borrow();
                let rebinds = rebound.is_some() || field.is_some() || item;
                // The right side is computed first, then the place is found (Rust's order): the
                // address of an item is taken only once the right side, which may grow the list,
                // is done.
                let held = match (&rebound, &target.kind) {
                    (Some((_, ty)), _) => ty.clone(),
                    _ if field.is_some() || item => target.ty.clone(),
                    (None, ExprKind::Var(name)) => self.local(name).ty.strip_borrow().clone(),
                    (None, _) => target.ty.strip_borrow().clone(),
                };
                let new = if branches(value) {
                    let (ctype, temp) = (self.ctype(&held, value.span)?, self.temp());
                    let _ = writeln!(out, "{pad}{ctype} {temp};");
                    self.branch_stmt(value, &Dest::Place(temp.clone(), held.clone()), depth, out)?;
                    temp
                } else {
                    let new = self.head_value(value, &held)?;
                    match &target.kind {
                        ExprKind::Var(_) => new,
                        _ => {
                            let (ctype, temp) = (self.ctype(&held, value.span)?, self.temp());
                            self.pre.push(format!("{ctype} {temp} = {new};"));
                            temp
                        }
                    }
                };
                let (place, held) = match (rebound, field) {
                    (Some(variable), _) => variable,
                    (None, Some((recv, name))) => (self.field_place(recv, name)?, held),
                    (None, None) if item => (self.slot(target)?.0, held),
                    (None, None) => self.slot(target)?,
                };
                // A bit field takes only what fits its bits, in a debug build.
                let fits = |emitter: &mut Self, value: String| match emitter.bit_field(target) {
                    Some((width, ty)) if emitter.checked => {
                        let loc = emitter.loc(stmt.span);
                        format!("({})sg_bits_{}({value}, {width}, {loc})", int_ctype(ty), if ty.signed() { "s" } else { "u" })
                    }
                    _ => value,
                };
                let new = if op.is_none() { fits(self, new) } else { new };
                self.flush_pre(&pad, out);
                match op {
                    // The new value is ready before the old one is dropped: it may be made from it.
                    None if self.droppable(&held) && !rebinds => {
                        let (ctype, temp) = (self.ctype(&held, target.span)?, self.temp());
                        let _ = writeln!(out, "{pad}{{ {ctype} {temp} = {new}; {} {place} = {temp}; }}", self.drop_of(&held, &place));
                    }
                    None => {
                        let _ = writeln!(out, "{pad}{place} = {new};");
                    }
                    Some(op) => {
                        let operation = match held {
                            // A sum that cannot overflow in this copy of its loop.
                            Ty::Int(ty) if self.unchecked.iter().any(|step| std::ptr::eq(*step, stmt)) => {
                                let checked = std::mem::replace(&mut self.checked, false);
                                let operation = self.arithmetic(*op, ty, &place, &new, stmt.span);
                                self.checked = checked;
                                operation
                            }
                            Ty::Int(ty) => self.arithmetic(*op, ty, &place, &new, stmt.span),
                            Ty::Float(ty) => fractional(*op, ty, &place, &new),
                            // `access |= Access.Write`: the operator on the bits of the two sets.
                            Ty::Enum(_) if self.flags(&held).is_some() => {
                                let (numbers, _) = self.flags(&held).expect("tested above");
                                format!("(({}){{ .tag = ({})(({place}).tag {} ({new}).tag) }})", self.ctype(&held, stmt.span)?, int_ctype(numbers), op.symbol())
                            }
                            _ => return Err(not_yet(stmt.span, "this assignment")),
                        };
                        let operation = fits(self, operation);
                        let _ = writeln!(out, "{pad}{place} = {operation};");
                    }
                }
                self.flush_post(&pad, out);
            }
            // An `if` on the operating system writes only the branch of this one: the other may
            // call what this system does not have.
            StmtKind::If { cond: Expr { kind: ExprKind::Call { callee: Callee::Os(os), .. } | ExprKind::Method { callee: Callee::Os(os), .. }, .. }, then, els, .. } => {
                let taken = match self.runs_on(*os) {
                    true => Some(then),
                    false => els.as_ref(),
                };
                if let Some(taken) = taken {
                    let _ = writeln!(out, "{pad}{{");
                    self.block(taken, depth + 1, out)?;
                    let _ = writeln!(out, "{pad}}}");
                }
            }
            StmtKind::If { cond, then, els, after } => {
                let (mut cond, names, chained, decls) = self.condition(cond, !after.is_empty())?;
                for line in decls {
                    let _ = writeln!(out, "{pad}{line}");
                }
                self.flush_pre(&pad, out);
                let mut kept = None;
                if !self.post.is_empty() {
                    let temp = self.temp();
                    let _ = writeln!(out, "{pad}bool {temp} = {cond};");
                    // The names of `x is Circle(r)` point into the value: it stays until
                    // the `if` is done.
                    if names.is_empty() && !chained {
                        self.flush_post(&pad, out);
                    } else {
                        kept = self.hold();
                    }
                    cond = temp;
                }
                let _ = writeln!(out, "{pad}if ({cond}) {{");
                self.block_with(then, depth + 1, out, names)?;
                if let Some(els) = els {
                    let _ = writeln!(out, "{pad}}} else {{");
                    self.block(els, depth + 1, out)?;
                }
                let _ = writeln!(out, "{pad}}}");
                // The value with no name that the names kept after the `if` look at stays
                // until the block around it ends.
                let lasting = match (kept, after.is_empty()) {
                    (Some(_), false) => self.scopes.pop(),
                    (kept, _) => {
                        self.release(kept, &pad, out);
                        None
                    }
                };
                if chained {
                    self.keep_names(after);
                }
                self.scopes.last_mut().expect("an open scope").extend(lasting.into_iter().flatten());
            }
            StmtKind::While { cond, body, after, .. } => {
                self.nothing_gone();
                let (cond, names, chained, decls) = self.condition(cond, !after.is_empty())?;
                // Declared before the loop, so that the code after it sees the names that
                // `after` lists.
                for line in decls {
                    let _ = writeln!(out, "{pad}{line}");
                }
                self.loops.push(self.scopes.len());
                let mut kept = None;
                if self.pre.is_empty() && self.post.is_empty() {
                    let _ = writeln!(out, "{pad}while ({cond}) {{");
                } else {
                    // The condition needs temporaries: they are made and dropped in every round.
                    let (inner, temp) = (format!("{pad}    "), self.temp());
                    let _ = writeln!(out, "{pad}while (1) {{");
                    self.flush_pre(&inner, out);
                    let _ = writeln!(out, "{inner}bool {temp} = {cond};");
                    if names.is_empty() && !chained {
                        self.flush_post(&inner, out);
                        let _ = writeln!(out, "{inner}if (!{temp}) break;");
                    } else {
                        // The names point into the value: it stays for the round.
                        let _ = writeln!(out, "{inner}if (!{temp}) {{ {} break; }}", newest_first(&self.post));
                        kept = self.hold();
                    }
                }
                self.block_with(body, depth + 1, out, names)?;
                self.release(kept, &format!("{pad}    "), out);
                self.next_round_label(&format!("{pad}    "), out);
                self.loops.pop();
                let _ = writeln!(out, "{pad}}}");
                self.loop_end_label(&pad, out);
                if chained {
                    self.keep_names(after);
                }
            }
            StmtKind::For { var, from, to, body, reversed: true, .. } => {
                // `(a..b).reversed()`: the ends are computed once, the left first; the upper end
                // is taken down by one before each round, so it never goes below the lower one
                // and cannot overflow, on an unsigned type and at `MinValue` too.
                let ty = self.ctype(&from.ty, from.span)?;
                let (low, high) = (self.temp(), self.temp());
                let (from_value, to_value) = (self.value(from)?, self.value(to)?);
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}{ty} {low} = {from_value}; {ty} {high} = {to_value};");
                self.flush_post(&pad, out);
                self.nothing_gone();
                let _ = writeln!(out, "{pad}while ({high} > {low}) {{");
                let _ = writeln!(out, "{pad}    {high}--;");
                self.temps += 1;
                let cname = format!("v_{}_{}", local_cname(var), self.temps);
                let line = format!("{ty} {cname} = {high};{}", unnamed(var, &cname));
                let local = Local { name: var.clone(), cname, ty: from.ty.clone(), gone: false, drop: None };
                self.loops.push(self.scopes.len());
                self.block_with(body, depth + 1, out, vec![(local, line)])?;
                self.next_round_label(&format!("{pad}    "), out);
                self.loops.pop();
                let _ = writeln!(out, "{pad}}}");
                self.loop_end_label(&pad, out);
                let _ = writeln!(out, "{pad}}}");
            }
            StmtKind::For { var, from, to, body, .. } => {
                // The ends are computed once; the counter stops before the end, so it cannot
                // overflow. The variable is a copy of the counter made in each round: the body
                // may change it without changing the rounds, as in the interpreter.
                let ty = self.ctype(&from.ty, from.span)?;
                let (counter, end) = (self.temp(), self.temp());
                let (from_value, to_value) = (self.value(from)?, self.value(to)?);
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}{ty} {counter} = {from_value}; {ty} {end} = {to_value};");
                self.flush_post(&pad, out);
                self.nothing_gone();
                let Ty::Int(counter_ty) = from.ty else { return Err(not_yet(from.span, "a range of this type")) };
                self.counted_loop(&pad, out, (&counter, counter_ty), &format!("{counter} < {end}"), var, body, depth, |this| {
                    this.temps += 1;
                    let cname = format!("v_{}_{}", local_cname(var), this.temps);
                    let line = format!("{ty} {cname} = {counter};{}", unnamed(var, &cname));
                    Ok(vec![(Local { name: var.clone(), cname, ty: from.ty.clone(), gone: false, drop: None }, line)])
                })?;
                let _ = writeln!(out, "{pad}}}");
            }
            // `for flag in access`: the set copied, then each flag of one bit, in the order the
            // enum writes them, that the copy has (choice 2782). Nothing is made on the heap.
            StmtKind::ForEach { var, iter, body, over: Some(over), .. } => self.for_iterator(var, iter, body, over, depth, out)?,
            StmtKind::ForEach { var, iter, body, .. } if self.flags(&iter.ty).is_some() => {
                let (numbers, _) = self.flags(&iter.ty).expect("tested above");
                let Ty::Enum(owner) = &iter.ty else { unreachable!("a set of flags is an enum") };
                let decl = self.enums[owner.as_str()];
                let bits: Vec<String> = crate::check::variant_numbers(decl, self.consts).into_iter().filter(|number| *number > 0 && number & (number - 1) == 0).map(|number| int_literal(number, numbers)).collect();
                let set_c = self.ctype(&iter.ty, iter.span)?;
                let (it, at, flags) = (self.temp(), self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                let value = self.first(iter, true)?;
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{inner}{set_c} {it} = {value};");
                self.flush_post(&inner, out);
                let _ = writeln!(out, "{inner}static const {} {flags}[{}] = {{ {} }};", int_ctype(numbers), bits.len().max(1), if bits.is_empty() { "0".to_string() } else { bits.join(", ") });
                let _ = writeln!(out, "{inner}for (int64_t {at} = 0; {at} < {}; {at}++) {{", bits.len());
                let _ = writeln!(out, "{inner}    if (!({it}.tag & {flags}[{at}])) continue;");
                self.temps += 1;
                let cname = format!("v_{}_{}", local_cname(var), self.temps);
                let line = format!("{set_c} {cname} = {{ .tag = {flags}[{at}] }};{}", unnamed(var, &cname));
                let local = Local { name: var.clone(), cname, ty: iter.ty.clone(), gone: false, drop: None };
                self.loops.push(self.scopes.len());
                self.block_with(body, depth + 2, out, vec![(local, line)])?;
                self.next_round_label(&format!("{inner}    "), out);
                self.loops.pop();
                let _ = writeln!(out, "{inner}}}\n{pad}}}");
                self.loop_end_label(&pad, out);
            }
            StmtKind::ForEach { var, iter, body, by, .. } if table_behind(&iter.ty).is_some_and(|(_, boxes)| by.is_some() || boxes == 0) => {
                let table = table_behind(&iter.ty).expect("just tested").0.clone();
                let (table_c, name) = (self.ctype(&table, iter.span)?, mangle(&table).expect("it has a C type"));
                // A map gives its entries (a key and a value), a set its items.
                let (item, at_item) = match &table {
                    Ty::Map(key, value) => (Ty::Entry(key.clone(), value.clone()), ""),
                    Ty::Set(key) => ((**key).clone(), ".m_key"),
                    _ => unreachable!("it is a table"),
                };
                let (it, at) = (self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                match by {
                    Some(mode) => {
                        let address = self.loop_address(iter)?;
                        self.flush_pre(&pad, out);
                        let kept = self.hold();
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}const {table_c}* {it} = {address}; int64_t {at} = 0;");
                        let ty = if *mode == Mode::Ref { Ty::Ref(Box::new(item)) } else { Ty::Read(Box::new(item)) };
                        let place = format!("{it}->entries[{at}]{at_item}");
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {it}->len"), var, body, depth + 1, |this| Ok(vec![this.loop_name(var, ty.clone(), &place, iter.span)?]))?;
                        self.release(kept, &inner, out);
                        let _ = writeln!(out, "{pad}}}");
                    }
                    None => {
                        let value = self.first(iter, true)?;
                        self.flush_pre(&pad, out);
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}{table_c} {it} = {value}; int64_t {at} = 0;");
                        self.flush_post(&inner, out);
                        let rest = format!("sg_drop_from_{name}(&{it}, {at} + 1);");
                        self.scopes.push(vec![Local { name: String::new(), cname: it.clone(), ty: table.clone(), gone: false, drop: Some(rest.clone()) }]);
                        let item_c = self.ctype(&item, iter.span)?;
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {it}.len"), var, body, depth + 1, |this| {
                            this.temps += 1;
                            let cname = format!("v_{}_{}", local_cname(var), this.temps);
                            let line = format!("{item_c} {cname} = {it}.entries[{at}]{at_item};{}", unnamed(var, &cname));
                            Ok(vec![(Local { name: var.clone(), cname, ty: item.clone(), gone: false, drop: None }, line)])
                        })?;
                        self.scopes.pop();
                        let _ = writeln!(out, "{inner}{rest}\n{pad}}}");
                    }
                }
            }
            StmtKind::ForEach { var, iter, body, by, .. } if items_behind(&iter.ty).is_some() => {
                let items = items_behind(&iter.ty).expect("just tested").clone();
                let (Ty::Array(item, _) | Ty::Slice(item)) = &items else { unreachable!("it is an array or a slice") };
                let (it, at) = (self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                match by {
                    // Borrowed items are gone over through a window, one position after the
                    // other; an array that is lent gives a window onto all of it.
                    Some(mode) => {
                        let window_c = self.ctype(&Ty::Slice(item.clone()), iter.span)?;
                        let window = self.window(iter)?;
                        self.flush_pre(&pad, out);
                        let kept = self.hold();
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}{window_c} {it} = {window}; int64_t {at} = 0;");
                        let ty = if *mode == Mode::Ref { Ty::Ref(item.clone()) } else { Ty::Read(item.clone()) };
                        let place = format!("{it}.ptr[{at}]");
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {it}.len"), var, body, depth + 1, |this| Ok(vec![this.loop_name(var, ty.clone(), &place, iter.span)?]))?;
                        self.release(kept, &inner, out);
                        let _ = writeln!(out, "{pad}}}");
                    }
                    // An array that is handed over gives each item to the round it is for;
                    // the items after the one of this round are freed when the loop is left.
                    None => {
                        let Ty::Array(_, length) = &iter.ty else { return Err(not_yet(iter.span, &format!("a `for` over a `{}`", iter.ty))) };
                        let (array_c, held, name) = (self.ctype(&iter.ty, iter.span)?, self.ctype(item, iter.span)?, mangle(&iter.ty).expect("it has a C type"));
                        let value = self.first(iter, true)?;
                        self.flush_pre(&pad, out);
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}{array_c} {it} = {value}; int64_t {at} = 0;");
                        self.flush_post(&inner, out);
                        let rest = self.droppable(item).then(|| format!("sg_drop_from_{name}(&{it}, {at} + 1);"));
                        self.scopes.push(vec![Local { name: String::new(), cname: it.clone(), ty: Ty::Void, gone: false, drop: rest.clone() }]);
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {length}"), var, body, depth + 1, |this| {
                            this.temps += 1;
                            let cname = format!("v_{}_{}", local_cname(var), this.temps);
                            let line = format!("{held} {cname} = {it}.items[{at}];{}", unnamed(var, &cname));
                            Ok(vec![(Local { name: var.clone(), cname, ty: (**item).clone(), gone: false, drop: None }, line)])
                        })?;
                        self.scopes.pop();
                        if let Some(rest) = rest {
                            let _ = writeln!(out, "{inner}{rest}");
                        }
                        let _ = writeln!(out, "{pad}}}");
                    }
                }
            }
            // `for x in jobs`: an item after the other, until every sender has ended and nothing
            // is left. A channel the loop is handed (a value with no name) ends with it.
            StmtKind::ForEach { var, iter, body, .. } if matches!(iter.ty.strip_borrow(), Ty::Channel(_)) => {
                let Ty::Channel(item) = iter.ty.strip_borrow().clone() else { unreachable!("tested above") };
                let item = *item;
                let held = self.ctype(&item, iter.span)?;
                let (it, at) = (self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                let owns = !iter.ty.is_borrow() && (iter.moved || !iter.is_place());
                let chan = match owns {
                    true => self.first(iter, true)?,
                    false => format!("(*{})", self.list_address(iter)?),
                };
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{inner}sg_chan* {it} = {chan}; {held} {at};");
                self.flush_post(&inner, out);
                if owns {
                    self.scopes.push(vec![Local { name: String::new(), cname: it.clone(), ty: Ty::Channel(Box::new(item.clone())), gone: false, drop: Some(format!("sg_chan_less({it}, false);")) }]);
                }
                let loc = self.loc(iter.span);
                let _ = writeln!(out, "{inner}while (sg_chan_receive({it}, &{at}, NULL, {loc}) == 1) {{");
                self.temps += 1;
                let cname = format!("v_{}_{}", local_cname(var), self.temps);
                let line = format!("{held} {cname} = {at};{}", unnamed(var, &cname));
                let local = Local { name: var.clone(), cname, ty: item.clone(), gone: false, drop: None };
                self.loops.push(self.scopes.len());
                self.block_with(body, depth + 2, out, vec![(local, line)])?;
                self.next_round_label(&format!("{inner}    "), out);
                self.loops.pop();
                let _ = writeln!(out, "{inner}}}");
                if owns {
                    self.scopes.pop();
                    let _ = writeln!(out, "{inner}sg_chan_less({it}, false);");
                }
                let _ = writeln!(out, "{pad}}}");
                self.loop_end_label(&pad, out);
            }
            // What goes over a text gives one part after the other, until it has none.
            StmtKind::ForEach { var, iter, body, .. } if matches!(iter.ty, Ty::TextIter(_)) => {
                let Ty::TextIter(kind) = iter.ty else { unreachable!("tested above") };
                let item = kind.item();
                if kind == TextIter::ReadLines {
                    self.read_lines_glue(iter.span)?;
                }
                let iter_c = self.ctype(&iter.ty, iter.span)?;
                let (held, it, at) = (self.ctype(&item, iter.span)?, self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                let value = self.first(iter, true)?;
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{inner}{iter_c} {it} = {value}; {held} {at};");
                self.flush_post(&inner, out);
                let _ = writeln!(out, "{inner}while ({}(&{it}, &{at})) {{", next_of(kind));
                self.temps += 1;
                let cname = format!("v_{}_{}", local_cname(var), self.temps);
                let line = format!("{held} {cname} = {at};{}", unnamed(var, &cname));
                let local = Local { name: var.clone(), cname, ty: item, gone: false, drop: None };
                self.loops.push(self.scopes.len());
                self.block_with(body, depth + 2, out, vec![(local, line)])?;
                self.next_round_label(&format!("{inner}    "), out);
                self.loops.pop();
                let _ = writeln!(out, "{inner}}}\n{pad}}}");
                self.loop_end_label(&pad, out);
            }
            StmtKind::ForEach { var, iter, body, by, .. } => {
                let list = match (by, list_behind(&iter.ty)) {
                    (Some(_), Some((list, _))) | (None, Some((list, 0))) => list.clone(),
                    _ => return Err(not_yet(iter.span, &format!("a `for` over a `{}`", iter.ty))),
                };
                let Ty::List(item) = &list else { unreachable!("it is a list") };
                let (list_c, held, name) = (self.ctype(&list, iter.span)?, self.ctype(item, iter.span)?, mangle(&list).expect("it has a C type"));
                let (it, at) = (self.temp(), self.temp());
                let inner = format!("{pad}    ");
                self.nothing_gone();
                match by {
                    // A borrowed list lends its items, one position after the other. The
                    // checker keeps the list from changing while the loop runs.
                    Some(mode) => {
                        let address = self.loop_address(iter)?;
                        self.flush_pre(&pad, out);
                        let kept = self.hold();
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}const {list_c}* {it} = {address}; int64_t {at} = 0;");
                        let ty = if *mode == Mode::Ref { Ty::Ref(item.clone()) } else { Ty::Read(item.clone()) };
                        let place = format!("{it}->ptr[{at}]");
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {it}->len"), var, body, depth + 1, |this| Ok(vec![this.loop_name(var, ty.clone(), &place, iter.span)?]))?;
                        self.release(kept, &inner, out);
                        let _ = writeln!(out, "{pad}}}");
                    }
                    // A list that is handed over gives each item to the round it is for. What
                    // is left of it when the loop ends, or is left early, is freed: the items
                    // after the one of this round, and the block.
                    None => {
                        let value = self.first(iter, true)?;
                        self.flush_pre(&pad, out);
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{inner}{list_c} {it} = {value}; int64_t {at} = 0;");
                        self.flush_post(&inner, out);
                        let rest = format!("sg_drop_from_{name}(&{it}, {at} + 1);");
                        self.scopes.push(vec![Local { name: String::new(), cname: it.clone(), ty: list.clone(), gone: false, drop: Some(rest.clone()) }]);
                        self.counted_loop(&inner, out, (&at, IntTy::Long), &format!("{at} < {it}.len"), var, body, depth + 1, |this| {
                            this.temps += 1;
                            let cname = format!("v_{}_{}", local_cname(var), this.temps);
                            let line = format!("{held} {cname} = {it}.ptr[{at}];{}", unnamed(var, &cname));
                            Ok(vec![(Local { name: var.clone(), cname, ty: (**item).clone(), gone: false, drop: None }, line)])
                        })?;
                        self.scopes.pop();
                        let _ = writeln!(out, "{inner}{rest}\n{pad}}}");
                    }
                }
            }
            StmtKind::Return(Some(value)) if branches(bare(value)) => self.branch_stmt(bare(value), &Dest::Return, depth, out)?,
            StmtKind::Return(value) => {
                for line in self.return_lines(value.as_ref().map(bare), &[], stmt.span)? {
                    let _ = writeln!(out, "{pad}{line}");
                }
            }
            StmtKind::Break(label) | StmtKind::Continue(label) => self.jump(matches!(stmt.kind, StmtKind::Break(_)), label.as_ref().map(|label| label.name.as_str()), &pad, out),
            StmtKind::Yield(value) => self.yield_stmt(value, &pad, out)?,
            StmtKind::Discard(value) => self.unused(bare(value), &pad, out)?,
            StmtKind::Expr(expr) => self.expr_stmt(bare(expr), depth, out)?,
        }
        Ok(())
    }

    /// The first scope of the function being written: of the body of a loop over an iterator
    /// function, when that is what is written, which is a function of C of its own.
    fn floor(&self) -> usize {
        self.body_fns.last().map_or(0, |body| body.base)
    }

    /// The lines that leave the function being written with `value`, a value of C that is
    /// already computed.
    fn leave_lines(&mut self, value: Option<&str>) -> Vec<String> {
        self.ways_out += 1;
        let mut lines = self.drops(self.floor());
        lines.push(self.return_line(value));
        lines
    }

    /// The lines that end the iterator function being written because the loop it gives to
    /// was left: `code` is what the body of that loop returned. In the body of a loop of its
    /// own the number is kept for that loop, which ends the function.
    fn left_lines(&mut self, code: &str) -> Vec<String> {
        self.ways_out += 1;
        match self.body_fns.last().map(|body| (body.id, body.base)) {
            Some((id, base)) => {
                self.body_fns.last().expect("found above").leaves.set(true);
                let mut lines = vec![format!("sg_yl{id} = {code};")];
                lines.extend(self.drops(base));
                lines.push("return 3;".to_string());
                lines
            }
            None => {
                let mut lines = self.drops(0);
                lines.push(format!("return {code};"));
                lines
            }
        }
    }

    /// `yield value`: the body of the loop this copy of the function was made for runs a round
    /// with the value, and the function ends here when the body left the loop (choice 2875).
    fn yield_stmt(&mut self, value: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        let to = self.copy.expect("an iterator function is written as a copy for a loop");
        let (func, owner) = self.iter_funcs.get(&self.copy_of()).copied().expect("the copy of an iterator function");
        let _ = owner;
        let item = self.written(&func.ret)?;
        let given = self.head_value(bare(value), &item)?;
        self.flush_pre(pad, out);
        // A body that never leaves its loop is asked nothing after a round (choice 2880).
        let body = self.body_names[&to].clone();
        if !self.bodies_leave.contains(&to) {
            let _ = writeln!(out, "{pad}(void){body}(sg_y, {given});");
            self.flush_post(pad, out);
            return Ok(());
        }
        let code = self.temp();
        let _ = writeln!(out, "{pad}int {code} = {body}(sg_y, {given});");
        self.flush_post(pad, out);
        let lines = self.left_lines(&code);
        let _ = writeln!(out, "{pad}if ({code}) {{ {} }}", lines.join(" "));
        Ok(())
    }

    /// The name in C of the iterator function the copy being written is one of.
    fn copy_of(&self) -> String {
        let id = self.copy.expect("a copy is being written");
        let name = &self.in_func;
        name.strip_suffix(&format!("_y{id}")).unwrap_or(name).to_string()
    }

    /// `for x in items(read xs) { ... }` over an iterator function (choices 2865-2888). The
    /// body is written as a function of C of its own, which reaches the variables of this
    /// function by their addresses, and the call runs the copy of the iterator function made
    /// for that body: the copy calls the body by its name at each `yield`, so the C compiler
    /// can put the two together, as it does a loop written by hand. A loop that only gives
    /// each item on (`over.passes`) has no body of its own: the function it goes over is
    /// copied for the body this one gives to.
    fn for_iterator(&mut self, var: &'a str, iter: &'a Expr, body: &'a Block, over: &'a Over, depth: usize, out: &mut String) -> Res<()> {
        let pad = "    ".repeat(depth);
        let inner = format!("{pad}    ");
        if over.passes {
            self.copy_passes = true;
            let to = self.copy.expect("a loop that gives its items on is in an iterator function");
            self.iter_site = Some((to, "sg_y".to_string()));
            let call = self.first(iter, true)?;
            self.flush_pre(&pad, out);
            if !self.bodies_leave.contains(&to) {
                let _ = writeln!(out, "{pad}(void){call};");
                self.flush_post(&pad, out);
                return Ok(());
            }
            let code = self.temp();
            let _ = writeln!(out, "{pad}int {code} = {call};");
            self.flush_post(&pad, out);
            let lines = self.left_lines(&code);
            let _ = writeln!(out, "{pad}if ({code}) {{ {} }}", lines.join(" "));
            return Ok(());
        }
        self.iter_sites += 1;
        let id = self.iter_sites;
        // The checker refuses an iterator function that would need a copy for every level it
        // is deep (choice 2879); this is the net under it.
        if id > 100_000 {
            return Err(Diag::error(iter.span, "the copies of the iterator functions of this loop ask for one another without end"));
        }
        // What the function is given is computed before the first round.
        self.nothing_gone();
        self.iter_site = Some((id, format!("&sg_e{id}")));
        let call = self.first(iter, true)?;
        let before: Vec<String> = std::mem::take(&mut self.pre);
        let after: Vec<String> = std::mem::take(&mut self.post).into_iter().rev().collect();
        // The body, as a function. Its guards are its own, and a `break` in it is of this loop.
        let item = over.item.clone();
        let item_c = self.ctype(&item, iter.span)?;
        self.temps += 1;
        let item_name = format!("v_{}_{}", local_cname(var), self.temps);
        let owned = self.unwinds && self.droppable(&item);
        let (param, line) = match owned {
            true => {
                let attr = self.cleanup(&item_name, &item);
                (format!("sg_p_{item_name}"), format!("{item_c} {item_name}{attr} = sg_p_{item_name};{}", unnamed(var, &item_name)))
            }
            false => (item_name.clone(), unnamed(var, &item_name).trim_start().to_string()),
        };
        let local = Local { name: var.to_string(), cname: item_name, ty: item, gone: false, drop: None };
        let guards_before = self.guard_decls.len();
        let break_to = self.break_to.take();
        let unchecked = std::mem::take(&mut self.unchecked);
        self.body_fns.push(BodyFn { id, base: self.scopes.len(), loops: self.loops.len(), jumps: Vec::new(), leaves: std::cell::Cell::new(false) });
        self.loops.push(self.scopes.len());
        let mut text = String::new();
        let written = self.block_with(body, 1, &mut text, vec![(local, line)]);
        self.loops.pop();
        let body_fn = self.body_fns.pop().expect("pushed above");
        if body_fn.leaves.get() {
            self.bodies_leave.insert(id);
        }
        self.break_to = break_to;
        self.unchecked = unchecked;
        written?;
        if !ends_by_leaving(body) {
            text.push_str("    return 0;\n");
        }
        let guards: Vec<String> = self.guard_decls.drain(guards_before..).collect();
        if !guards.is_empty() {
            text.insert_str(0, &format!("    sg_guard {};\n", guards.iter().map(|name| format!("{name} = {{ 0 }}")).collect::<Vec<_>>().join(", ")));
        }
        // What the body reaches of the function around it: the variables it names, where the
        // function around it returns to and where a loop around that one is left, the place a
        // function of the language's module was called from, and what the body of the loop
        // over this function reaches, when this is a copy of an iterator function.
        let mut reached: Vec<(String, String)> = Vec::new();
        let named: Vec<(String, Ty)> = self.scopes.iter().flatten().filter(|local| !local.name.is_empty() && local.ty != Ty::Void && !local.cname.starts_with("(&sg_")).map(|local| (local.cname.clone(), local.ty.clone())).collect();
        for (name, ty) in named {
            if !reached.iter().any(|(other, _)| *other == name) && mentions(&text, &name) {
                let ctype = self.ctype(&ty, iter.span)?;
                reached.push((name, ctype));
            }
        }
        let (ret_slot, left_slot) = (format!("sg_yr{id}"), format!("sg_yl{id}"));
        let returns = mentions(&text, &ret_slot);
        let left = mentions(&text, &left_slot);
        if returns {
            let ret = self.ret.clone();
            reached.push((ret_slot.clone(), self.ctype(&ret, iter.span)?));
        }
        if left {
            reached.push((left_slot.clone(), "int".to_string()));
        }
        if mentions(&text, "sg_caller") {
            reached.push(("sg_caller".to_string(), "const char*".to_string()));
        }
        if let Some(to) = self.copy.filter(|_| mentions(&text, "sg_y")) {
            reached.push(("sg_y".to_string(), format!("struct sg_E{to}*")));
        }
        // The longest names first: a name may be the start of another.
        let mut order: Vec<usize> = (0..reached.len()).collect();
        order.sort_by_key(|&at| std::cmp::Reverse(reached[at].0.len()));
        for &at in &order {
            text = reaching(&text, &reached[at].0, &format!("(*sg_e->p{at})"));
        }
        if self.debug {
            text = nodebug_temps(&text);
        }
        let fields: String = reached.iter().enumerate().map(|(at, (_, ctype))| format!(" {ctype}* p{at};")).collect();
        let _ = writeln!(self.side_protos, "struct sg_E{id} {{{fields} char sg_none; }};");
        // Put into the copy that calls it wherever it is called: the C compiler reads a function
        // by itself first, and there a write through what the body reaches may be a write to
        // anything, which costs a loop its vector form (measured: twice the time of the loop
        // written by hand, and the same time once the two are one).
        let body_name = format!("{}_b{id}", self.written_in);
        self.body_names.insert(id, body_name.clone());
        let head = format!("__attribute__((always_inline)) static inline int {body_name}(struct sg_E{id}* sg_e, {item_c} {param})");
        let _ = writeln!(self.side_protos, "{head};");
        let mut side = std::mem::take(&mut self.side_bodies);
        self.line_mark(iter.span, &mut side);
        let _ = writeln!(side, "{head} {{\n    (void)sg_e;\n{text}}}");
        side.push_str(C_LINES);
        side.push('\n');
        self.side_bodies = side;
        // The loop: the call, and where it goes when the body left it.
        for line in before {
            let _ = writeln!(out, "{pad}{line}");
        }
        let _ = writeln!(out, "{pad}{{");
        if returns {
            let ret = self.ret.clone();
            let _ = writeln!(out, "{inner}{} {ret_slot} = {{ 0 }};", self.ctype(&ret, iter.span)?);
        }
        if left {
            let _ = writeln!(out, "{inner}int {left_slot} = 0;");
        }
        let addresses: String = reached.iter().map(|(name, _)| format!("&({name}), ")).collect();
        let _ = writeln!(out, "{inner}struct sg_E{id} sg_e{id} = {{ {addresses}0 }};");
        // A body that only goes on or leaves its own loop is asked nothing after the loop.
        let code = self.temp();
        let asked = mentions(&text, "return 2;") || left || !body_fn.jumps.is_empty();
        match asked {
            true => {
                let _ = writeln!(out, "{inner}int {code} = {call};");
            }
            false => {
                let _ = writeln!(out, "{inner}(void){call};");
            }
        }
        for line in after {
            let _ = writeln!(out, "{inner}{line}");
        }
        if mentions(&text, "return 2;") {
            let lines = self.leave_lines(returns.then_some(ret_slot.as_str()));
            let _ = writeln!(out, "{inner}if ({code} == 2) {{ {} }}", lines.join(" "));
        }
        if left {
            let lines = self.left_lines(&left_slot);
            let _ = writeln!(out, "{inner}if ({code} == 3) {{ {} }}", lines.join(" "));
        }
        for (at, (name, leaves)) in body_fn.jumps.iter().enumerate() {
            let _ = writeln!(out, "{inner}if ({code} == {}) {{", 4 + at);
            self.jump(*leaves, Some(name), &format!("{inner}    "), out);
            let _ = writeln!(out, "{inner}}}");
        }
        let _ = writeln!(out, "{pad}}}");
        Ok(())
    }

    /// `break` (`leaves`) or `continue`, of the innermost loop or of the one named.
    fn jump(&mut self, leaves: bool, label: Option<&str>, pad: &str, out: &mut String) {
        // A name of a loop around this one: its label in C. The C code of a body that is
        // written twice (`counted_loop`) holds no loop, so these labels are written once.
        let named = label.map(|label| {
            self.loop_names.iter().rposition(|named| named.name == label).expect("the checker finds the loop a name stands for")
        });
        let named = named.filter(|&at| self.loop_names[at].index + 1 < self.loops.len());
        // The loop is the one over an iterator function whose body is being written, or
        // one around it: the body ends, and its number says where the loop goes.
        let target = named.map_or(self.loops.len().saturating_sub(1), |at| self.loop_names[at].index);
        if let Some(body) = self.body_fns.last().filter(|body| target <= body.loops) {
            let (base, own) = (body.base, target == body.loops);
            for line in self.drops(base) {
                let _ = writeln!(out, "{pad}{line}");
            }
            self.ways_out += 1;
            let code = match (own, leaves) {
                (true, false) => 0,
                (true, true) => 1,
                (false, _) => {
                    let name = label.expect("a loop around the innermost one is named");
                    let jumps = &mut self.body_fns.last_mut().expect("found above").jumps;
                    let at = jumps.iter().position(|(other, kind)| other == name && *kind == leaves).unwrap_or_else(|| {
                        jumps.push((name.to_string(), leaves));
                        jumps.len() - 1
                    });
                    4 + at
                }
            };
            if code != 0 {
                self.body_fns.last().expect("found above").leaves.set(true);
            }
            let _ = writeln!(out, "{pad}return {code};");
            return;
        }
        // What the loop body declared ends here, and with a name, what the bodies of the
        // loops it leaves declared.
        let from = match named {
            Some(at) => self.loops[self.loop_names[at].index],
            None => *self.loops.last().expect("the checker allows these only in a loop"),
        };
        for line in self.drops(from) {
            let _ = writeln!(out, "{pad}{line}");
        }
        self.ways_out += 1;
        match (leaves, named, &self.break_to) {
            (_, Some(at), _) => {
                let to = if leaves { &mut self.loop_names[at].end } else { &mut self.loop_names[at].next };
                to.1 = true;
                let _ = writeln!(out, "{pad}goto {};", to.0);
            }
            (true, None, Some((label, _))) => {
                let _ = writeln!(out, "{pad}goto {label};");
                self.break_to = Some((label.clone(), true));
            }
            (true, None, None) => {
                let _ = writeln!(out, "{pad}break;");
            }
            (false, None, _) => {
                let _ = writeln!(out, "{pad}continue;");
            }
        }
    }

    /// The condition of a `const assert` that measures a type, as a constant expression of C:
    /// numbers, consts of numbers, the limits of the integer types, operators and casts.
    fn assert_c(&mut self, expr: &Expr, values: &std::collections::BTreeMap<String, (Ty, ConstVal)>) -> Res<String> {
        Ok(match &expr.kind {
            ExprKind::SizeOf { of, path, .. } if !path.is_empty() => {
                let ctype = self.ctype(of, expr.span)?;
                format!("((int64_t)offsetof({ctype}, {}))", offset_member(path))
            }
            ExprKind::SizeOf { align, of, .. } => {
                let ctype = self.ctype(of, expr.span)?;
                format!("((int64_t){}({ctype}))", if *align { "_Alignof" } else { "sizeof" })
            }
            ExprKind::Constant { ty: Ty::Int(int), name } => match (int, name.as_str()) {
                (IntTy::Nint, "MaxValue") => "INTPTR_MAX".into(),
                (IntTy::Nint, _) => "INTPTR_MIN".into(),
                (IntTy::Nuint, "MaxValue") => "UINTPTR_MAX".into(),
                (IntTy::Nuint, _) => "((uintptr_t)0)".into(),
                (int, "MaxValue") => c_number(int.max()),
                (int, _) => c_number(int.min()),
            },
            ExprKind::Int(n, _) => c_number(*n),
            ExprKind::Bool(b) => if *b { "1" } else { "0" }.into(),
            ExprKind::Const(name) => match values.get(name) {
                Some((_, ConstVal::Int(_, n))) => c_number(*n),
                Some((_, ConstVal::Bool(b))) => if *b { "1" } else { "0" }.into(),
                _ => return Err(not_yet(expr.span, "a const that is not a number in a `const assert` that measures a type")),
            },
            ExprKind::Binary(op, left, right) => format!("({} {} {})", self.assert_c(left, values)?, op.symbol(), self.assert_c(right, values)?),
            ExprKind::Unary(op, inner) => {
                let sign = match op {
                    UnOp::Neg => "-",
                    UnOp::Not => "!",
                    UnOp::BitNot => "~",
                };
                format!("({sign}{})", self.assert_c(inner, values)?)
            }
            ExprKind::Cast { ty, expr: inner } | ExprKind::Widen(ty, inner) => format!("(({})({}))", self.ctype(ty, expr.span)?, self.assert_c(inner, values)?),
            _ => return Err(not_yet(expr.span, "this in a `const assert` that measures a type")),
        })
    }

    /// The named loop being closed, if the innermost loop has a name.
    fn closing_named(&mut self) -> Option<&mut NamedLoop> {
        let index = self.loops.len().checked_sub(1)?;
        self.loop_names.last_mut().filter(|named| named.index == index)
    }

    /// The label a `continue` of a loop inside goes to, at the end of the body of the loop
    /// being closed, written when one goes there.
    fn next_round_label(&mut self, pad: &str, out: &mut String) {
        if let Some(named) = self.closing_named().filter(|named| named.next.1) {
            let _ = writeln!(out, "{pad}{}: ;", named.next.0);
            named.next.1 = false;
        }
    }

    /// The label a `break` of a loop inside goes to, after the loop just closed.
    fn loop_end_label(&mut self, pad: &str, out: &mut String) {
        let index = self.loops.len();
        if let Some(named) = self.loop_names.last_mut().filter(|named| named.index == index && named.end.1) {
            let _ = writeln!(out, "{pad}{}: ;", named.end.0);
            named.end.1 = false;
        }
    }

    /// A loop that goes by a counter declared before it, `counter` (its C name and type),
    /// while `cond` holds, adding one to the counter after each round. `var` is the name the
    /// loop declares (never the counter); `names` gives what the body sees first in each round. Written inside a block at `pad`; the body is a level
    /// deeper.
    ///
    /// In a checked build, when the body adds to sums that cannot overflow for a number of
    /// rounds (see `sums.rs`), the loop is written twice: the first copy runs those rounds
    /// without the tests of the sums, the second takes over with them, and a `break` in the
    /// first leaves both.
    #[allow(clippy::too_many_arguments)]
    fn counted_loop(
        &mut self,
        pad: &str,
        out: &mut String,
        counter: (&str, IntTy),
        cond: &str,
        var: &str,
        body: &'a Block,
        depth: usize,
        mut names: impl FnMut(&mut Self) -> Res<Vec<(Local, String)>>,
    ) -> Res<()> {
        let (at, at_ty) = counter;
        let found = if self.checked {
            sums::sums(body, var, |name| {
                let local = self.scopes.iter().rev().find_map(|scope| scope.iter().rev().find(|local| local.name == name))?;
                match local.ty {
                    Ty::Int(ty) => Some(ty),
                    _ => None,
                }
            })
        } else {
            Vec::new()
        };
        let mut label = None;
        if !found.is_empty() {
            let mut rounds = String::new();
            for sum in &found {
                let local = self.local(sum.name);
                let Ty::Int(ty) = local.ty else { unreachable!("`sums` takes integers only") };
                let steps = format!("sg_steps_{}({}, {}LL, {}LL)", int_name(ty), local.cname, sum.lo, sum.hi);
                rounds = if rounds.is_empty() { steps } else { format!("sg_fewer({rounds}, {steps})") };
            }
            let (stop, end) = (self.temp(), self.temp());
            let names_list = found.iter().map(|sum| format!("`{}`", sum.name)).collect::<Vec<_>>().join(", ");
            let _ = writeln!(out, "{pad}/* {names_list} cannot overflow for this many rounds: they run without the test. */");
            let _ = writeln!(out, "{pad}{} {stop} = sg_upto_{}({at}, {rounds});", int_ctype(at_ty), int_name(at_ty));
            let _ = writeln!(out, "{pad}for (; {at} < {stop} && {cond}; {at}++) {{");
            let lent = names(self)?;
            let unchecked = std::mem::replace(&mut self.unchecked, found.iter().flat_map(|sum| sum.steps.iter().copied()).collect());
            let outer = self.break_to.replace((end.clone(), false));
            self.loops.push(self.scopes.len());
            self.block_with(body, depth + 1, out, lent)?;
            self.loops.pop();
            let used = std::mem::replace(&mut self.break_to, outer).is_some_and(|(_, used)| used);
            self.unchecked = unchecked;
            let _ = writeln!(out, "{pad}}}");
            label = used.then_some(end);
        }
        let _ = writeln!(out, "{pad}for (; {cond}; {at}++) {{");
        let lent = names(self)?;
        // The body of the second copy is its own loop: a `break` in it is a C `break`.
        let outer = self.break_to.take();
        self.loops.push(self.scopes.len());
        self.block_with(body, depth + 1, out, lent)?;
        self.next_round_label(&format!("{pad}    "), out);
        self.loops.pop();
        self.break_to = outer;
        let _ = writeln!(out, "{pad}}}");
        if let Some(label) = label {
            let _ = writeln!(out, "{pad}{label}: ;");
        }
        self.loop_end_label(pad, out);
        Ok(())
    }

    /// An expression that stands as a statement.
    fn expr_stmt(&mut self, expr: &'a Expr, depth: usize, out: &mut String) -> Res<()> {
        let pad = "    ".repeat(depth);
        match &expr.kind {
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if name == "print" => self.print(&args[0], &pad, out)?,
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if name == "printError" => self.print_error(&args[0], &pad, out)?,
            ExprKind::Call { callee: Callee::Plain, name, .. } if name == "exit" => {
                let stop = self.exit(expr)?;
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{stop};");
                self.post.clear();
            }
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if name == "assert" => self.assert(expr, &args[0], &pad, out)?,
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if name == "panic" => {
                let (format, values) = self.format(&args[0])?;
                let loc = self.loc(expr.span);
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}sg_panic_said({loc}, {}{values});", c_string(&format));
                self.post.clear();
            }
            ExprKind::Match { .. } => self.match_stmt(expr, &Dest::Unused, depth, out)?,
            ExprKind::Select { .. } => self.select_stmt(expr, &Dest::Unused, depth, out)?,
            _ => self.unused(expr, &pad, out)?,
        }
        Ok(())
    }

    /// The condition of an `if` or a `while`, and the names it gives to the block: those of
    /// `x is Circle(r)`, declared at the start of the block. When an `is` is part of a chain
    /// of `&&` or `||`, is tested with `not`, or names values that the code after the
    /// statement sees (`keep`), its names are set in the condition instead, and they are in a
    /// scope that the condition opens (the `bool`): the caller closes it after the statement
    /// with `keep_names`. The last part is the lines that declare those names, to be written
    /// before the statement.
    fn condition(&mut self, cond: &'a Expr, keep: bool) -> Res<(String, Names, bool, Vec<String>)> {
        if !keep && matches!(cond.kind, ExprKind::IsVariant { negated: false, .. }) {
            let (test, names) = self.variant_test(cond)?;
            return Ok((test, names, false, Vec::new()));
        }
        if names_in_chain(cond) || names_tested(cond) {
            self.scopes.push(Vec::new());
            let (test, decls) = self.chain(cond, true)?;
            return Ok((test, Vec::new(), true, decls));
        }
        Ok((self.first(cond, true)?, Vec::new(), false, Vec::new()))
    }

    /// Closes the scope that `condition` opened for the names of a chain, and puts the names
    /// that the code after the statement sees in the scope around it.
    fn keep_names(&mut self, after: &[String]) {
        let names = self.scopes.pop().expect("the scope of the condition");
        let around = self.scopes.last_mut().expect("an open scope");
        around.extend(names.into_iter().filter(|local| after.contains(&local.name)));
    }

    /// `a && b && ...` where an `is` names values, or `a || b || ...` where an `is not` does.
    /// Each name is declared before the statement and set where its test holds, so that what
    /// comes after it on the right, the block of an `if` or `while`, `else` and the code after
    /// the statement can use it. The names go in the innermost scope; the lines that declare
    /// them are given back.
    fn chain(&mut self, expr: &'a Expr, head: bool) -> Res<(String, Vec<String>)> {
        let op = match &expr.kind {
            ExprKind::Binary(op @ BinOp::Or, ..) => *op,
            _ => BinOp::And,
        };
        let (mut parts, mut all_decls) = (Vec::new(), Vec::new());
        for (position, part) in links(expr, op).into_iter().enumerate() {
            let named = names_tested(part);
            // What comes after the first part runs only sometimes.
            let before = (self.pre.len(), self.post.len());
            self.maybe += usize::from(position > 0);
            if named && position > 0 {
                self.late = Some((Vec::new(), Vec::new()));
            }
            let value = match (named, position) {
                (true, _) => self.named_test(part),
                (false, 0) => self.first(part, head).map(|value| (value, Vec::new())),
                (false, _) => self.value(part).map(|value| (value, Vec::new())),
            };
            self.maybe -= usize::from(position > 0);
            let (mut value, mut decls) = value?;
            if let Some((made, sets)) = self.late.take() {
                decls.extend(made);
                if !sets.is_empty() {
                    value = format!("({}, {value})", sets.join(", "));
                }
            }
            let value = match position {
                0 => value,
                // The value the names point into is made in the test and dropped with the
                // statement (see `look`): what it adds after the statement stays there.
                _ if named && before.0 != self.pre.len() => {
                    return Err(not_yet(part.span, &format!("an `is` with names on a value made after the first `{}`", op.symbol())));
                }
                _ if named => value,
                _ => self.enclosed(before, value, &Ty::Bool, part.span)?,
            };
            all_decls.extend(decls);
            parts.push(value);
        }
        Ok((format!("({})", parts.join(&format!(" {} ", op.symbol()))), all_decls))
    }

    /// `x is Circle(r)` in a chain: the test, which sets the names where it holds, and the
    /// lines that declare them. The names are put in the innermost scope. `x is not
    /// Circle(r)` and `!(x is Circle(r))` set them where the test of `x is Circle(r)` holds,
    /// which is where they fail.
    fn named_test(&mut self, expr: &'a Expr) -> Res<(String, Vec<String>)> {
        let (test, flip) = match &expr.kind {
            ExprKind::Unary(UnOp::Not, inner) => (&**inner, true),
            _ => (expr, false),
        };
        let ExprKind::IsVariant { negated, .. } = &test.kind else { unreachable!("only called for an `is` test") };
        let (test, names) = self.positive_test(test)?;
        let (mut decls, mut sets, mut plain) = (Vec::new(), Vec::new(), true);
        for (local, line) in names {
            let cname = &local.cname;
            let alone = line.find(&format!(" {cname};"));
            match alone.filter(|at| line.find(&format!(" {cname} = ")).is_none_or(|set| *at < set)) {
                // Declared alone, and set by the statements after it: an `or` with names.
                Some(at) => {
                    let end = at + cname.len() + 2;
                    decls.push(line[..end].to_string());
                    let rest = line[end..].trim();
                    if !rest.is_empty() {
                        sets.push(rest.to_string());
                        plain = false;
                    }
                }
                None => {
                    decls.push(declaration(&line, cname));
                    sets.push(assignment(&line, cname, cname).trim_end_matches(';').to_string());
                }
            }
            self.scopes.last_mut().expect("an open scope").push(local);
        }
        let set = match plain {
            true => format!("({}, 1)", sets.join(", ")),
            false => {
                let lines: String = sets.iter().map(|line| if line.ends_with(';') || line.ends_with('}') { format!("{line} ") } else { format!("{line}; ") }).collect();
                format!("({{ {lines}1; }})")
            }
        };
        let test = format!("({test} && {set})");
        Ok((if *negated != flip { format!("(!{test})") } else { test }, decls))
    }

    /// `x is Circle(r)`: a test on the tag, and on what the variant carries where patterns
    /// are written inside. The names are borrows of what the variant carries.
    fn variant_test(&mut self, expr: &'a Expr) -> Res<(String, Vec<(Local, String)>)> {
        let ExprKind::IsVariant { negated, .. } = &expr.kind else { unreachable!("only called for an `is` test") };
        let (test, names) = self.positive_test(expr)?;
        Ok((if *negated { format!("(!{test})") } else { test }, names))
    }

    /// The test of `x is Circle(r)` also for `x is not Circle(r)`, and the names.
    fn positive_test(&mut self, expr: &'a Expr) -> Res<(String, Vec<(Local, String)>)> {
        let ExprKind::IsVariant { expr: subject, pattern, by_ref, .. } = &expr.kind else {
            unreachable!("only called for an `is` test");
        };
        let place = self.look(subject)?;
        let ty = subject.ty.strip_borrow();
        if self.variants(behind("", ty).1, subject.span)?.is_none() && !is_tuple_struct(behind("", ty).1) {
            return Err(not_yet(expr.span, &format!("`is` on `{ty}`")));
        }
        // A tuple pattern of names alone holds for every value.
        let test = self.pattern_test(pattern, &place, ty, subject.span)?.unwrap_or_else(|| "true".to_string());
        let mut names = Vec::new();
        let mode = if *by_ref { Mode::Ref } else { Mode::Read };
        match has_choice(pattern) && !pattern.names().is_empty() {
            true => names = self.take_apart_choices(pattern, &place, ty, Some(mode), subject.span)?.0,
            false => self.take_apart(pattern, &place, ty, Some(mode), &mut names, &mut Vec::new())?,
        }
        Ok((test, names))
    }

    /// The C test that the value at `place`, of type `ty`, matches the pattern; `None` when
    /// every value does. A variant is tested by its tag, then what it carries, left to right.
    fn pattern_test(&mut self, pattern: &Pattern, place: &str, ty: &Ty, span: Span) -> Res<Option<String>> {
        // On a `T?`, `null` tests that nothing is there, any other pattern that something is
        // and then what it is.
        if !matches!(pattern.kind, PatternKind::Wildcard | PatternKind::Bind(_) | PatternKind::Or(_)) {
            if let Some((holds, inner, inner_ty)) = self.nullable_at(place, ty) {
                return Ok(Some(match &pattern.kind {
                    PatternKind::Null => format!("(!{holds})"),
                    _ => match self.pattern_test(pattern, &inner, &inner_ty, span)? {
                        Some(test) => format!("({holds} && {test})"),
                        None => holds,
                    },
                }));
            }
        }
        Ok(match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Bind(_) => None,
            PatternKind::Null => unreachable!("the checker allows `null` only for a `T?`"),
            PatternKind::Or(alternatives) => {
                let mut tests = Vec::new();
                for alternative in alternatives {
                    match self.pattern_test(alternative, place, ty, span)? {
                        Some(test) => tests.push(test),
                        None => return Ok(None),
                    }
                }
                Some(format!("({})", tests.join(" || ")))
            }
            PatternKind::Bool(wanted) => {
                let (at, _) = behind(place, ty);
                Some(if *wanted { at } else { format!("(!{at})") })
            }
            PatternKind::Range(low, high) => {
                let (PatternKind::Int(low), PatternKind::Int(high)) = (&low.kind, &high.kind) else {
                    unreachable!("the checker turns the ends of a range into numbers")
                };
                let (at, core) = behind(place, ty);
                // A character is tested by its code. An end that is the first or the last
                // value of the type is not tested: every value passes it.
                let (int, first, last) = match core {
                    Ty::Int(int) => (*int, int.min(), int.max()),
                    _ => (IntTy::Uint, 0, 0x10ffff),
                };
                let mut tests = Vec::new();
                if *low > first {
                    tests.push(format!("{at} >= {}", int_literal(*low, int)));
                }
                if *high < last {
                    tests.push(format!("{at} <= {}", int_literal(*high, int)));
                }
                match tests.is_empty() {
                    true => None,
                    false => Some(format!("({})", tests.join(" && "))),
                }
            }
            PatternKind::Int(wanted) => {
                let (at, core) = behind(place, ty);
                let int = match core {
                    Ty::Int(int) => *int,
                    // A character is tested by its code.
                    _ => IntTy::Uint,
                };
                Some(format!("({at} == {})", int_literal(*wanted, int)))
            }
            PatternKind::Char(_) => unreachable!("the checker turns a character into a number"),
            PatternKind::Str(text) => {
                let view = match flat(ty) {
                    _ if is_text_view(ty) => place.to_string(),
                    Ty::Ref(_) => format!("sg_view({place})"),
                    _ => format!("sg_view(&{place})"),
                };
                Some(format!("sg_eq({view}, SG_STR({}, {}))", c_string(text), text.len()))
            }
            // A tuple is a struct of C (see `tuples`): each item is tested where it is.
            PatternKind::Tuple(patterns) => {
                let (at, core) = behind(place, ty);
                let items = self.tuple_items(core);
                let mut tests = Vec::new();
                for (position, (item, item_ty)) in patterns.iter().zip(&items).enumerate() {
                    if let Some(test) = self.pattern_test(item, &format!("{at}.m_{position}"), item_ty, span)? {
                        tests.push(test);
                    }
                }
                match tests.len() {
                    0 => None,
                    _ => Some(format!("({})", tests.join(" && "))),
                }
            }
            PatternKind::Variant { index, args, .. } => {
                let (at, core) = behind(place, ty);
                let fields = self.variants(core, span)?.expect("the checker allows a variant only for an enum")[*index].clone();
                let mut tests = vec![format!("{at}.tag == {}", self.tag(core, *index))];
                for (arg, (field, ty, span)) in args.iter().flatten().zip(&fields) {
                    if let Some(test) = self.pattern_test(arg, &format!("{at}.u.v{index}.m_{field}"), ty, *span)? {
                        tests.push(test);
                    }
                }
                Some(match tests.len() {
                    1 => format!("({})", tests[0]),
                    _ => format!("({})", tests.join(" && ")),
                })
            }
        })
    }

    /// What a chosen arm does with the value at `place`, of type `ty`: the names of the
    /// pattern, each with the C line that declares it (not in scope yet), and for a value that
    /// is owned (`mode` is `None`) the lines that drop what the pattern skips and give back the
    /// boxes it looked into. With `mode` the names borrow.
    fn take_apart(&mut self, pattern: &Pattern, place: &str, ty: &Ty, mode: Option<Mode>, names: &mut Vec<(Local, String)>, chosen: &mut Vec<String>) -> Res<()> {
        match &pattern.kind {
            PatternKind::Bind(name) => {
                let span = pattern.span;
                match mode {
                    None => {
                        let ctype = self.ctype(ty, span)?;
                        self.temps += 1;
                        let cname = format!("v_{}_{}", local_cname(name), self.temps);
                        let line = format!("{ctype} {cname} = {place};");
                        names.push((Local { name: name.clone(), cname, ty: ty.clone(), gone: false, drop: None }, line));
                    }
                    Some(mode) => {
                        let held = Box::new(ty.clone());
                        let ty = if mode == Mode::Ref { Ty::Ref(held) } else { Ty::Read(held) };
                        names.push(self.borrowed_name(name, ty, place, span)?);
                    }
                }
            }
            // `null` holds nothing to drop.
            PatternKind::Null => {}
            // An `or` that names nothing takes nothing: what it matched is dropped whole, as for
            // `_`. One that names values is opened by the arm first (`alternatives`).
            PatternKind::Wildcard
            | PatternKind::Int(_)
            | PatternKind::Char(_)
            | PatternKind::Str(_)
            | PatternKind::Bool(_)
            | PatternKind::Range(..)
            | PatternKind::Or(_) => {
                if mode.is_none() && self.droppable(ty) {
                    chosen.push(self.drop_of(ty, place));
                }
            }
            // A variant or a tuple in a `T?`: what is there, once it is known to be there.
            PatternKind::Variant { .. } | PatternKind::Tuple(_) if self.nullable_at(place, ty).is_some() => {
                let (_, inner, inner_ty) = self.nullable_at(place, ty).expect("just tested");
                self.take_apart(pattern, &inner, &inner_ty, mode, names, chosen)?;
            }
            // The items of a tuple, each taken apart where it is, as what a variant carries.
            PatternKind::Tuple(patterns) => {
                let (at, layer, inner_mode, boxes) = layers(place, ty, mode);
                let items = self.tuple_items(layer);
                for (position, (item, item_ty)) in patterns.iter().zip(&items).enumerate() {
                    self.take_apart(item, &format!("{at}.m_{position}"), item_ty, inner_mode, names, chosen)?;
                }
                if inner_mode.is_none() {
                    for held in boxes.iter().rev() {
                        chosen.push(format!("sg_free_as({held}, __typeof__(*{held}));"));
                    }
                }
            }
            PatternKind::Variant { index, args, .. } => {
                // Through a borrow the names borrow too; `read` anywhere makes them `read`.
                let (at, layer, inner_mode, boxes) = layers(place, ty, mode);
                let fields = self.variants(layer, pattern.span)?.expect("the checker allows a variant only for an enum")[*index].clone();
                for (position, (field, ty, _)) in fields.iter().enumerate() {
                    let value = format!("{at}.u.v{index}.m_{field}");
                    match args.as_ref().map(|args| &args[position]) {
                        Some(arg) => self.take_apart(arg, &value, ty, inner_mode, names, chosen)?,
                        None if inner_mode.is_none() && self.droppable(ty) => chosen.push(self.drop_of(ty, &value)),
                        None => {}
                    }
                }
                // The paths an `IoError` taken apart names are its own, past its variant (2443).
                if inner_mode.is_none() && matches!(layer, Ty::Enum(owner) if owner == crate::check::IO_ERROR) {
                    chosen.push(format!("free({at}.path); {at}.path = NULL;"));
                }
                // An owned box that was looked into is given back, after what it held.
                if inner_mode.is_none() {
                    for held in boxes.iter().rev() {
                        chosen.push(format!("sg_free_as({held}, __typeof__(*{held}));"));
                    }
                }
            }
        }
        Ok(())
    }

    /// The variable of a `for` that borrows each item.
    fn loop_name(&mut self, name: &str, ty: Ty, at: &str, span: Span) -> Res<(Local, String)> {
        let (local, line) = self.borrowed_name(name, ty, at, span)?;
        let line = format!("{line}{}", unnamed(name, &local.cname));
        Ok((local, line))
    }

    /// A name that borrows what is at `at`, and the C line that declares it. The name is not
    /// in scope yet.
    fn borrowed_name(&mut self, name: &str, ty: Ty, at: &str, span: Span) -> Res<(Local, String)> {
        // What is there may be a borrow itself (a field `read string text`): the name is a
        // copy of it, not a borrow of a borrow.
        let (ty, init) = match &ty {
            Ty::Read(held) | Ty::Ref(held) if held.is_borrow() => ((**held).clone(), at.to_string()),
            _ if is_text_view(&ty) => (ty, format!("sg_view(&{at})")),
            // A `T?` that is looked at: tested here, once.
            _ if lent_option(&ty).is_some() => {
                let init = self.lend(&format!("(&{at})"), lent_option(&ty).expect("just tested"), span)?;
                (ty, init)
            }
            _ => (ty, format!("(&{at})")),
        };
        let ctype = self.ctype(&ty, span)?;
        self.temps += 1;
        let cname = format!("v_{}_{}", local_cname(name), self.temps);
        let line = format!("{ctype} {cname} = {init};");
        Ok((Local { name: name.to_string(), cname, ty, gone: false, drop: None }, line))
    }

    /// For a value at `place` of a type that may be `null`: the C test that something is
    /// there, and where that something is, with its type. `None` for any other type.
    fn nullable_at(&self, place: &str, ty: &Ty) -> Option<(String, String, Ty)> {
        let ty = flat(ty);
        let not_null = |inner: &Ty, borrow: fn(Box<Ty>) -> Ty| match inner {
            Ty::Nullable(held) => borrow(held.clone()),
            _ => unreachable!("only called for a `T?`"),
        };
        Some(match ty {
            Ty::Nullable(held) if is_option(ty) => (format!("{place}.has"), format!("{place}.value"), (**held).clone()),
            // A pointer that may be `null` is the pointer.
            Ty::Nullable(held) => (format!("({place} != NULL)"), place.to_string(), (**held).clone()),
            // A `read T?` points at the value, or is null (for text, of length -1).
            Ty::Read(inner) if is_option(inner) => (self.lent_holds(inner, place), place.to_string(), not_null(inner, Ty::Read)),
            Ty::Ref(inner) if is_option(inner) => (format!("{place}->has"), format!("(&{place}->value)"), not_null(inner, Ty::Ref)),
            Ty::Read(inner) if matches!(**inner, Ty::Nullable(_)) => (format!("((*{place}) != NULL)"), place.to_string(), not_null(inner, Ty::Read)),
            Ty::Ref(inner) if matches!(**inner, Ty::Nullable(_)) => (format!("((*{place}) != NULL)"), place.to_string(), not_null(inner, Ty::Ref)),
            _ => return None,
        })
    }

    /// The names of an arm whose pattern holds an `or` with names: the pattern is opened into
    /// one pattern for each way to match, the names are declared once, and the way that
    /// matched sets them. For an owned value, what the way leaves is dropped by the same
    /// choice. Gives the names, each with its C line, and that line of drops.
    fn take_apart_choices(&mut self, pattern: &Pattern, place: &str, ty: &Ty, mode: Option<Mode>, span: Span) -> Res<(Names, Vec<String>)> {
        let ways = alternatives(pattern);
        let mut sets = Vec::new();
        let mut drops = Vec::new();
        let mut names: Names = Vec::new();
        for (position, way) in ways.iter().enumerate() {
            let test = match position + 1 == ways.len() {
                true => None,
                false => self.pattern_test(way, place, ty, span)?,
            };
            let (mut found, mut chosen) = (Vec::new(), Vec::new());
            self.take_apart(way, place, ty, mode, &mut found, &mut chosen)?;
            let assigned: Vec<String> = found
                .iter()
                .map(|(local, line)| {
                    let first = match position {
                        0 => &local.cname,
                        _ => &names.iter().find(|(named, _)| named.name == local.name).expect("each way names the same values").0.cname,
                    };
                    assignment(line, &local.cname, first)
                })
                .collect();
            if position == 0 {
                names = found.into_iter().map(|(local, line)| {
                    let declared = declaration(&line, &local.cname);
                    (local, declared)
                }).collect();
            }
            sets.push((test.clone(), assigned.join(" ")));
            drops.push((test, chosen.join(" ")));
            if sets.last().is_some_and(|(test, _)| test.is_none()) {
                break;
            }
        }
        let chain = |ways: Vec<(Option<String>, String)>| {
            let mut line = String::new();
            for (position, (test, body)) in ways.into_iter().enumerate() {
                let _ = match (test, position) {
                    (Some(test), 0) => write!(line, "if ({test}) {{ {body} }}"),
                    (Some(test), _) => write!(line, " else if ({test}) {{ {body} }}"),
                    (None, 0) => write!(line, "{{ {body} }}"),
                    (None, _) => write!(line, " else {{ {body} }}"),
                };
            }
            line
        };
        if let Some(last) = names.last_mut() {
            last.1 = format!("{} {}", last.1, chain(sets));
        }
        let chosen = match drops.iter().all(|(_, body)| body.is_empty()) {
            true => Vec::new(),
            false => vec![chain(drops)],
        };
        Ok((names, chosen))
    }

    /// `match`, written as statements: a chain of tests on the tag (or on the number), each
    /// arm a block. An arm with `when` that does not hold goes on to the arms below it.
    ///
    /// A subject that is owned is taken apart: the names of an arm own what the variant
    /// carried, what the pattern skips is dropped, and a `T*` subject gives its box back. A
    /// subject that is borrowed is only looked at: the names are borrows.
    fn match_stmt(&mut self, expr: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        let ExprKind::Match { subject, arms, borrowed } = &expr.kind else {
            unreachable!("only called for a `match`");
        };
        let (pad, inner) = ("    ".repeat(depth), "    ".repeat(depth + 1));
        let value = self.first(subject, true)?;
        let ctype = self.ctype(&subject.ty, subject.span)?;
        let held = self.temp();
        self.flush_pre(&pad, out);
        let _ = writeln!(out, "{pad}{{");
        let _ = writeln!(out, "{inner}{ctype} {held} = {value};");
        // Arms that are all `_`, with conditions, never read the subject.
        if arms.iter().all(|arm| matches!(arm.pattern.kind, PatternKind::Wildcard)) {
            let _ = writeln!(out, "{inner}(void){held};");
        }
        // What the subject was made from stays until the arms are done, as Rust keeps the
        // temporaries of a `match`: the names of a borrowing `match` point into it, and so does
        // a value that carries a borrow of one of them (`match make().trim()`, choice 1397).
        let kept = self.hold();
        self.flush_post(&inner, out);

        // What the arms test: a number, a `bool`, a `T?`, or the enum behind the borrow or
        // the pointer.
        let mut core = subject.ty.strip_borrow();
        let mut boxes = 0;
        while let Some(behind) = pointee(core) {
            (core, boxes) = (behind, boxes + 1);
        }
        let literal = matches!(core, Ty::Int(_) | Ty::Char | Ty::Str | Ty::Bool | Ty::Nullable(_));
        // A tuple is looked into as a variant is, also through a box (choice 2777).
        let variants = self.variants(core, subject.span)?;
        if (!literal && !is_tuple_struct(core) && variants.is_none()) || (literal && boxes > 0) || boxes > 1 {
            return Err(not_yet(subject.span, &format!("a `match` on `{}`", subject.ty)));
        }
        // `read` if the value is reached through a `read` anywhere, otherwise `ref`.
        let mode = match (*borrowed, &subject.ty) {
            (false, _) => None,
            (true, Ty::Ref(behind)) if !behind.is_borrow() => Some(Mode::Ref),
            (true, _) => Some(Mode::Read),
        };

        let guarded = arms.iter().any(|arm| arm.guard.is_some());
        let end = format!("{held}_end");
        // The label after the arms is written only if an arm jumps to it.
        let mut jumped = false;
        // On a `T?`, once an arm without a condition has taken `null`, a name below it takes
        // what is there (the checker gave it the type without `?`).
        let mut null_taken = false;
        for (position, arm) in arms.iter().enumerate() {
            let last = position + 1 == arms.len();
            let test = self.pattern_test(&arm.pattern, &held, &subject.ty, subject.span)?;
            // Every value has an arm (the checker saw to it), so the last one needs no test.
            let test = test.filter(|_| !(last && arm.guard.is_none()));
            let _ = match (&test, guarded || position == 0) {
                (Some(test), true) => writeln!(out, "{inner}if ({test}) {{"),
                (Some(test), false) => writeln!(out, "{inner}}} else if ({test}) {{"),
                (None, true) => writeln!(out, "{inner}{{"),
                (None, false) => writeln!(out, "{inner}}} else {{"),
            };
            let mut body = depth + 2;
            let mut body_pad = "    ".repeat(body);
            let before = self.gone();
            self.scopes.push(Vec::new());

            // The names of the pattern, and what an owned subject still has to give up once
            // the arm is chosen.
            let mut chosen = Vec::new();
            match &arm.pattern.kind {
                PatternKind::Bind(name) if null_taken => {
                    let (_, inner, inner_ty) = self.nullable_at(&held, &subject.ty).expect("`null` is taken only from a `T?`");
                    let inner_ctype = self.ctype(&inner_ty, subject.span)?;
                    let cname = self.declare(name, inner_ty.clone());
                    let attr = self.cleanup(&cname, &inner_ty);
                    let _ = writeln!(out, "{body_pad}{inner_ctype} {cname}{attr} = {inner};");
                }
                PatternKind::Bind(name) => {
                    let cname = self.declare(name, subject.ty.clone());
                    let attr = self.cleanup(&cname, &subject.ty);
                    let _ = writeln!(out, "{body_pad}{ctype} {cname}{attr} = {held};");
                }
                _ if has_choice(&arm.pattern) && !arm.pattern.names().is_empty() => {
                    let (names, drops) = self.take_apart_choices(&arm.pattern, &held, &subject.ty, mode, subject.span)?;
                    for (local, line) in names {
                        let _ = writeln!(out, "{body_pad}{line}");
                        self.scopes.last_mut().expect("an open scope").push(local);
                    }
                    chosen = drops;
                }
                _ => {
                    let mut names = Vec::new();
                    self.take_apart(&arm.pattern, &held, &subject.ty, mode, &mut names, &mut chosen)?;
                    for (local, line) in names {
                        let _ = writeln!(out, "{body_pad}{line}");
                        self.scopes.last_mut().expect("an open scope").push(local);
                    }
                }
            }

            null_taken |= arm.guard.is_none() && takes_null(&arm.pattern);
            if let Some(guard) = &arm.guard {
                let mut cond = self.value(guard)?;
                self.flush_pre(&body_pad, out);
                if !self.post.is_empty() {
                    let temp = self.temp();
                    let _ = writeln!(out, "{body_pad}bool {temp} = {cond};");
                    self.flush_post(&body_pad, out);
                    cond = temp;
                }
                let _ = writeln!(out, "{body_pad}if ({cond}) {{");
                body += 1;
                body_pad = "    ".repeat(body);
            }
            for line in chosen {
                let _ = writeln!(out, "{body_pad}{line}");
            }
            self.stmts(&arm.body, body, out)?;
            if let Some(value) = &arm.value {
                self.arm_value(value, dest, body, out)?;
            }
            // An arm that leaves (or returns its value) has dropped what it had on the way out.
            let leaves = match &arm.value {
                Some(_) => matches!(dest, Dest::Return),
                None => ends_by_leaving(&arm.body),
            };
            if !leaves {
                for line in self.drops(self.scopes.len() - 1) {
                    let _ = writeln!(out, "{body_pad}{line}");
                }
                if guarded {
                    let _ = writeln!(out, "{body_pad}goto {end};");
                    jumped = true;
                }
            }
            self.scopes.pop();
            self.gone_only_if(&before);
            if arm.guard.is_some() {
                let _ = writeln!(out, "{}}}", "    ".repeat(body - 1));
            }
            if guarded {
                let _ = writeln!(out, "{inner}}}");
            }
        }
        if guarded {
            if jumped {
                let _ = writeln!(out, "{inner}{end}:;");
            }
        } else {
            let _ = writeln!(out, "{inner}}}");
        }
        self.release(kept, &inner, out);
        let _ = writeln!(out, "{pad}}}");
        Ok(())
    }

    /// `select { ... }` as statements (1987-2001): the token, then the end of each channel
    /// and each item sent that is not a local variable, in the order written; then one wait on
    /// them all (`SELECT_RUNTIME`), on this thread, or in the frame of an async function for
    /// `await select`; then the arm chosen, as an arm of a `match`. The items of the arms not
    /// chosen are dropped; a local variable sent keeps its value unless its arm is chosen.
    fn select_stmt(&mut self, expr: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        let ExprKind::Select { arms, token, awaited } = &expr.kind else {
            unreachable!("only called for a `select`");
        };
        self.made.insert("select".to_string());
        let (pad, inner) = ("    ".repeat(depth), "    ".repeat(depth + 1));
        let sel = self.temp();
        let count = arms.iter().filter(|arm| arm.op.call().is_some()).count();
        let _ = writeln!(out, "{pad}{{");
        let _ = writeln!(out, "{inner}sg_chan_wait {sel}w[{count}];");
        let _ = writeln!(out, "{inner}int {sel}o[{count}];");
        let _ = writeln!(out, "{inner}sg_sel {sel};");
        let token = match token {
            Some(token) => {
                let value = self.value(token)?;
                self.flush_pre(&inner, out);
                let temp = self.temp();
                let _ = writeln!(out, "{inner}sg_cancel* {temp} = (*{value});");
                temp
            }
            None => "NULL".to_string(),
        };
        let told = token != "NULL";
        let mut setup: Vec<String> = Vec::new();
        // For each arm: the wait it is, the slot of its item, the type of the item.
        let mut slots: Vec<Option<(usize, String, Ty)>> = Vec::new();
        let mut wait = 0;
        for arm in arms {
            let Some(call) = arm.op.call() else {
                slots.push(None);
                continue;
            };
            let ExprKind::Method { recv, args, .. } = &call.kind else { unreachable!("the checker makes it a method of a channel") };
            let (Ty::Channel(item) | Ty::Sender(item)) = chan_end(&recv.ty) else { unreachable!("an end of a channel") };
            let held = self.ctype(&item, call.span)?;
            let chan = self.temp();
            let address = self.list_address(recv)?;
            self.flush_pre(&inner, out);
            setup.push(format!("sg_chan* {chan} = (*{address});"));
            let slot = format!("{sel}i{wait}");
            let (sends, at) = match &arm.op {
                SelectOp::Receive { .. } => {
                    setup.push(format!("{held} {slot};"));
                    (false, format!("&{slot}"))
                }
                // A local variable sent is sent from where it lies.
                SelectOp::Send { kept: true, .. } => (true, format!("&{}", self.lvalue(&args[0])?)),
                SelectOp::Send { .. } => {
                    for line in setup.drain(..) {
                        let _ = writeln!(out, "{inner}{line}");
                    }
                    let value = self.value_as(&args[0], &item)?;
                    self.flush_pre(&inner, out);
                    setup.push(format!("{held} {slot} = {value};"));
                    (true, format!("&{slot}"))
                }
                SelectOp::Ended | SelectOp::Cancelled => unreachable!("an arm with a channel"),
            };
            setup.push(format!("sg_sel_arm(&{sel}w[{wait}], {chan}, {sends}, {at});"));
            slots.push(Some((wait, slot, (*item).clone())));
            for line in setup.drain(..) {
                let _ = writeln!(out, "{inner}{line}");
            }
            wait += 1;
        }
        let kept = self.hold();
        // The place of a wait is the word, as the interpreter shows it.
        let word = Span::new(expr.span.start, expr.span.start + if *awaited { "await select".len() } else { "select".len() });
        let loc = self.loc(word);
        let _ = writeln!(out, "{inner}sg_sel_start(&{sel}, {sel}w, {sel}o, {count}, {told}, {token}, {loc});");
        let chosen = format!("{sel}r");
        match awaited {
            true => {
                let _ = writeln!(out, "{inner}sg_sel_begin(&{sel});");
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_sel_ready(&{sel})) return false;"));
                self.flush_pre(&inner, out);
                let _ = writeln!(out, "{inner}int {chosen} = {sel}.chosen;");
            }
            false => {
                let _ = writeln!(out, "{inner}int {chosen} = sg_select(&{sel});");
            }
        }
        // The items computed for the arms that send and were not chosen end here.
        for (wait, slot, item) in slots.iter().zip(arms).filter_map(|(slot, arm)| matches!(arm.op, SelectOp::Send { kept: false, .. }).then_some(slot.as_ref()).flatten()) {
            if self.droppable(item) {
                let _ = writeln!(out, "{inner}if ({chosen} != {wait}) {{ {} }}", self.drop_of(item, slot));
            }
        }
        for (position, arm) in arms.iter().enumerate() {
            let test = match (&arm.op, &slots[position]) {
                (SelectOp::Ended, _) => "SG_SEL_ENDED".to_string(),
                (SelectOp::Cancelled, _) => "SG_SEL_CANCELLED".to_string(),
                (_, Some((wait, ..))) => wait.to_string(),
                _ => unreachable!("an arm with a channel has its wait"),
            };
            let _ = match position {
                0 => writeln!(out, "{inner}if ({chosen} == {test}) {{"),
                _ if position + 1 == arms.len() => writeln!(out, "{inner}}} else {{"),
                _ => writeln!(out, "{inner}}} else if ({chosen} == {test}) {{"),
            };
            let body = depth + 2;
            let body_pad = "    ".repeat(body);
            let before = self.gone();
            self.scopes.push(Vec::new());
            match (&arm.op, &slots[position]) {
                (SelectOp::Receive { name, .. }, Some((_, slot, item))) if name != "_" => {
                    let item_c = self.ctype(item, arm.span)?;
                    let cname = self.declare(name, item.clone());
                    let attr = self.cleanup(&cname, item);
                    let _ = writeln!(out, "{body_pad}{item_c} {cname}{attr} = {slot};");
                }
                (SelectOp::Receive { .. }, Some((_, slot, item))) => {
                    if self.droppable(item) {
                        let _ = writeln!(out, "{body_pad}{}", self.drop_of(item, slot));
                    }
                }
                // The channel has the item: the variable it was sent from is emptied.
                (SelectOp::Send { call, kept: true }, _) => {
                    let ExprKind::Method { args, .. } = &call.kind else { unreachable!("a method of a channel") };
                    self.maybe += 1;
                    let taken = self.value(&args[0]);
                    self.maybe -= 1;
                    let taken = taken?;
                    self.flush_pre(&body_pad, out);
                    let _ = writeln!(out, "{body_pad}(void){taken};");
                    self.flush_post(&body_pad, out);
                }
                _ => {}
            }
            self.stmts(&arm.body, body, out)?;
            if let Some(value) = &arm.value {
                self.arm_value(value, dest, body, out)?;
            }
            let leaves = match &arm.value {
                Some(_) => matches!(dest, Dest::Return),
                None => ends_by_leaving(&arm.body),
            };
            if !leaves {
                for line in self.drops(self.scopes.len() - 1) {
                    let _ = writeln!(out, "{body_pad}{line}");
                }
            }
            self.scopes.pop();
            self.gone_only_if(&before);
        }
        let _ = writeln!(out, "{inner}}}");
        self.release(kept, &inner, out);
        let _ = writeln!(out, "{pad}}}");
        Ok(())
    }

    /// A `match` or a `?:` as statements, its value sent where `dest` says.
    fn branch_stmt(&mut self, expr: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        match &expr.kind {
            ExprKind::Select { .. } => self.select_stmt(expr, dest, depth, out),
            ExprKind::Cond { .. } => self.cond_stmt(expr, dest, depth, out),
            _ => self.match_stmt(expr, dest, depth, out),
        }
    }

    /// `c ? a : b` as the `if` it is, each arm giving its value as an arm of a `match` does.
    /// The names of an `is` in `c` are declared as an `if` declares them.
    fn cond_stmt(&mut self, expr: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        let ExprKind::Cond { cond, then, els } = &expr.kind else {
            unreachable!("only called for `?:`");
        };
        let pad = "    ".repeat(depth);
        let (mut test, names, chained, decls) = self.condition(cond, false)?;
        for line in decls {
            let _ = writeln!(out, "{pad}{line}");
        }
        self.flush_pre(&pad, out);
        let mut kept = None;
        if !self.post.is_empty() {
            let temp = self.temp();
            let _ = writeln!(out, "{pad}bool {temp} = {test};");
            // The names of `x is Circle(r)` point into the value: it stays until the arms are done.
            if names.is_empty() && !chained {
                self.flush_post(&pad, out);
            } else {
                kept = self.hold();
            }
            test = temp;
        }
        let _ = writeln!(out, "{pad}if ({test}) {{");
        self.cond_arm(then, dest, depth + 1, out, names)?;
        let _ = writeln!(out, "{pad}}} else {{");
        self.cond_arm(els, dest, depth + 1, out, Vec::new())?;
        let _ = writeln!(out, "{pad}}}");
        self.release(kept, &pad, out);
        if chained {
            self.keep_names(&[]);
        }
        Ok(())
    }

    /// One arm of `?:`, with the names the condition gives it.
    fn cond_arm(&mut self, value: &'a Expr, dest: &Dest, depth: usize, out: &mut String, names: Names) -> Res<()> {
        let pad = "    ".repeat(depth);
        let before = self.gone();
        self.scopes.push(Vec::new());
        for (local, line) in names {
            let _ = writeln!(out, "{pad}{line}");
            self.scopes.last_mut().expect("an open scope").push(local);
        }
        self.arm_value(value, dest, depth, out)?;
        // An arm that leaves has dropped what it had on the way out.
        if value.ty != Ty::Never && !matches!(dest, Dest::Return) {
            for line in self.drops(self.scopes.len() - 1) {
                let _ = writeln!(out, "{pad}{line}");
            }
        }
        self.scopes.pop();
        self.gone_only_if(&before);
        Ok(())
    }

    /// The value an arm of a `match` ends with, sent where the value of the `match` goes.
    fn arm_value(&mut self, value: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        self.in_arm += 1;
        let written = self.arm_value_in(value, dest, depth, out);
        self.in_arm -= 1;
        written
    }

    fn arm_value_in(&mut self, value: &'a Expr, dest: &Dest, depth: usize, out: &mut String) -> Res<()> {
        let pad = "    ".repeat(depth);
        match dest {
            // A `match` or a `?:` on the last line of an arm gives its value to the same place.
            _ if branches(value) => self.branch_stmt(value, dest, depth, out)?,
            // `panic(...)` gives no value: the program stops there.
            _ if value.ty == Ty::Never => self.expr_stmt(value, depth, out)?,
            Dest::Unused => self.expr_stmt(value, depth, out)?,
            Dest::Place(place, ty) => {
                let value = self.head_value(value, ty)?;
                self.flush_pre(&pad, out);
                let _ = writeln!(out, "{pad}{place} = {value};");
                self.flush_post(&pad, out);
            }
            Dest::Return => {
                for line in self.return_lines(Some(value), &[], value.span)? {
                    let _ = writeln!(out, "{pad}{line}");
                }
            }
        }
        Ok(())
    }

    /// The lines of a `return`: the value is ready before anything it may be made from is
    /// dropped. `pending`: what the statement around it still has to drop, when the `return`
    /// stands inside an expression (`x ?? return y`). Uses up the lines waiting in `pre` and `post`.
    fn return_lines(&mut self, value: Option<&'a Expr>, pending: &[String], span: Span) -> Res<Vec<String>> {
        self.ways_out += 1;
        let ret = self.ret.clone();
        let value = match value {
            Some(value) => Some(self.head_value(value, &ret)?),
            None => None,
        };
        let mut lines = std::mem::take(&mut self.pre);
        let post: Vec<String> = std::mem::take(&mut self.post).into_iter().rev().collect();
        let drops = self.drops(self.floor());
        match value {
            Some(value) if !drops.is_empty() || !post.is_empty() || !pending.is_empty() => {
                let (ctype, temp) = (self.ctype(&ret, span)?, self.temp());
                lines.push(format!("{ctype} {temp} = {value};"));
                lines.extend(post);
                lines.extend(pending.iter().cloned());
                lines.extend(drops);
                lines.push(self.return_line(Some(&temp)));
            }
            Some(value) => lines.push(self.return_line(Some(&value))),
            None => {
                lines.extend(post);
                lines.extend(pending.iter().cloned());
                lines.extend(drops);
                lines.push(self.return_line(None));
            }
        }
        Ok(lines)
    }

    /// The value of an expression that is the whole right side of a statement, shaped for where
    /// it goes. Nothing else of the statement has been computed yet, so a `try` or a
    /// `?? return` in it can leave the function and leave nothing behind.
    fn head_value(&mut self, expr: &'a Expr, want: &Ty) -> Res<String> {
        let found = self.hoistable(expr);
        let saved = std::mem::replace(&mut self.hoist, found);
        let value = self.first_as(expr, want, true);
        self.hoist = saved;
        value
    }

    /// A `try` inside a statement where it cannot leave the function as it stands (`args.add(try
    /// f())`: the receiver comes first), which can be computed before the rest of the statement
    /// and give its value under a name (choice 1817): it is reached through calls, methods and
    /// variants alone, so it always runs, and all that is computed before it reads a variable
    /// it does not name, or is written in the program, so running it first changes nothing.
    /// Only the first `try` of a statement, which keeps them in their order.
    fn hoistable(&self, root: &Expr) -> Option<*const Expr> {
        if matches!(root.kind, ExprKind::Try { .. }) {
            return None;
        }
        let mut names = Vec::new();
        match self.before_try(root, &mut names, false) {
            Walk::Found(at) => Some(at),
            Walk::Pure | Walk::Stop => None,
        }
    }

    /// `expr` walked in the order it is computed. `address`: only where it lies is taken (a
    /// receiver, a borrow), not what it holds.
    fn before_try(&self, expr: &Expr, names: &mut Vec<String>, address: bool) -> Walk {
        let in_order = |this: &Self, parts: &mut dyn Iterator<Item = (&Expr, bool)>, names: &mut Vec<String>| {
            for (part, address) in parts {
                match this.before_try(part, names, address) {
                    Walk::Pure => {}
                    other => return other,
                }
            }
            // What a call or a method does is more than a read.
            Walk::Stop
        };
        match &expr.kind {
            ExprKind::Try { expr: inner, .. } => {
                let mut named = false;
                names_in(inner, names, &mut named);
                if named { Walk::Stop } else { Walk::Found(expr as *const Expr) }
            }
            ExprKind::Call { args, .. } => in_order(self, &mut args.iter().map(|arg| (arg, false)), names),
            ExprKind::Method { recv, args, .. } => in_order(self, &mut std::iter::once((&**recv, true)).chain(args.iter().map(|arg| (arg, false))), names),
            ExprKind::Variant { args, .. } => match in_order(self, &mut args.iter().map(|arg| (arg, false)), names) {
                Walk::Stop if self.pure(args, names) => Walk::Pure,
                other => other,
            },
            ExprKind::Borrow { expr: inner, .. } | ExprKind::Unbox(inner) | ExprKind::AsSlice(inner) => self.before_try(inner, names, true),
            ExprKind::Load(inner) | ExprKind::Widen(_, inner) | ExprKind::Unsafe(inner) | ExprKind::Cast { expr: inner, .. } => self.before_try(inner, names, address),
            // A field read for its value is moved out when it owns something.
            ExprKind::Field { recv, .. } if address || !self.droppable(&expr.ty) => self.before_try(recv, names, address),
            ExprKind::Var(name) if address || (!self.droppable(&expr.ty) && !matches!(expr.ty, Ty::Ref(_) | Ty::Read(_))) => {
                names.push(name.clone());
                Walk::Pure
            }
            ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Char(_) | ExprKind::Null | ExprKind::Const(_) | ExprKind::Constant { .. } | ExprKind::FuncRef(_) => Walk::Pure,
            _ => Walk::Stop,
        }
    }

    /// Whether the values a variant is made of are all reads, so that making it is one.
    fn pure(&self, args: &[Expr], names: &mut Vec<String>) -> bool {
        let mut taken = names.clone();
        let pure = args.iter().all(|arg| matches!(self.before_try(arg, &mut taken, false), Walk::Pure));
        if pure {
            *names = taken;
        }
        pure
    }

    /// The value of the part of an expression that is computed first. `head`: whether the
    /// expression itself stood where leaving the function is possible (see `Emitter::head`).
    fn first(&mut self, expr: &'a Expr, head: bool) -> Res<String> {
        self.head = head;
        let value = self.value(expr);
        self.head = false;
        value
    }

    /// What `write` gives, with the expression it writes standing where leaving the function
    /// is possible: a side of `assert` that is kept under a name (see `Emitter::head`).
    fn at_head(&mut self, write: impl FnOnce(&mut Self) -> Res<String>) -> Res<String> {
        self.head = true;
        let value = write(self);
        self.head = false;
        value
    }

    fn first_as(&mut self, expr: &'a Expr, want: &Ty, head: bool) -> Res<String> {
        self.head = head;
        let value = self.value_as(expr, want);
        self.head = false;
        value
    }

    /// The test that the `T?` or `Result` kept in `temp` holds a value, and that value. A
    /// borrowed `T?` (what `get` gives) holds a borrow of the value.
    fn held_in(&self, ty: &Ty, temp: &str) -> Option<(String, String)> {
        // A `read T?` holds a borrow of the value: the pointer itself.
        if let Some(option) = lent_option(ty) {
            return Some((self.lent_holds(option, temp), temp.to_string()));
        }
        Some(match ty {
            // Success that carries nothing gives nothing: the expression is a `void` one.
            Ty::Result(ok, _) if **ok == Ty::Void => (format!("{temp}.tag == 0"), String::new()),
            Ty::Result(..) => (format!("{temp}.tag == 0"), format!("{temp}.u.v0.m_value")),
            Ty::Nullable(_) if is_option(ty) => (format!("{temp}.has"), format!("{temp}.value")),
            Ty::Nullable(_) => (temp.to_string(), temp.to_string()),
            Ty::Read(inner) | Ty::Ref(inner) => match &**inner {
                Ty::Nullable(_) if is_option(inner) => (format!("{temp}->has"), format!("(&{temp}->value)")),
                Ty::Nullable(_) => (format!("(*{temp})"), temp.to_string()),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Opens a `T?` or a `Result` kept in `temp`: gives what it holds, or runs `exit` (which
    /// leaves the function) when there is no value.
    fn open(&mut self, ty: &Ty, temp: &str, value: String, exit: Vec<String>, span: Span) -> Res<String> {
        let ctype = self.ctype(ty, span)?;
        let Some((test, held)) = self.held_in(ty, temp) else { return Err(not_yet(span, &format!("opening a `{ty}`"))) };
        self.exits += 1;
        self.ways_out += 1;
        Ok(format!("({{ {ctype} {temp} = {value}; if (!({test})) {{ {} }} {held}; }})", exit.join(" ")))
    }

    /// The value of an expression, shaped for where it goes: a `T` that goes where a `T?` is
    /// expected gets its flag, and `null` is written for the type it stands for.
    fn value_as(&mut self, expr: &'a Expr, want: &Ty) -> Res<String> {
        let value = match expr.kind {
            ExprKind::Null => String::new(),
            _ => self.value(expr)?,
        };
        self.lift(value, &expr.ty, want, expr.span)
    }

    /// A side of `a == b` with a `T?` on a side, lent as a `read T?` (`option` is the `T?`): a
    /// borrow as it is, a value kept somewhere by its address. Nothing is moved or copied.
    fn lent_option_side(&mut self, side: &'a Expr, option: &Ty) -> Res<String> {
        let lent = Ty::Read(Box::new(option.clone()));
        if side.ty.is_borrow() {
            let value = self.value(side)?;
            return self.lift(value, &side.ty, &lent, side.span);
        }
        let address = self.pointer(side)?;
        self.lift(address, &Ty::Ref(Box::new(side.ty.clone())), &lent, side.span)
    }

    fn lift(&mut self, value: String, found: &Ty, want: &Ty, span: Span) -> Res<String> {
        match want {
            Ty::Nullable(inner) if is_option(want) => {
                let ctype = self.ctype(want, span)?;
                match found {
                    Ty::Nullable(_) | Ty::Never => Ok(value),
                    Ty::Null => Ok(format!("(({ctype}){{ false }})")),
                    _ => Ok(format!("(({ctype}){{ true, {} }})", self.lift(value, found, inner, span)?)),
                }
            }
            Ty::Nullable(inner) => match found {
                Ty::Null => Ok("NULL".to_string()),
                Ty::Nullable(_) | Ty::Never => Ok(value),
                _ => self.lift(value, found, inner, span),
            },
            // Where a `read T?` is expected: `null` is no pointer, a borrowed `T` is the pointer
            // it already is, and a `ref T?` is tested for its flag.
            Ty::Read(to) if is_option(to) => match found {
                Ty::Null => Ok(self.lent_none(to)),
                Ty::Never => Ok(value),
                _ if lent_option(found).is_some() => Ok(value),
                Ty::Ref(inner) if inner == to => self.lend(&value, to, span),
                Ty::Ref(inner) if **inner == Ty::Str => Ok(format!("sg_view({value})")),
                _ if found.is_borrow() && !matches!(found.strip_borrow(), Ty::Nullable(_)) => Ok(value),
                _ => Err(not_yet(span, &format!("a `{found}` lent as `{want}`"))),
            },
            Ty::Raw(_) | Ty::CFunc(..) if *found == Ty::Null => Ok("NULL".to_string()),
            // A `read T*?` points at the pointer, and `null` points at one that is `NULL`.
            Ty::Read(to) if matches!(**to, Ty::Nullable(_)) && *found == Ty::Null => self.lent_nothing(to, span),
            _ if *found == Ty::Null => Err(not_yet(span, "`null` here")),
            // A pointer to a value is not a pointer to a value and a flag.
            Ty::Ref(to) if is_option(to) && found.is_borrow() && !matches!(found.strip_borrow(), Ty::Nullable(_)) => {
                Err(not_yet(span, &format!("a `{found}` lent as `{want}`")))
            }
            _ => Ok(value),
        }
    }

    /// What a method of the program is given as `this`: the address of the value it is called
    /// on, or the value itself, as the method takes it.
    fn method_receiver(&mut self, recv: &'a Expr, owner: &str, this: This, whole: bool) -> Res<Part> {
        let this = &this;
        if whole {
            let holder = recv.ty.strip_borrow().clone();
            let before = self.mark();
            let (receiver, this_ty) = match this {
                This::Value => (self.value(recv)?, holder),
                _ if recv.ty.is_borrow() && !recv.is_place() => (self.value(recv)?, Ty::Read(Box::new(holder))),
                _ => (self.address(recv)?, Ty::Read(Box::new(holder))),
            };
            return Ok(self.part(recv, &this_ty, receiver, before));
        }
        let held = recv.ty.strip_borrow().clone();
        let before = self.mark();
        let receiver = match (this, &held) {
            // A value that has no name: it is used up, or kept until the statement ends.
            _ if !recv.is_place() => match (this, &held) {
                // `this` by value: the value leaves the heap and the box is freed.
                (This::Value, Ty::Ptr(inner)) if !recv.ty.is_borrow() && !matches!(**inner, Ty::Ptr(_)) => {
                    let (value, ctype, temp) = (self.value(recv)?, self.ctype(inner, recv.span)?, self.temp());
                    format!("({{ {ctype}* {temp} = {value}; {ctype} {temp}v = *{temp}; sg_free_as({temp}, {ctype}); {temp}v; }})")
                }
                (This::Value, Ty::Ptr(_)) => return Err(not_yet(recv.span, "a method that takes `this` called on a pointer that has no name").hint("give it a name first")),
                // The box is kept until the statement ends; the method goes along the pointer.
                (_, Ty::Ptr(_) | Ty::Shared(..)) => {
                    let mut place = self.look(recv)?;
                    let mut ty = &held;
                    while let Some(inner) = pointee(ty) {
                        place = format!("(*{place})");
                        ty = inner;
                    }
                    format!("(&{place})")
                }
                (This::Value, _) => self.value(recv)?,
                _ if recv.ty.is_borrow() => self.value(recv)?,
                _ => format!("(&{})", self.look(recv)?),
            },
            // `this` by value on a `T*`: the value leaves the heap and the box is freed.
            (This::Value, Ty::Ptr(inner)) if recv.moved => {
                let (place, ctype, temp) = (self.lvalue(recv)?, self.ctype(inner, recv.span)?, self.temp());
                format!("({{ {ctype}* {temp} = {}; {ctype} {temp}v = *{temp}; sg_free_as({temp}, {ctype}); {temp}v; }})", self.move_of(&held, &place))
            }
            (This::Value, Ty::Ptr(_)) => format!("(*{})", self.lvalue(recv)?),
            // An `ICopyable` value a `shared` (or `shared checked`) value holds: copied out of its box
            // (choice 1391).
            (This::Value, Ty::Shared(..)) => format!("(*{})", self.lvalue(recv)?),
            (This::Value, _) if recv.moved && self.droppable(&held) => {
                let place = self.lvalue(recv)?;
                self.move_of(&held, &place)
            }
            (This::Value, _) => self.lvalue(recv)?,
            // A method of `T` called on a `T*`: along the pointer.
            (This::Read | This::Ref, _) => {
                let mut address = self.address(recv)?;
                let mut ty = &held;
                while let Some(inner) = pointee(ty) {
                    address = format!("(*{address})");
                    ty = inner;
                }
                address
            }
        };
        // The struct or the enum the method is written in.
        let owner_ty = match self.structs.contains_key(owner) {
            true => Ty::Struct(owner.to_string()),
            false => Ty::Enum(owner.to_string()),
        };
        let this_ty = match this {
            This::Value => owner_ty,
            This::Read => Ty::Read(Box::new(owner_ty)),
            This::Ref => Ty::Ref(Box::new(owner_ty)),
        };
        Ok(self.part(recv, &this_ty, receiver, before))
    }

    /// Where the block of the output may hold something of this thread, a call of a quiet
    /// function that reaches C goes through its door, which gives the block once its arguments
    /// are computed (`_given`, choice 2406).
    fn door(&mut self, full: &str, c_name: String) {
        if !self.clean && self.quiet.given_before_call(full) {
            self.renamed = Some(format!("{c_name}_given"));
        }
    }

    /// A call of a function of the program, written at `site`.
    fn call_at(&mut self, site: Span, name: String, receiver: Option<Part>, args: &'a [Expr], head: bool, gives: &Ty) -> Res<String> {
        self.site = Some(site);
        self.call(name, receiver, args, head, gives)
    }

    /// A function called with its arguments, each shaped for its parameter.
    fn call(&mut self, name: String, receiver: Option<Part>, args: &'a [Expr], head: bool, gives: &Ty) -> Res<String> {
        self.call_with(name, receiver.into_iter().collect(), args, head, gives)
    }

    /// A call with the parts that come before the arguments (a receiver, or the site of a task
    /// and the `this` of an async method).
    fn call_with(&mut self, name: String, leading: Vec<Part>, args: &'a [Expr], head: bool, gives: &Ty) -> Res<String> {
        let site = self.site.take();
        let renamed = self.renamed.take();
        // The call at the head of a `for` over an iterator function, and not a call that
        // computes what it is given or called on (`for x in upTo(limit())`).
        let over = match self.iter_funcs.contains_key(&name) {
            true => self.iter_site.take(),
            false => None,
        };
        // The receiver was lent to read while the arguments are computed (`Opening::Reserve`).
        let reserved = self.reserving.take();
        let params = self.sigs.get(&name).cloned().unwrap_or_default();
        // An argument can leave the function for as long as no argument before it owns anything.
        let mut taking = Taking { head: head && leading.is_empty(), handed: Vec::new() };
        let mut parts: Vec<Part> = leading;
        for (position, arg) in args.iter().enumerate() {
            let before = self.mark();
            let (value, ty) = match params.get(position) {
                Some(want) => (self.first_as(arg, want, taking.head)?, want.clone()),
                None => (self.first(arg, taking.head)?, arg.ty.clone()),
            };
            parts.push(self.taken(arg, value, &ty, before, args[position + 1..].iter().any(may_leave), &mut taking)?);
        }
        let (mut values, mut names) = self.in_order(parts)?;
        // The receiver, then every argument, is computed before the receiver is lent to change.
        if let Some(guard) = reserved {
            for value in values.iter_mut() {
                let temp = self.temp();
                let _ = write!(names, "__auto_type {temp} = {value}; ");
                *value = temp;
            }
            let _ = write!(names, "sg_change_reserved(&{guard}); ");
        }
        // A function of the language's own module is told where it was called from.
        if self.tracked.contains(&name) {
            let site = site.expect("a function of the module is called through `call_at`");
            values.push(self.called_loc(site));
        }
        // The call at the head of a `for` over an iterator function runs the copy of the
        // function made for the body of that loop, and gives it what the body reaches.
        let renamed = match over {
            Some((id, reaches)) => {
                if self.copies_asked.insert((name.clone(), id)) {
                    self.copies.push((name.clone(), id));
                }
                values.push(reaches);
                Some(format!("{name}_y{id}"))
            }
            None => renamed,
        };
        let span = args.first().map_or(Span::new(0, 0), |arg| arg.span);
        let called = self.handed_over(format!("{}({})", renamed.as_deref().unwrap_or(&name), values.join(", ")), gives, &taking.handed, span)?;
        Ok(sequence(&names, called))
    }

    /// A value that owns something and has no name, given a name for the rest of the
    /// statement: a part written after it can then leave the function (`try`, `?? return`),
    /// because what it frees on its way out is what has a name. What is given is the name
    /// (the value is handed over by its bytes), and the line that empties the name once the
    /// value has been handed over, so that the drop at the end of the statement finds nothing.
    fn keep(&mut self, value: String, ty: &Ty, span: Span) -> Res<(String, String)> {
        let (ctype, temp) = (self.ctype(ty, span)?, self.temp());
        self.pre.push(format!("{ctype} {temp} = {value};"));
        self.post.push(self.drop_of(ty, &temp));
        let handed = format!("(void){};", self.move_of(ty, &temp));
        Ok((temp, handed))
    }

    /// What took over the kept values, with their names emptied right after it.
    fn handed_over(&mut self, taker: String, ty: &Ty, handed: &[String], span: Span) -> Res<String> {
        if handed.is_empty() {
            return Ok(taker);
        }
        let handed = handed.join(" ");
        if matches!(ty, Ty::Void | Ty::Never) {
            return Ok(format!("({{ {taker}; {handed} }})"));
        }
        let (ctype, temp) = (self.ctype(ty, span)?, self.temp());
        Ok(format!("({{ {ctype} {temp} = {taker}; {handed} {temp}; }})"))
    }

    /// One of the values that a call, a struct or an enum value takes over, written with
    /// `head` as it stands. If it owns something and a value after it can leave the function,
    /// it is kept under a name first; otherwise nothing after it can leave.
    ///
    /// A kept value stays under its name, where a way out finds it, until all the values are
    /// computed; `handed` gets the line that empties the name after that.
    fn taken(&mut self, expr: &'a Expr, value: String, ty: &Ty, before: (usize, usize), later_leaves: bool, taking: &mut Taking) -> Res<Part> {
        if !self.droppable(ty) {
            return Ok(self.part(expr, ty, value, before));
        }
        if taking.head && later_leaves {
            let (value, line) = self.keep(value, ty, expr.span)?;
            taking.handed.push(line);
            let mut part = self.part(expr, ty, value, before);
            (part.settled, part.effect) = (true, Effect::Reads);
            return Ok(part);
        }
        taking.head = false;
        Ok(self.part(expr, ty, value, before))
    }

    /// What computing the expression can do besides giving its value.
    fn effect(&self, expr: &Expr) -> Effect {
        let of = |inner: &Expr| self.effect(inner);
        let all = |list: &mut dyn Iterator<Item = &Expr>| list.map(|inner| self.effect(inner)).max().unwrap_or(Effect::Reads);
        match &expr.kind {
            ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Null | ExprKind::Var(_) | ExprKind::FuncRef(_) | ExprKind::CVar(_) | ExprKind::Constant { .. } | ExprKind::Const(_) | ExprKind::Embed(_) | ExprKind::SizeOf { .. } | ExprKind::End => Effect::Reads,
            // The first read of a static whose value is found then calls what finds it.
            ExprKind::Static(name) => match self.statics[name.as_str()].value {
                Some(_) => Effect::Reads,
                None => Effect::Acts,
            },
            ExprKind::Field { recv: inner, .. }
            | ExprKind::New(inner)
            | ExprKind::Atomic(inner)
            | ExprKind::NewShared { value: inner, .. }
            | ExprKind::Share(inner)
            | ExprKind::WeakOf(inner)
            | ExprKind::Load(inner)
            | ExprKind::Unbox(inner)
            | ExprKind::Widen(_, inner)
            | ExprKind::IsNull { expr: inner, .. }
            | ExprKind::IsVariant { expr: inner, .. }
            | ExprKind::Unary(UnOp::Not | UnOp::BitNot, inner) => of(inner),
            // Checked against the borrows in progress; a borrow that goes on changes what the
            // accesses beside it find, and so does its end. A borrow to read changes no value
            // (a text beside it stays where it is): only the checks of the accesses beside it,
            // each of which stops, so it is ordered with them as one that stops (#43).
            ExprKind::Open { inner, how: Opening::Look | Opening::Change | Opening::Lend } => of(inner).max(Effect::Stops),
            ExprKind::Open { .. } | ExprKind::Within(_) => Effect::Changes,
            // A code that is not a character stops the program in every build.
            ExprKind::Cast { ty: Ty::Char, expr: inner } if *inner.ty.strip_borrow() != Ty::Char => of(inner).max(Effect::Stops),
            // A vector made from an array, or an array from a vector, is a copy (2414).
            ExprKind::Cast { ty: Ty::Vector(..) | Ty::Array(..), expr: inner } => of(inner),
            ExprKind::Unary(UnOp::Neg, inner) | ExprKind::Cast { expr: inner, .. } => of(inner).max(if self.checked { Effect::Stops } else { Effect::Reads }),
            ExprKind::Binary(op, left, right) => {
                let own = match op {
                    // `^n`: the count is checked against the length (1921).
                    BinOp::Sub if matches!(left.kind, ExprKind::End) => Effect::Stops,
                    BinOp::Div | BinOp::Rem => Effect::Stops,
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Shl | BinOp::Shr if self.checked => Effect::Stops,
                    _ => Effect::Reads,
                };
                own.max(of(left)).max(of(right))
            }
            ExprKind::Index { recv, index, .. } => Effect::Stops.max(of(recv)).max(of(index)),
            ExprKind::Unsafe(inner) | ExprKind::RawCast { expr: inner, .. } => of(inner),
            // It allocates, and stops the program on a count below 0.
            ExprKind::Allocate { args, .. } => Effect::Acts.max(all(&mut args.iter())),
            ExprKind::Slice { recv, from, to } => Effect::Stops.max(of(recv)).max(all(&mut from.iter().chain(to).map(|inner| &**inner))),
            ExprKind::Interp(parts) => all(&mut parts.iter().filter_map(|part| match part {
                InterpPart::Expr(inner, _) => Some(inner),
                InterpPart::Text(_) => None,
            })),
            ExprKind::StructLit { fields, .. } => all(&mut fields.iter().map(|field| &field.value)),
            ExprKind::With { base, fields } => all(&mut std::iter::once(&**base).chain(fields.iter().map(|field| &field.value))),
            ExprKind::Variant { args, .. } | ExprKind::Tuple(args) => all(&mut args.iter()),
            ExprKind::Borrow { mutable: true, .. } => Effect::Changes,
            ExprKind::Borrow { expr: inner, .. } => of(inner),
            ExprKind::Coalesce { left, right, .. } => of(left).max(of(right)),
            ExprKind::Call { args, .. } => Effect::Acts.max(all(&mut args.iter())),
            ExprKind::Method { recv, name, args, callee, .. } => {
                let own = match callee {
                    Callee::Method { this: This::Ref, .. } | Callee::Take | Callee::Replace => Effect::Changes,
                    // The built-in methods of numbers and text compute a value and nothing else.
                    // A list is only read by these.
                    Callee::Plain if list_behind(&recv.ty).is_some() && matches!(name.as_str(), "length" | "get" | "indexOf" | "contains" | "binarySearch" | "lowerBound" | "upperBound") => Effect::Reads,
                    // A search by a function calls it, which only reads what it is lent.
                    Callee::Plain if (list_behind(&recv.ty).is_some() || items_behind(&recv.ty).is_some()) && matches!(name.as_str(), "binarySearchBy" | "lowerBoundBy" | "upperBoundBy") => Effect::Acts,
                    Callee::Plain if list_behind(&recv.ty).is_some() => Effect::Changes,
                    Callee::Plain if items_behind(&recv.ty).is_some() && matches!(name.as_str(), "sort" | "sortBy" | "reverse" | "copyFrom") => Effect::Changes,
                    Callee::Plain if table_behind(&recv.ty).is_some() && matches!(name.as_str(), "length" | "get" | "contains") => Effect::Reads,
                    Callee::Plain if matches!(recv.ty.strip_borrow(), Ty::Map(..) | Ty::Set(_) | Ty::Formatter) => Effect::Changes,
                    Callee::Plain if matches!(name.as_str(), "write" | "clear") && (is_text(&recv.ty) || is_text_behind_pointer(&recv.ty)) => Effect::Changes,
                    // These allocate, and `replaceAll` and `repeat` can stop the program.
                    Callee::Plain if matches!(name.as_str(), "clone" | "toString" | "replaceAll" | "repeat") => Effect::Acts,
                    Callee::Plain if matches!(name.as_str(), "toUpper" | "toLower" | "foldCase") && *recv.ty.strip_borrow() == Ty::Str => Effect::Acts,
                    // `next` moves the iterator on; `split` stops at a separator that is empty.
                    Callee::Plain if matches!(recv.ty.strip_borrow(), Ty::TextIter(_)) => Effect::Changes,
                    Callee::Plain if name == "split" => Effect::Stops,
                    Callee::Plain => Effect::Reads,
                    _ => Effect::Acts,
                };
                own.max(of(recv)).max(all(&mut args.iter()))
            }
            ExprKind::Try { .. } | ExprKind::Return(_) => Effect::Acts,
            // Other tasks run while it waits.
            ExprKind::Await(_) => Effect::Changes,
            ExprKind::Match { .. } | ExprKind::Select { .. } | ExprKind::Collection { .. } => Effect::Changes,
            // Its arms are expressions, so it does what its parts do; that it is written before
            // the statement is settled by `in_order`, as for any part with lines before it.
            ExprKind::Cond { cond, then, els } => of(cond).max(of(then)).max(of(els)),
            // An array is its items and nothing else: nothing is allocated for it.
            ExprKind::Array { args, items, .. } => all(&mut args.iter().chain(items.iter().flatten())),
            ExprKind::AsSlice(inner) | ExprKind::AsInterface { inner, .. } => of(inner),
        }
    }

    /// Where the writing of a part starts: how many lines `pre` has, and how many ways out
    /// of the function were written.
    fn mark(&self) -> (usize, usize) {
        (self.pre.len(), self.exits)
    }

    /// One of the values of a call, an operator or a literal. `before`: the `mark` taken
    /// when the value started to be written.
    fn part(&mut self, expr: &'a Expr, ty: &Ty, value: String, before: (usize, usize)) -> Part {
        let ctype = match (&expr.ty, ty) {
            (Ty::Never | Ty::Void, _) | (_, Ty::Never | Ty::Void | Ty::Null) => String::new(),
            _ => self.ctype(ty, expr.span).unwrap_or_default(),
        };
        let owns = self.droppable(ty).then(|| ty.clone());
        Part { ctype, value, effect: self.effect(expr), settled: is_constant(expr), pre: (before.0, self.pre.len()), leaves: self.exits > before.1, span: expr.span, owns }
    }

    /// A `try` or a `?? return` in a part of a statement that is not computed first (choice
    /// 2340): computed on a line of its own before the statement, in its turn. `in_order` keeps
    /// what comes before it under names, and its way out, which starts with the mark `UNWIND`,
    /// drops what of those owns something; what has a name already is dropped as at any way out.
    fn leave_in_turn(&mut self, expr: &'a Expr) -> Res<String> {
        self.unwind = true;
        let value = self.first(expr, true);
        self.unwind = false;
        let value = value?;
        let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
        self.pre.push(format!("{ctype} {temp} = {value};"));
        if !self.droppable(&expr.ty) {
            return Ok(temp);
        }
        self.post.push(self.drop_of(&expr.ty, &temp));
        Ok(self.move_of(&expr.ty, &temp))
    }

    /// Makes sure the parts are computed from left to right where the order can be seen: C
    /// leaves the order of the arguments of a call and of the operands of an operator open.
    /// Gives the parts as they are to be written, and the C declarations that have to run
    /// first (see `sequence`), which keep the earlier parts in variables.
    ///
    /// The order can be seen when two parts can each stop the program or call a function, or
    /// when one part can change what another reads. A part that put lines before the statement
    /// (a value kept in a temporary) is already computed there, so the parts before it go
    /// there too.
    ///
    /// A part that can leave the function frees the temporaries made before it on its way
    /// out, so it has to run before the lines of the parts after it; moving it there is the
    /// same step.
    fn in_order(&mut self, mut parts: Vec<Part>) -> Res<(Vec<String>, String)> {
        let values = |parts: &[Part]| parts.iter().map(|part| part.value.clone()).collect::<Vec<_>>();
        if parts.iter().any(|part| part.ctype.is_empty()) {
            // Nothing can be moved here; then nothing may need to be.
            if let Some(leaving) = parts.iter().position(|part| part.leaves) {
                if parts[leaving + 1..].iter().any(|part| part.pre.1 > part.pre.0) {
                    return Err(not_yet(parts[leaving].span, "leaving the function from here").hint("give the value a name first: `var x = try ...`"));
                }
            }
            return Ok((values(&parts), String::new()));
        }
        if let Some(last) = parts.iter().rposition(|part| part.pre.1 > part.pre.0 || part.leaves) {
            // Each kept value that owns something, by its part, and the line that drops it.
            let mut owned: Vec<(usize, String)> = Vec::new();
            // How many lines were put before each part.
            let mut shifts = vec![0; parts.len()];
            let mut added = 0;
            for (index, part) in parts.iter_mut().enumerate() {
                shifts[index] = added;
                if index >= last || part.settled {
                    continue;
                }
                let temp = self.temp();
                self.pre.insert(part.pre.1 + added, format!("{} {temp} = {};", part.ctype, part.value));
                added += 1;
                if let Some(ty) = &part.owns {
                    owned.push((index, self.drop_of(ty, &temp)));
                }
                (part.value, part.settled, part.effect) = (temp, true, Effect::Reads);
            }
            // A way out of a part after a kept value drops it, newest first (choice 2340): the
            // value is not taken over before the parts after it are computed.
            for (kept, drop) in owned {
                let marked = format!("{UNWIND} {drop}");
                for (index, part) in parts.iter_mut().enumerate().skip(kept + 1) {
                    if !part.leaves {
                        continue;
                    }
                    let (start, end) = (part.pre.0 + shifts[index], part.pre.1 + shifts[index]);
                    for line in &mut self.pre[start..end] {
                        if line.contains(UNWIND) {
                            *line = line.replace(UNWIND, &marked);
                        }
                    }
                    if part.value.contains(UNWIND) {
                        part.value = part.value.replace(UNWIND, &marked);
                    }
                }
            }
        }
        let open: Vec<usize> = (0..parts.len()).filter(|index| !parts[*index].settled).collect();
        let seen = open.iter().filter(|index| parts[**index].effect >= Effect::Stops).count() >= 2
            || (open.len() >= 2 && open.iter().any(|index| parts[*index].effect == Effect::Changes));
        let mut names = String::new();
        if seen {
            let last_effect = open.iter().rposition(|index| parts[*index].effect >= Effect::Stops).expect("an order that can be seen has an effect");
            // The last part can stay where it is: everything before it is already computed.
            let keep = if last_effect + 1 == open.len() { last_effect } else { last_effect + 1 };
            for index in &open[..keep] {
                let temp = self.temp();
                let _ = write!(names, "{} {temp} = {}; ", parts[*index].ctype, parts[*index].value);
                parts[*index].value = temp;
            }
        }
        Ok((values(&parts), names))
    }

    /// `in_order` for the items of a new list, map or set, which are added to it one by one
    /// once it is made: an item that can leave the function (`try`), and every item before it,
    /// is computed first, under a name, so that a way out never leaves the collection behind.
    fn items_in_order(&mut self, parts: Vec<Part>) -> Res<(Vec<String>, String)> {
        let kinds: Vec<(bool, String)> = parts.iter().map(|part| (part.leaves, part.ctype.clone())).collect();
        let (mut values, mut names) = self.in_order(parts)?;
        if let Some(last) = kinds.iter().rposition(|(leaves, _)| *leaves) {
            for (value, (_, ctype)) in values[..=last].iter_mut().zip(&kinds).filter(|(_, (_, ctype))| !ctype.is_empty()) {
                let temp = self.temp();
                let _ = write!(names, "{ctype} {temp} = {value}; ");
                *value = temp;
            }
        }
        Ok((values, names))
    }

    /// An expression whose value is not kept: it is computed, and dropped if it owns something.
    fn unused(&mut self, expr: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        let value = self.head_value(expr, &expr.ty)?;
        self.flush_pre(pad, out);
        if self.droppable(&expr.ty) {
            let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
            let _ = writeln!(out, "{pad}{{ {ctype} {temp} = {value}; {} }}", self.drop_of(&expr.ty, &temp));
        } else if expr.ty == Ty::Void || expr.ty == Ty::Never {
            let _ = writeln!(out, "{pad}{value};");
        } else {
            let _ = writeln!(out, "{pad}(void)({value});");
        }
        self.flush_post(pad, out);
        Ok(())
    }

    /// What `printf` is told and what it is given, for `print`, `panic` and `.toString()`: a
    /// number, a `bool`, text, or `$"..."` made of those. The values come with a leading comma.
    fn format(&mut self, arg: &'a Expr) -> Res<(String, String)> {
        let (format, values) = self.format_values(arg)?;
        Ok((format, values.iter().map(|value| format!(", {value}")).collect()))
    }

    /// The same, the values apart.
    fn format_values(&mut self, arg: &'a Expr) -> Res<(String, Vec<String>)> {
        match self.pieces(arg, false)?.pop() {
            Some(Piece::Text(format, values)) => Ok((format, values)),
            _ => unreachable!("a line that is not written piece by piece is one format"),
        }
    }

    /// The pieces of a line. With `straight`, the line is added to a text that already
    /// exists (`f.write(...)`), and a struct, an enum or a collection in it is written
    /// there by the helper of its type, as a piece of its own between the others. Without
    /// it there is one piece, a `printf` format, and such a value is written into the
    /// scratch block first.
    fn pieces(&mut self, arg: &'a Expr, straight: bool) -> Res<Vec<Piece>> {
        let (done, mut late) = self.pieces_late(arg, straight, false)?;
        self.pre.append(&mut late);
        Ok(done)
    }

    /// `pieces`, with the lines that write the values of helpers given back instead of put
    /// before the statement: a `$"..."` inside another runs them with the outer line's. With
    /// `settle`, every number is computed on a line of its own, so that the values can be
    /// read twice.
    fn pieces_late(&mut self, arg: &'a Expr, straight: bool, settle: bool) -> Res<(Vec<Piece>, Vec<String>)> {
        // A variable that keeps a `$"..."` is written as the line it keeps (choice 2343).
        let arg = self.kept_line(arg).unwrap_or(arg);
        let mut done = Vec::new();
        let mut format = String::new();
        let mut values: Vec<String> = Vec::new();
        let mut late = Vec::new();
        match &arg.kind {
            ExprKind::Str(text) => format.push_str(&text.replace('%', "%%")),
            ExprKind::Interp(parts) => {
                // A `$"..."` inside another is part of the outer line (choice 2342): its values
                // are among the outer ones, computed in their turn, and written with them. One
                // with a width (`{$"...",20}`) is written whole, to be filled out.
                let mut flat: Vec<&'a InterpPart> = Vec::new();
                self.flatten_parts(parts, &mut flat);
                let parts = flat;
                // The values are given to `printf` as arguments, and C computes those in an
                // order of its own. Where the order can be seen, each is computed on a line
                // of its own first.
                let exprs: Vec<&Expr> = parts.iter().filter_map(|part| match part {
                    InterpPart::Expr(expr, _) if !matches!(expr.kind, ExprKind::Str(_)) => Some(expr),
                    _ => None,
                }).collect();
                let effects: Vec<Effect> = exprs.iter().map(|expr| self.effect(expr)).collect();
                let changes = effects.iter().position(|effect| *effect == Effect::Changes);
                let first = effects.iter().filter(|effect| **effect >= Effect::Stops).count() >= 2 || (changes.is_some() && exprs.len() >= 2);
                // A text is looked at where it is. A later value that may change it would leave
                // the look pointing at bytes that may be gone: such a text is copied into the
                // scratch block in its turn instead (choice 2341). Out of reach are a variable
                // that no later value that changes something names (the checker lets nothing
                // else change it), a text the line made and owns until it ends (a call), and a
                // static, which nothing assigns.
                let copied: Vec<*const Expr> = exprs
                    .iter()
                    .enumerate()
                    .filter(|(at, expr)| (is_text(&expr.ty) || is_text_behind_pointer(&expr.ty)) && effects[at + 1..].contains(&Effect::Changes))
                    .filter(|(at, expr)| match root_variable(expr) {
                        Some(root) => exprs[at + 1..].iter().zip(&effects[at + 1..]).any(|(later, effect)| *effect == Effect::Changes && names_variable(later, root)),
                        None => expr.ty.is_borrow() && !matches!(expr.kind, ExprKind::Static(_)),
                    })
                    .map(|(_, expr)| *expr as *const Expr)
                    .collect();
                // The rule of the language: the values of a line are computed first, from
                // left to right, and written after that. A struct, an enum or a collection
                // is written by its helper, which can run the type's own `format`; so the
                // helpers run after every value of the line is there, and a value that does
                // more than read is computed on a line of its own before them.
                let shown = exprs.iter().any(|expr| has_helper(&expr.ty) || matches!(expr.kind, ExprKind::Interp(_)) || self.kept_line(expr).is_some());
                for part in parts {
                    match part {
                        InterpPart::Text(text) => format.push_str(&text.replace('%', "%%")),
                        // Written whole into the scratch block after the values of the line,
                        // with the outer helpers, in its turn among them; measured first, so the
                        // block grows once, and its values, which may point into the block, are
                        // read again after it has.
                        InterpPart::Expr(inner, spec) if matches!(inner.kind, ExprKind::Interp(_)) || self.kept_line(inner).is_some() => {
                            let (mut written, inner_late) = self.pieces_late(inner, false, true)?;
                            let Some(Piece::Text(inner_format, inner_values)) = written.pop() else { unreachable!("a line that is not written piece by piece is one format") };
                            late.extend(inner_late);
                            let (temp, given) = (self.temp(), inner_values.iter().map(|value| format!(", {value}")).collect::<String>());
                            let inner_format = c_string(&inner_format);
                            late.push(format!(
                                "int64_t {temp} = sg_scratch.len; sg_room(&sg_scratch, sg_measuref({inner_format}{given})); sg_putf(&sg_scratch, {inner_format}{given}); int64_t {temp}n = sg_scratch.len - {temp};"
                            ));
                            self.post.push(format!("sg_scratch_back({temp});"));
                            format.push_str("%.*s");
                            values.extend([format!("{temp}n"), format!("(const char*)sg_scratch.ptr + {temp}")]);
                            widen(&mut format, spec.map_or(0, |spec| spec.width));
                        }
                        InterpPart::Expr(expr, spec) if has_helper(&expr.ty) => {
                            let width = spec.map_or(0, |spec| spec.width);
                            let shower = self.shower(expr.ty.strip_borrow(), expr.span)?;
                            let mut at = self.pointer(expr)?;
                            // Finding the value can stop the program (an index): that is
                            // part of computing it, so it is done in its turn.
                            if self.effect(expr) != Effect::Reads {
                                let temp = self.temp();
                                self.pre.push(format!("const void* {temp} = {at};"));
                                at = temp;
                            }
                            if straight {
                                if !format.is_empty() {
                                    done.push(Piece::Text(std::mem::take(&mut format), std::mem::take(&mut values)));
                                }
                                done.push(Piece::Show(shower, at, width));
                            } else {
                                late.push(self.shown(&shower, &at, &mut format, &mut values));
                                widen(&mut format, width);
                            }
                        }
                        InterpPart::Expr(expr, spec) if copied.contains(&(expr as *const Expr)) => {
                            // Its bytes go above what the scratch block holds, given back after
                            // the statement; they are found from the block's start when used,
                            // as the block can move while it grows.
                            let (view, temp) = (self.view(expr)?, self.temp());
                            self.pre.push(format!("int64_t {temp} = sg_scratch.len; {{ sg_str {temp}v = {view}; sg_put(&sg_scratch, {temp}v.ptr, {temp}v.len); }} int64_t {temp}n = sg_scratch.len - {temp};"));
                            self.post.push(format!("sg_scratch_back({temp});"));
                            format.push_str("%.*s");
                            values.extend([format!("{temp}n"), format!("(const char*)sg_scratch.ptr + {temp}")]);
                            widen(&mut format, spec.map_or(0, |spec| spec.width));
                        }
                        InterpPart::Expr(expr, spec) => {
                            let from = values.len();
                            self.formatted(expr, *spec, &mut format, &mut values)?;
                            // A number or a `bool`: one value. (A text is already kept before the line.)
                            let text = is_text(&expr.ty) || is_text_behind_pointer(&expr.ty);
                            let before_helpers = shown && self.effect(expr) != Effect::Reads;
                            if (first || before_helpers || settle) && !text && values.len() == from + 1 {
                                let ctype = match &values[from] {
                                    value if value.ends_with("\"false\"") => "const char*",
                                    value if value.starts_with("(unsigned long long)") => "unsigned long long",
                                    _ => "long long",
                                };
                                let temp = self.temp();
                                self.pre.push(format!("{ctype} {temp} = {};", values[from]));
                                values[from] = temp;
                            }
                        }
                    }
                }
            }
            _ if straight && has_helper(&arg.ty) => {
                let shower = self.shower(arg.ty.strip_borrow(), arg.span)?;
                done.push(Piece::Show(shower, self.pointer(arg)?, 0));
            }
            _ => self.formatted(arg, None, &mut format, &mut values)?,
        }
        if !format.is_empty() || done.is_empty() {
            done.push(Piece::Text(format, values));
        }
        Ok((done, late))
    }

    /// The parts of a `$"..."`, with each `$"..."` inside it that has no width, written there
    /// or kept in a variable, put in its place part by part (choices 2342, 2343).
    fn flatten_parts(&self, parts: &'a [InterpPart], out: &mut Vec<&'a InterpPart>) {
        for part in parts {
            match part {
                InterpPart::Expr(inner, spec) if spec.is_none_or(|spec| spec.width == 0 && spec.letter.is_none()) => match (&inner.kind, self.kept_line(inner)) {
                    (ExprKind::Interp(inner), _) | (_, Some(Expr { kind: ExprKind::Interp(inner), .. })) => self.flatten_parts(inner, out),
                    _ => out.push(part),
                },
                _ => out.push(part),
            }
        }
    }

    /// What a place of a kept line stands for where the line is written (see `keep_place`).
    fn kept_place(&self, expr: &Expr) -> Option<String> {
        if self.kept_places.is_empty() {
            return None;
        }
        self.kept_places.get(&(expr as *const Expr)).cloned()
    }

    /// The `$"..."` a variable keeps, where the expression is such a variable.
    fn kept_line(&self, expr: &Expr) -> Option<&'a Expr> {
        match &expr.kind {
            ExprKind::Var(name) if *expr.ty.strip_borrow() == Ty::Fmt => self.kept_lines.get(&self.local(name).cname).copied(),
            _ => None,
        }
    }

    /// `var line = $"..."` (choice 2343): nothing is made. Each place the line names that is
    /// not a variable is looked at here, as the interpreter computes it here: a number is
    /// copied, and anything else is pointed at, which the borrow the variable holds keeps in
    /// place. The line is written where the variable is used (`kept_line`).
    fn keep_line(&mut self, name: &str, init: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        let line = match &init.kind {
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(expr, _) = part {
                        self.keep_place(expr)?;
                    }
                }
                init
            }
            _ => match self.kept_line(init) {
                Some(line) => line,
                None => return Err(not_yet(init.span, "a `$\"...\"` kept in a variable that is not written there").hint("write the `$\"...\"` in the declaration")),
            },
        };
        self.flush_pre(pad, out);
        self.flush_post(pad, out);
        self.temps += 1;
        let cname = format!("v_{}_{}", local_cname(name), self.temps);
        self.kept_lines.insert(cname.clone(), line);
        self.scopes.last_mut().expect("an open scope").push(Local { name: name.to_string(), cname, ty: Ty::Fmt, gone: false, drop: None });
        Ok(())
    }

    /// One value of a kept line, looked at where the line is kept (see `keep_line`).
    fn keep_place(&mut self, expr: &'a Expr) -> Res<()> {
        let mut opens = false;
        crate::waits::walk_expr(expr, &mut |inner| opens |= matches!(inner.kind, ExprKind::Open { .. }), &mut |_| {});
        if opens {
            return Err(not_yet(expr.span, "a value of a `shared checked` in a `$\"...\"` kept in a variable").hint("write the `$\"...\"` where it is used"));
        }
        if !matches!(expr.kind, ExprKind::Field { .. } | ExprKind::Index { .. }) {
            return Ok(());
        }
        if expr.ty.is_borrow() {
            return Err(not_yet(expr.span, "a field that borrows, in a `$\"...\"` kept in a variable").hint("write the `$\"...\"` where it is used"));
        }
        let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
        let stands = match expr.ty {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => {
                let value = self.value(expr)?;
                self.pre.push(format!("{ctype} {temp} = {value};"));
                temp
            }
            _ => {
                let place = self.lvalue(expr)?;
                self.pre.push(format!("{ctype}* {temp} = &{place};"));
                format!("(*{temp})")
            }
        };
        self.kept_places.insert(expr as *const Expr, stands);
        Ok(())
    }

    /// The line that writes a value with the helper of its type above what the scratch block
    /// holds; the room is given back after the statement. The block can move while it grows,
    /// so the text is found from its start at the moment it is used.
    fn shown(&mut self, shower: &str, at: &str, format: &mut String, values: &mut Vec<String>) -> String {
        let temp = self.temp();
        format.push_str("%.*s");
        self.post.push(format!("sg_scratch_back({temp});"));
        values.extend([format!("{temp}n"), format!("(const char*)sg_scratch.ptr + {temp}")]);
        format!("int64_t {temp} = sg_scratch.len; {shower}(&sg_scratch, {at}); int64_t {temp}n = sg_scratch.len - {temp};")
    }

    /// A fractional number inside a formatted line: written as text on a line of its own,
    /// so it is computed in its turn, and given to `printf` as that text.
    fn float_text(&mut self, ty: FloatTy, value: &str, format: &mut String, values: &mut Vec<String>) {
        let temp = self.temp();
        self.pre.push(format!("char {temp}[40]; int64_t {temp}n = sg_shortest({temp}, {value}, {});", ty == FloatTy::Float));
        format.push_str("%.*s");
        values.push(format!("{temp}n"));
        values.push(temp);
    }

    /// What a text is searched for, as a look at text: the lines that make it ready and the
    /// value. A character becomes its UTF-8 bytes in a buffer named after `temp`, a byte a
    /// text of one byte.
    fn needle(&mut self, arg: &'a Expr, temp: &str) -> Res<(String, String)> {
        match arg.ty.strip_borrow() {
            Ty::Char => {
                let value = self.value(arg)?;
                Ok((format!("uint8_t {temp}b[4]; sg_str {temp}n = sg_char_str({temp}b, {value});"), format!("{temp}n")))
            }
            Ty::Int(_) => {
                let value = self.value(arg)?;
                Ok((format!("uint8_t {temp}b[1]; {temp}b[0] = {value}; sg_str {temp}n = (sg_str){{ {temp}b, 1 }};"), format!("{temp}n")))
            }
            _ => {
                let value = self.view(arg)?;
                Ok((format!("sg_str {temp}n = {value};"), format!("{temp}n")))
            }
        }
    }

    /// A character inside a formatted line: its UTF-8 bytes, on a line of their own.
    fn char_text(&mut self, value: &str, format: &mut String, values: &mut Vec<String>) {
        let temp = self.temp();
        self.pre.push(format!("char {temp}[4]; int64_t {temp}n = sg_utf8({temp}, {value});"));
        format.push_str("%.*s");
        values.push(format!("{temp}n"));
        values.push(temp);
    }

    /// One value inside a formatted line, with what is written after it inside `{ }`.
    fn formatted(&mut self, expr: &'a Expr, spec: Option<Spec>, format: &mut String, values: &mut Vec<String>) -> Res<()> {
        let width = spec.map_or(0, |spec| spec.width);
        if let ExprKind::Str(text) = &expr.kind {
            let fill = " ".repeat((width.unsigned_abs() as usize).saturating_sub(text.chars().count()));
            let text = text.replace('%', "%%");
            format.push_str(&if width > 0 { fill + &text } else { text + &fill });
            return Ok(());
        }
        match spec.and_then(|spec| spec.letter) {
            Some((letter, digits)) => self.lettered(expr, letter, digits.unwrap_or(letter.default_digits()), format, values)?,
            None => self.formatted_as_printed(expr, format, values)?,
        }
        widen(format, width);
        Ok(())
    }

    /// A number written with the letter after `:`: `{b:X2}`, `{mask:b8}`, `{n:D3}`, `{x:F2}`.
    /// Hex and decimal digits are `printf`'s (its precision is the digits there are at
    /// least); binary and fixed digits are written on a line of their own, as a fractional
    /// number is, and given as text.
    fn lettered(&mut self, expr: &'a Expr, letter: Letter, digits: u32, format: &mut String, values: &mut Vec<String>) -> Res<()> {
        let (value, ty) = match expr.ty.strip_borrow() {
            Ty::Ptr(_) | Ty::Shared(..) => {
                let mut place = self.look(expr)?;
                let mut ty = expr.ty.strip_borrow();
                while let Some(inner) = pointee(ty) {
                    place = format!("(*{place})");
                    ty = inner;
                }
                (place, ty)
            }
            ty => {
                let value = self.value(expr)?;
                (if expr.ty.is_borrow() { format!("(*{value})") } else { value }, ty)
            }
        };
        // `printf` writes no digit for 0 with a precision of 0; C# and Rust write `0`.
        let precision = if digits > 0 { format!(".{digits}") } else { String::new() };
        match (letter, ty) {
            (Letter::Hex | Letter::HexUpper, Ty::Int(ty)) => {
                let _ = write!(format, "%{precision}ll{}", if letter == Letter::Hex { 'x' } else { 'X' });
                values.push(format!("(unsigned long long)(uint{}_t)({value})", ty.bits()));
            }
            (Letter::Decimal, Ty::Int(ty)) => {
                let (shown, cast, _) = int_shown(*ty);
                let _ = write!(format, "%{precision}{}", &shown[1..]);
                values.push(format!("({cast})({value})"));
            }
            (Letter::Binary, Ty::Int(ty)) => {
                let temp = self.temp();
                self.pre.push(format!("char {temp}[{}]; int64_t {temp}n = sg_binary({temp}, (unsigned long long)(uint{}_t)({value}), {digits});", digits.max(64), ty.bits()));
                format.push_str("%.*s");
                values.extend([format!("{temp}n"), temp]);
            }
            (Letter::Exponent | Letter::ExponentUpper | Letter::General | Letter::GeneralUpper, Ty::Float(ty)) => {
                let temp = self.temp();
                let conversion = letter.name();
                self.pre.push(format!("char {temp}[{}]; int64_t {temp}n = sg_printf_float({temp}, sizeof {temp}, {value}, {digits}, {}, '{conversion}');", 40 + digits, *ty == FloatTy::Float));
                format.push_str("%.*s");
                values.extend([format!("{temp}n"), temp]);
            }
            (Letter::Fixed, Ty::Float(ty)) => {
                let temp = self.temp();
                self.pre.push(format!("char {temp}[{}]; int64_t {temp}n = sg_fixed({temp}, sizeof {temp}, {value}, {digits}, {});", 330 + digits, *ty == FloatTy::Float));
                format.push_str("%.*s");
                values.extend([format!("{temp}n"), temp]);
            }
            _ => unreachable!("the checker lets a letter through only for a number it fits"),
        }
        Ok(())
    }

    /// One value inside a formatted line, as `print` writes it.
    fn formatted_as_printed(&mut self, expr: &'a Expr, format: &mut String, values: &mut Vec<String>) -> Res<()> {
        if let ExprKind::Str(text) = &expr.kind {
            format.push_str(&text.replace('%', "%%"));
            return Ok(());
        }
        // A struct, an enum or a collection (also behind a pointer) is written by the helper
        // of its type.
        if has_helper(&expr.ty) {
            let shower = self.shower(expr.ty.strip_borrow(), expr.span)?;
            let at = self.pointer(expr)?;
            let line = self.shown(&shower, &at, format, values);
            self.pre.push(line);
            return Ok(());
        }
        // A value on the heap is written like the value: `print(count)` with `int* count`.
        if let Ty::Ptr(_) | Ty::Shared(..) = expr.ty.strip_borrow() {
            let mut place = self.look(expr)?;
            let mut ty = expr.ty.strip_borrow();
            while let Some(inner) = pointee(ty) {
                place = format!("(*{place})");
                ty = inner;
            }
            match ty {
                Ty::Int(ty) => {
                    let (shown, cast, _) = int_shown(*ty);
                    format.push_str(shown);
                    values.push(format!("({cast})({place})"));
                }
                Ty::Float(ty) => self.float_text(*ty, &place, format, values),
                Ty::Bool => {
                    format.push_str("%s");
                    values.push(format!("({place}) ? \"true\" : \"false\""));
                }
                Ty::Char => self.char_text(&place, format, values),
                Ty::Str => {
                    format.push_str("%.*s");
                    values.extend([format!("(int64_t){place}.len"), format!("(const char*){place}.ptr")]);
                }
                other => return Err(not_yet(expr.span, &format!("writing a `{other}*` as text"))),
            }
            return Ok(());
        }
        if is_text(&expr.ty) {
            // The text is looked at twice (its length and its bytes), so it gets a name.
            let (view, temp) = (self.view(expr)?, self.temp());
            self.pre.push(format!("sg_str {temp} = {view};"));
            format.push_str("%.*s");
            values.extend([format!("(int64_t){temp}.len"), format!("(const char*){temp}.ptr")]);
            return Ok(());
        }
        let value = self.value(expr)?;
        // What is printed may be a borrow of a number: `print(n)` with `read int n`.
        let value = if expr.ty.is_borrow() { format!("(*{value})") } else { value };
        match expr.ty.strip_borrow() {
            Ty::Int(ty) => {
                let (shown, cast, _) = int_shown(*ty);
                format.push_str(shown);
                values.push(format!("({cast})({value})"));
            }
            Ty::Float(ty) => self.float_text(*ty, &value, format, values),
            Ty::Bool => {
                format.push_str("%s");
                values.push(format!("({value}) ? \"true\" : \"false\""));
            }
            Ty::Char => self.char_text(&value, format, values),
            other => return Err(not_yet(expr.span, &format!("writing a `{other}` as text"))),
        }
        Ok(())
    }

    /// `File.readText(path)` and the others: one function each, made where it is first used,
    /// that calls the runtime (`IO_RUNTIME`) and puts what it gives into the `Result`.
    fn io(&mut self, call: IoCall, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        self.made.insert("io".to_string());
        let fname = self.io_whole(call, &expr.ty, expr.span)?;
        self.call(fname.to_string(), None, args, head, &expr.ty)
    }

    /// `File.delete(path)`, `Directory.list` through `System.list`, and the other calls of the
    /// file system and of the environment: a function of the glue for each, written once.
    fn system(&mut self, call: SystemCall, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        let fname = self.system_glue(call, &expr.ty, expr.span)?;
        self.call(fname.to_string(), None, args, head, &expr.ty)
    }

    /// The function of the glue a call of the system goes through, giving `result`, written
    /// once, and its name; `await System.statusAsync(...)` hands the same one to a thread of
    /// input and output (1871).
    fn system_glue(&mut self, call: SystemCall, result: &Ty, span: Span) -> Res<&'static str> {
        self.made.insert("files".to_string());
        self.io_error(span)?;
        let gives = self.ctype(result, span)?;
        // The error names the paths the call was given (choices 2443 to 2446).
        let named = |cause: &str| match call.error_paths() {
            [a] => format!("sg_io_at({cause}, a{a})"),
            [a, b] => format!("sg_io_at2({cause}, a{a}, a{b}, true)"),
            _ => cause.to_string(),
        };
        let failed = |cause: &str| format!("return ({gives}){{ .tag = 1, .u.v1 = {{ {} }} }};", named(cause));
        let text = || Ty::Read(Box::new(Ty::Str));
        let bytes = || Ty::Ref(Box::new(Ty::List(Box::new(Ty::Int(IntTy::Byte)))));
        let read_bytes = || Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
        // A call that gives `Ok()` or the error of a code.
        let plain = |code: &str| format!("int code = {code}; if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)"));
        // A name the system gave as bytes of their own, made text (`sg_name_own`, choice 1950).
        let owned_text = |code: &str| {
            format!(
                "uint8_t* bytes = NULL; int64_t n = 0; int code = {code}; if (code) {} \
                 sg_name_own(&bytes, &n); \
                 return ({gives}){{ .tag = 0, .u.v0 = {{ (sg_string){{ bytes, n, n }} }} }};",
                failed("sg_io_error(code)")
            )
        };
        let (fname, params, body) = match call {
            SystemCall::Delete => ("sg_file_delete", vec![text()], plain("sg_fs_delete(a0)")),
            SystemCall::Move => ("sg_file_move", vec![text(), text()], plain("sg_fs_move(a0, a1, false)")),
            SystemCall::Replace => ("sg_file_replace", vec![text(), text()], plain("sg_fs_move(a0, a1, true)")),
            SystemCall::Copy => ("sg_file_copy", vec![text(), text()], plain("sg_fs_copy(a0, a1)")),
            SystemCall::CreateLink => ("sg_file_create_link", vec![text(), text()], plain("sg_fs_link(a0, a1, false)")),
            SystemCall::CreateHardLink => ("sg_file_create_hard_link", vec![text(), text()], plain("sg_fs_link(a0, a1, true)")),
            SystemCall::ReadLink => ("sg_file_read_link", vec![text()], owned_text("sg_fs_read_link(a0, &bytes, &n)")),
            SystemCall::SetPermissions => ("sg_file_set_permissions", vec![text(), Ty::Int(IntTy::Int)], plain("sg_fs_chmod(a0, a1)")),
            SystemCall::LinkStatus => (
                "sg_system_link_status",
                vec![text(), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                format!(
                    "int64_t f[4]; int code = sg_fs_link_status(a0, f); if (code) {} \
                     for (int64_t i = 0; i < 4 && i < a1.len; i++) a1.ptr[i] = f[i]; return ({gives}){{ .tag = 0 }};",
                    failed("sg_io_error(code)")
                ),
            ),
            SystemCall::MapRead => (
                "sg_system_map_read",
                vec![text(), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                format!(
                    "uint8_t* data = NULL; int64_t n = 0; int code = sg_fs_map(a0, &data, &n); if (code) {} \
                     if (a1.len > 0) a1.ptr[0] = n; return ({gives}){{ .tag = 0, .u.v0 = {{ data }} }};",
                    failed("sg_io_error(code)")
                ),
            ),
            SystemCall::Unmap => ("sg_system_unmap", vec![Ty::Raw(Box::new(Ty::Int(IntTy::Byte))), Ty::Int(IntTy::Long)], "sg_fs_unmap(a0, a1);".to_string()),
            SystemCall::CreateDirectory => ("sg_system_create_directory", vec![text()], plain("sg_fs_mkdir(a0)")),
            SystemCall::RemoveDirectory => ("sg_system_remove_directory", vec![text()], plain("sg_fs_rmdir(a0)")),
            SystemCall::RemoveAll => ("sg_system_remove_all", vec![text()], plain("sg_fs_remove_all(a0)")),
            SystemCall::SyncDirectory => ("sg_system_sync_directory", vec![text()], plain("sg_fs_sync_dir(a0)")),
            SystemCall::List => (
                "sg_system_list",
                vec![text(), Ty::Ref(Box::new(Ty::List(Box::new(Ty::Str)))), bytes()],
                format!(
                    "sg_fs_entry* e = NULL; int64_t n = 0; int code = sg_fs_list(a0, &e, &n); if (code) {} \
                     for (int64_t i = 0; i < n; i++) sg_name_own((uint8_t**)&e[i].name, &e[i].len); \
                     if (n > 0) {{ if (a1->len + n > a1->cap) a1->ptr = sg_reserve(a1->ptr, &a1->cap, a1->len + n, sizeof *a1->ptr, _Alignof(__typeof__(*a1->ptr))); \
                     if (a2->len + n > a2->cap) a2->ptr = sg_reserve(a2->ptr, &a2->cap, a2->len + n, sizeof *a2->ptr, _Alignof(__typeof__(*a2->ptr))); }} \
                     for (int64_t i = 0; i < n; i++) {{ a1->ptr[a1->len++] = (sg_string){{ (uint8_t*)e[i].name, e[i].len, e[i].len + 1 }}; a2->ptr[a2->len++] = e[i].kind; }} \
                     free(e); return ({gives}){{ .tag = 0 }};",
                    failed("sg_io_error(code)")
                ),
            ),
            SystemCall::ReaderStatus => (
                "sg_system_reader_status",
                vec![Ty::Read(Box::new(Ty::Reader(false))), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                format!(
                    "int64_t f[4]; int code = sg_fs_status_of(a0->fd, f); if (code) {} \
                     for (int64_t i = 0; i < 4 && i < a1.len; i++) a1.ptr[i] = f[i]; return ({gives}){{ .tag = 0 }};",
                    failed("sg_io_error(code)")
                ),
            ),
            SystemCall::Status => (
                "sg_system_status",
                vec![text(), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                format!(
                    "int64_t f[4]; int code = sg_fs_status(a0, f); if (code) {} \
                     for (int64_t i = 0; i < 4 && i < a1.len; i++) a1.ptr[i] = f[i]; return ({gives}){{ .tag = 0 }};",
                    failed("sg_io_error(code)")
                ),
            ),
            SystemCall::Current => ("sg_system_current", Vec::new(), owned_text("sg_fs_current(&bytes, &n)")),
            SystemCall::MakeTemp => ("sg_system_make_temp", vec![text()], owned_text("sg_fs_make_temp(a0, false, &bytes, &n)")),
            SystemCall::MakeTempFile => ("sg_system_make_temp_file", vec![text()], owned_text("sg_fs_make_temp(a0, true, &bytes, &n)")),
            SystemCall::TempFolder => ("sg_system_temp_folder", Vec::new(), owned_text("sg_fs_temp_folder(&bytes, &n)")),
            SystemCall::WatchStart => {
                self.made.insert("watch".to_string());
                (
                    "sg_system_watch_start",
                    vec![text(), Ty::Bool],
                    format!("int64_t id = 0; int code = sg_fw_start(a0, a1, &id); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ id }} }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::RootOpen | SystemCall::RootReader | SystemCall::RootWriter | SystemCall::RootStatus | SystemCall::RootList | SystemCall::RootMake | SystemCall::RootRemove | SystemCall::RootClose => {
                self.made.insert("root".to_string());
                let long = || Ty::Int(IntTy::Long);
                match call {
                    SystemCall::RootOpen => (
                        "sg_system_root_open",
                        vec![long(), text()],
                        format!("int64_t handle = 0; int code = sg_root_open(a0, a1, &handle); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ handle }} }};", failed("sg_io_error(code)")),
                    ),
                    SystemCall::RootReader => (
                        "sg_system_root_reader",
                        vec![long(), text(), Ty::Bool],
                        format!("sg_reader s; int code = sg_root_reader(a0, a1, a2, &s); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ s }} }};", failed("sg_io_error(code)")),
                    ),
                    SystemCall::RootWriter => (
                        "sg_system_root_writer",
                        vec![long(), text(), Ty::Int(IntTy::Int)],
                        format!("sg_writer s; int code = sg_root_writer(a0, a1, a2, &s); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ s }} }};", failed("sg_io_error(code)")),
                    ),
                    SystemCall::RootStatus => (
                        "sg_system_root_status",
                        vec![long(), text(), Ty::Bool, Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                        format!(
                            "int64_t f[4]; int code = sg_root_status(a0, a1, a2, f); if (code) {} \
                             for (int64_t i = 0; i < 4 && i < a3.len; i++) a3.ptr[i] = f[i]; return ({gives}){{ .tag = 0 }};",
                            failed("sg_io_error(code)")
                        ),
                    ),
                    SystemCall::RootList => (
                        "sg_system_root_list",
                        vec![long(), text(), Ty::Ref(Box::new(Ty::List(Box::new(Ty::Str)))), bytes()],
                        format!(
                            "sg_fs_entry* e = NULL; int64_t n = 0; int code = sg_root_list(a0, a1, &e, &n); if (code) {} \
                             for (int64_t i = 0; i < n; i++) sg_name_own((uint8_t**)&e[i].name, &e[i].len); \
                             if (n > 0) {{ if (a2->len + n > a2->cap) a2->ptr = sg_reserve(a2->ptr, &a2->cap, a2->len + n, sizeof *a2->ptr, _Alignof(__typeof__(*a2->ptr))); \
                             if (a3->len + n > a3->cap) a3->ptr = sg_reserve(a3->ptr, &a3->cap, a3->len + n, sizeof *a3->ptr, _Alignof(__typeof__(*a3->ptr))); }} \
                             for (int64_t i = 0; i < n; i++) {{ a2->ptr[a2->len++] = (sg_string){{ (uint8_t*)e[i].name, e[i].len, e[i].len + 1 }}; a3->ptr[a3->len++] = e[i].kind; }} \
                             free(e); return ({gives}){{ .tag = 0 }};",
                            failed("sg_io_error(code)")
                        ),
                    ),
                    SystemCall::RootMake => ("sg_system_root_make", vec![long(), text()], plain("sg_root_mkdir(a0, a1)")),
                    SystemCall::RootRemove => ("sg_system_root_remove", vec![long(), text(), Ty::Bool], plain("sg_root_remove(a0, a1, a2)")),
                    _ => ("sg_system_root_close", vec![long()], "sg_root_close(a0);".to_string()),
                }
            }
            SystemCall::OpenTemp => (
                "sg_system_open_temp",
                vec![text()],
                format!("sg_writer s; int code = sg_open_temp(a0, &s); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ s }} }};", failed("sg_io_error(code)")),
            ),
            SystemCall::Executable => ("sg_system_executable", vec![text()], "return sg_proc_executable(a0);".to_string()),
            SystemCall::ErrorAt => ("sg_system_error_at", vec![Ty::Enum(crate::check::IO_ERROR.to_string()), text()], "return sg_io_at(a0, a1);".to_string()),
            SystemCall::Run => {
                self.made.extend(["process".to_string(), "io".to_string()]);
                let texts = || Ty::Read(Box::new(Ty::List(Box::new(Ty::Str))));
                let longs = || Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))));
                (
                    "sg_system_run",
                    vec![
                        text(),
                        texts(),
                        text(),
                        Ty::Bool,
                        texts(),
                        texts(),
                        Ty::Read(Box::new(Ty::List(Box::new(Ty::Bool)))),
                        longs(),
                        text(),
                        texts(),
                        Ty::Bool,
                        Ty::Ref(Box::new(Ty::Str)),
                        Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long))))),
                    ],
                    // What the program wrote is read into the text where it is kept, checked to be
                    // UTF-8 there, and left out when it is not: the third number says where.
                    format!(
                        "int64_t ended[3] = {{ 0, 0, -1 }}; \
                         int code = sg_proc_run(a0, a1->ptr, a1->len, a2, a3, a4->ptr, a5->ptr, a6->ptr, a4->len, a7.ptr, a8, a9->ptr, a10 ? a11 : NULL, ended); \
                         if (code) {} if (a10) {{ ended[2] = sg_utf8_bad(a11->ptr, a11->len); if (ended[2] >= 0) a11->len = 0; }} \
                         for (int64_t i = 0; i < 3 && i < a12.len; i++) a12.ptr[i] = ended[i]; return ({gives}){{ .tag = 0 }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::Start => {
                self.made.extend(["process".to_string(), "io".to_string()]);
                let texts = || Ty::Read(Box::new(Ty::List(Box::new(Ty::Str))));
                let longs = || Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))));
                (
                    "sg_system_start",
                    vec![
                        text(),
                        texts(),
                        text(),
                        Ty::Bool,
                        texts(),
                        texts(),
                        Ty::Read(Box::new(Ty::List(Box::new(Ty::Bool)))),
                        longs(),
                        text(),
                        texts(),
                        Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long))))),
                    ],
                    format!(
                        "int64_t made[8] = {{ 0, -1, -1, -1, 0, -1, -1, -1 }}; \
                         int code = sg_proc_start(a0, a1->ptr, a1->len, a2, a3, a4->ptr, a5->ptr, a6->ptr, a4->len, a7.ptr, a8, a9->ptr, made); \
                         if (code) {} for (int64_t i = 0; i < 8 && i < a10.len; i++) a10.ptr[i] = made[i]; return ({gives}){{ .tag = 0 }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::Wait => {
                self.made.insert("process".to_string());
                (
                    "sg_system_wait",
                    vec![Ty::Int(IntTy::Long), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    "int64_t ended[2] = { 0, 0 }; (void)sg_proc_reap(a0, ended); for (int64_t i = 0; i < 2 && i < a1.len; i++) a1.ptr[i] = ended[i];".to_string(),
                )
            }
            SystemCall::Signal => {
                self.made.insert("process".to_string());
                ("sg_system_signal", vec![Ty::Int(IntTy::Long), Ty::Int(IntTy::Int)], "sg_proc_signal(a0, a1);".to_string())
            }
            SystemCall::TryWait => {
                self.made.insert("process".to_string());
                (
                    "sg_system_try_wait",
                    vec![Ty::Int(IntTy::Long), Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!(
                        "int64_t ended[2] = {{ 0, 0 }}; int code = 0; bool done = sg_proc_try_reap(a0, ended, &code) != 0; \
                         if (code) {} for (int64_t i = 0; i < 2 && i < a1.len; i++) a1.ptr[i] = ended[i]; return ({gives}){{ .tag = 0, .u.v0 = {{ done }} }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::Detach => {
                self.made.insert("process".to_string());
                ("sg_system_detach", vec![Ty::Int(IntTy::Long)], "sg_proc_detach(a0);".to_string())
            }
            SystemCall::PipeEnds => {
                self.made.insert("process".to_string());
                (
                    "sg_system_pipe_ends",
                    vec![Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!(
                        "int64_t ends[2] = {{ -1, -1 }}; int code = sg_proc_pipe_ends(ends); \
                         if (code) {} for (int64_t i = 0; i < 2 && i < a0.len; i++) a0.ptr[i] = ends[i]; return ({gives}){{ .tag = 0 }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::CloseEnd => {
                self.made.insert("process".to_string());
                ("sg_system_close_end", vec![Ty::Int(IntTy::Long)], "sg_proc_close_end(a0);".to_string())
            }
            SystemCall::ProcessId => {
                self.made.insert("process".to_string());
                ("sg_system_process_id", vec![Ty::Int(IntTy::Int)], "return sg_proc_id(a0);".to_string())
            }
            SystemCall::SignalId => {
                self.made.insert("process".to_string());
                (
                    "sg_system_signal_id",
                    vec![Ty::Int(IntTy::Long), Ty::Int(IntTy::Int)],
                    format!("int code = sg_proc_signal_id(a0, a1); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::SignalGroup => {
                self.made.insert("process".to_string());
                ("sg_system_signal_group", vec![Ty::Int(IntTy::Long), Ty::Int(IntTy::Long), Ty::Int(IntTy::Int)], "sg_proc_signal_group(a0, a1, a2);".to_string())
            }
            SystemCall::WaitChange => {
                self.made.insert("process".to_string());
                (
                    "sg_system_wait_change",
                    vec![Ty::Int(IntTy::Long), Ty::Bool, Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!(
                        "int64_t ended[2] = {{ 0, 0 }}; int code = 0; bool seen = sg_proc_wait_change(a0, a1, ended, &code) != 0; \
                         if (code) {} for (int64_t i = 0; i < 2 && i < a2.len; i++) a2.ptr[i] = ended[i]; return ({gives}){{ .tag = 0, .u.v0 = {{ seen }} }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::TerminalFront => {
                self.made.insert("process".to_string());
                (
                    "sg_system_terminal_front",
                    vec![Ty::Int(IntTy::Long)],
                    format!("int code = sg_term_front(a0); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::ResizeTerminal => {
                self.made.insert("process".to_string());
                (
                    "sg_system_resize_terminal",
                    vec![Ty::Int(IntTy::Long), Ty::Int(IntTy::Int), Ty::Int(IntTy::Int)],
                    format!("int code = sg_term_resize(a0, a1, a2); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::CloseTerminal => {
                self.made.insert("process".to_string());
                ("sg_system_close_terminal", vec![Ty::Int(IntTy::Long)], "sg_term_close(a0);".to_string())
            }
            SystemCall::TerminalSize => {
                self.made.insert("process".to_string());
                (
                    "sg_system_terminal_size",
                    vec![Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!(
                        "int64_t size[2] = {{ 0, 0 }}; int code = sg_term_size(size); if (code) {} \
                         for (int64_t i = 0; i < 2 && i < a0.len; i++) a0.ptr[i] = size[i]; return ({gives}){{ .tag = 0 }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            SystemCall::TerminalRaw => {
                self.made.insert("process".to_string());
                (
                    "sg_system_terminal_raw",
                    vec![Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!("int code = sg_term_raw(a0.ptr, a0.len); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::TerminalRestore => {
                self.made.insert("process".to_string());
                (
                    "sg_system_terminal_restore",
                    vec![Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Long)))))],
                    format!("int code = sg_term_restore(a0.ptr, a0.len); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)")),
                )
            }
            SystemCall::SignalListen | SystemCall::SignalNext | SystemCall::SignalStop | SystemCall::SignalRaise | SystemCall::SignalNumber => {
                self.made.insert("signals".to_string());
                let int = Ty::Int(IntTy::Int);
                let long = Ty::Int(IntTy::Long);
                match call {
                    SystemCall::SignalListen => ("sg_system_signal_listen", vec![int], "return sg_sig_listen(a0);".to_string()),
                    SystemCall::SignalNext => ("sg_system_signal_next", vec![long], "return sg_sig_next(a0);".to_string()),
                    SystemCall::SignalStop => ("sg_system_signal_stop", vec![long], "sg_sig_stop(a0);".to_string()),
                    SystemCall::SignalRaise => ("sg_system_signal_raise", vec![int], "sg_sig_raise(a0);".to_string()),
                    _ => ("sg_system_signal_number", vec![int], "return sg_sig_numbers[a0];".to_string()),
                }
            }
            SystemCall::WatchNext | SystemCall::WatchStop => {
                self.made.extend(["watch", "io", "files"].map(str::to_string));
                let long = Ty::Int(IntTy::Long);
                match call {
                    SystemCall::WatchStop => ("sg_system_watch_stop", vec![long], "sg_fw_stop(a0);".to_string()),
                    _ => (
                        "sg_system_watch_next",
                        vec![long, Ty::Bool, Ty::Ref(Box::new(Ty::List(Box::new(Ty::Str)))), Ty::Ref(Box::new(Ty::List(Box::new(Ty::Int(IntTy::Byte)))))],
                        format!(
                            "sg_fw_item* e = NULL; int64_t n = 0; int code = sg_fw_next(a0, a1, &e, &n); if (code) {} \
                             for (int64_t i = 0; i < n; i++) sg_name_own((uint8_t**)&e[i].name, &e[i].len); \
                             if (n > 0) {{ if (a2->len + n > a2->cap) a2->ptr = sg_reserve(a2->ptr, &a2->cap, a2->len + n, sizeof *a2->ptr, _Alignof(__typeof__(*a2->ptr))); \
                             if (a3->len + n > a3->cap) a3->ptr = sg_reserve(a3->ptr, &a3->cap, a3->len + n, sizeof *a3->ptr, _Alignof(__typeof__(*a3->ptr))); }} \
                             for (int64_t i = 0; i < n; i++) {{ a2->ptr[a2->len++] = (sg_string){{ (uint8_t*)e[i].name, e[i].len, e[i].len + 1 }}; a3->ptr[a3->len++] = e[i].kind; }} \
                             free(e); return ({gives}){{ .tag = 0 }};",
                            failed("sg_io_error(code)")
                        ),
                    ),
                }
            }
            SystemCall::PipeReader => {
                self.made.extend(["process".to_string(), "net".to_string(), "process pipes".to_string()]);
                ("sg_system_reader", vec![Ty::Int(IntTy::Long)], "return sg_proc_reader(a0);".to_string())
            }
            SystemCall::PipeWriter => {
                self.made.insert("process".to_string());
                ("sg_system_writer", vec![Ty::Int(IntTy::Long)], "return sg_proc_writer(a0);".to_string())
            }
            SystemCall::WaitAsync | SystemCall::UdpSendAsync | SystemCall::UdpReceiveAsync | SystemCall::LookupAsync | SystemCall::SignalNextAsync | SystemCall::WatchWaitAsync => {
                unreachable!("the checker has the async calls of `System` awaited where they are written")
            }
            SystemCall::UdpBind
            | SystemCall::UdpConnect
            | SystemCall::UdpSend
            | SystemCall::UdpReceive
            | SystemCall::SocketName
            | SystemCall::StreamName
            | SystemCall::StreamOption
            | SystemCall::CloseSocket
            | SystemCall::UdpAdopt
            | SystemCall::InterfaceIndex
            | SystemCall::Lookup => {
                self.made.extend(["net".to_string(), "udp".to_string()]);
                let fd = || Ty::Int(IntTy::Long);
                let address = || [Ty::Bool, Ty::Int(IntTy::Ulong), Ty::Int(IntTy::Ulong), Ty::Int(IntTy::Int), Ty::Int(IntTy::Uint)];
                let bits = || Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Ulong)))));
                let buffer = |mode: fn(Box<Ty>) -> Ty| mode(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
                match call {
                    SystemCall::UdpBind => (
                        "sg_system_udp_bind",
                        address().to_vec(),
                        format!("int64_t fd = -1; int code = sg_udp_bind(a0, a1, a2, a3, a4, &fd); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ fd }} }};", failed("sg_io_error(code)")),
                    ),
                    SystemCall::UdpConnect => ("sg_system_udp_connect", [vec![fd()], address().to_vec()].concat(), plain("sg_udp_connect(a0, a1, a2, a3, a4, a5)")),
                    SystemCall::UdpSend => (
                        "sg_system_udp_send",
                        [vec![fd(), buffer(Ty::Read), Ty::Bool], address().to_vec()].concat(),
                        plain("sg_udp_send(a0, a1.ptr, a1.len, a2, a3, a4, a5, a6, a7)"),
                    ),
                    SystemCall::UdpReceive => ("sg_system_udp_receive", vec![fd(), buffer(Ty::Ref), bits(), Ty::Bool], plain("sg_udp_recv(a0, a1.ptr, a1.len, a2.ptr, a2.len, a3)")),
                    SystemCall::UdpAdopt => (
                        "sg_system_udp_adopt",
                        vec![fd()],
                        format!("bool v6 = false; int code = sg_udp_adopt(a0, &v6); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ v6 }} }};", failed("sg_io_error(code)")),
                    ),
                    SystemCall::InterfaceIndex => ("sg_system_interface_index", vec![text()], "return sg_udp_interface(a0);".to_string()),
                    SystemCall::SocketName => ("sg_system_socket_address", vec![fd(), Ty::Bool, bits()], "return sg_udp_name((int)a0, a1, a2.ptr, a2.len);".to_string()),
                    SystemCall::StreamName => (
                        "sg_system_stream_address",
                        vec![Ty::Read(Box::new(Ty::Socket(Net::Tcp))), Ty::Bool, bits()],
                        "return sg_udp_name(a0->fd, a1, a2.ptr, a2.len);".to_string(),
                    ),
                    SystemCall::StreamOption => (
                        "sg_system_stream_option",
                        vec![Ty::Read(Box::new(Ty::Socket(Net::Tcp))), Ty::Int(IntTy::Int), Ty::Int(IntTy::Long)],
                        plain("sg_net_option(a0->fd, a1, a2)"),
                    ),
                    SystemCall::CloseSocket => ("sg_system_close_socket", vec![fd()], "sg_net_close((int)a0);".to_string()),
                    _ => (
                        "sg_system_lookup",
                        vec![text(), Ty::Ref(Box::new(Ty::List(Box::new(Ty::Int(IntTy::Ulong)))))],
                        format!(
                            "char host[256]; if (!sg_udp_host(a0, host)) {} \
                             sg_addrinfo* list = NULL; int code = sg_net_lookup(host, \"0\", false, &list); if (code) {} \
                             int64_t n = sg_udp_found(list, NULL); \
                             if (n > 0) {{ if (a1->len + n > a1->cap) a1->ptr = sg_reserve(a1->ptr, &a1->cap, a1->len + n, sizeof *a1->ptr, _Alignof(__typeof__(*a1->ptr))); \
                             (void)sg_udp_found(list, a1->ptr + a1->len); a1->len += n; }} \
                             sg_freeaddrinfo(list); return ({gives}){{ .tag = 0 }};",
                            failed("sg_io_error(SG_HOST_NOT_FOUND)"),
                            failed("sg_io_error(code)")
                        ),
                    ),
                }
            }
            SystemCall::ColourTerminal => {
                self.made.insert("io".to_string());
                ("sg_system_colour", Vec::new(), "return sg_sys_colour();".to_string())
            }
            SystemCall::CharCategory => {
                self.made.insert("unicode".to_string());
                ("sg_system_char_category", vec![Ty::Char], "return sg_uni_category(a0);".to_string())
            }
            // Names of the system as text and back (choices 1950 and 1952).
            SystemCall::NameBytes => (
                "sg_system_name_bytes",
                vec![text(), Ty::Ref(Box::new(Ty::List(Box::new(Ty::Int(IntTy::Byte)))))],
                "if (a0.len > 0) { if (a1->len + a0.len > a1->cap) a1->ptr = sg_reserve(a1->ptr, &a1->cap, a1->len + a0.len, 1, 1); \
                 a1->len += sg_name_unescape(a0.ptr, a0.len, a1->ptr + a1->len); }"
                    .to_string(),
            ),
            SystemCall::NameText => (
                "sg_system_name_text",
                vec![read_bytes()],
                "int64_t m; uint8_t* e = sg_name_escape(a0.ptr, a0.len, &m); if (e) return (sg_string){ e, m, m + 1 }; \
                 if (a0.len == 0) return SG_LIT(\"\", 0); \
                 uint8_t* t = malloc((size_t)a0.len + 1); if (!t) abort(); memcpy(t, a0.ptr, (size_t)a0.len); t[a0.len] = 0; \
                 return (sg_string){ t, a0.len, a0.len + 1 };"
                    .to_string(),
            ),
            SystemCall::Crc32Hardware => {
                self.made.insert("hardware hash".to_string());
                ("sg_system_crc32_hardware", vec![Ty::Int(IntTy::Uint), read_bytes()], "return sg_crc32_hw(a0, a1.ptr, a1.len);".to_string())
            }
            SystemCall::Sha256Hardware => {
                self.made.insert("hardware hash".to_string());
                (
                    "sg_system_sha256_hardware",
                    vec![Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Uint))))), read_bytes()],
                    "return a0.len == 8 && sg_sha256_hw(a0.ptr, a1.ptr, a1.len / 64);".to_string(),
                )
            }
            SystemCall::Variable => (
                "sg_system_variable",
                vec![text(), bytes()],
                "int64_t n = 0; const char* v = sg_env_variable(a0, &n); if (!v) return false; \
                 if (n > 0) { if (a1->len + n > a1->cap) a1->ptr = sg_reserve(a1->ptr, &a1->cap, a1->len + n, 1, 1); memcpy(a1->ptr + a1->len, v, (size_t)n); a1->len += n; } \
                 return true;"
                    .to_string(),
            ),
        };
        self.io_glue(fname, &params, &body, &gives, span)?;
        Ok(fname)
    }

    /// `sg_io_error(code)` and `sg_io_bad_text(at)`: the `IoError` for a code the system gave,
    /// and for a byte that is not UTF-8.
    fn io_error(&mut self, span: Span) -> Res<()> {
        self.made.insert("io".to_string());
        let error_c = self.ctype(&Ty::Enum("std.IoError".to_string()), span)?;
        if self.made.insert("sg_io_error".to_string()) {
            let _ = writeln!(
                self.glue,
                "static {error_c} sg_io_error(int code) {{ int kind = sg_io_kind(code); \
                 if (kind == 5) return ({error_c}){{ .tag = 5, .u.v5 = {{ code }} }}; return ({error_c}){{ .tag = (uint8_t)kind }}; }}\n\
                 static {error_c} sg_io_bad_text(int64_t at) {{ return ({error_c}){{ .tag = 4, .u.v4 = {{ at }} }}; }}\n\
                 static inline {error_c} sg_io_cancelled(void) {{ return ({error_c}){{ .tag = 6 }}; }}\n\
                 static {error_c} sg_io_at2({error_c} e, sg_str a, sg_str b, bool two) {{ \
                 if (e.path || (!two && a.len == 0)) return e; int64_t n = a.len + (two ? 4 + b.len : 0); \
                 struct sg_io_path* p = malloc(sizeof *p + (size_t)n); if (!p) abort(); \
                 p->len = n; p->first = a.len; if (a.len) memcpy(p->bytes, a.ptr, (size_t)a.len); \
                 if (two) {{ memcpy(p->bytes + a.len, \" -> \", 4); if (b.len) memcpy(p->bytes + a.len + 4, b.ptr, (size_t)b.len); }} \
                 e.path = p; return e; }}\n\
                 static inline {error_c} sg_io_at({error_c} e, sg_str a) {{ return sg_io_at2(e, a, a, false); }}"
            );
        }
        Ok(())
    }

    /// A function of the glue that the calls of `File` and the methods of the streams go
    /// through, written once.
    fn io_glue(&mut self, fname: &str, params: &[Ty], body: &str, gives: &str, span: Span) -> Res<()> {
        if self.made.insert(fname.to_string()) {
            let mut written = Vec::new();
            for (index, param) in params.iter().enumerate() {
                written.push(format!("{} a{index}", self.ctype(param, span)?));
            }
            let written = if written.is_empty() { "void".to_string() } else { written.join(", ") };
            let _ = writeln!(self.glue, "static {gives} {fname}({written}) {{ {body} }}");
            self.sigs.insert(fname.to_string(), params.to_vec());
        }
        Ok(())
    }

    /// The functions of `File`: the function of the glue that gives `result`, written once,
    /// and its name.
    fn io_whole(&mut self, call: IoCall, result: &Ty, span: Span) -> Res<&'static str> {
        self.io_error(span)?;
        let gives = self.ctype(result, span)?;
        // Each names the path it was given (2443).
        let failed = |cause: &str| format!("return ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_at({cause}, a0) }} }};");
        let text = Ty::Read(Box::new(Ty::Str));
        let (fname, params, body) = match call {
            IoCall::ReadText => (
                "sg_file_read_text",
                vec![text],
                format!(
                    "uint8_t* bytes = NULL; int64_t n = 0; int code = sg_read_file(a0, &bytes, &n); if (code) {} \
                     int64_t bad = sg_utf8_bad(bytes, n); if (bad >= 0) {{ free(bytes); {} }} \
                     if (n == 0) {{ free(bytes); return ({gives}){{ .tag = 0, .u.v0 = {{ SG_LIT(\"\", 0) }} }}; }} \
                     return ({gives}){{ .tag = 0, .u.v0 = {{ (sg_string){{ bytes, n, n }} }} }};",
                    failed("sg_io_error(code)"),
                    failed("sg_io_bad_text(bad)")
                ),
            ),
            IoCall::ReadBytes => {
                let list = self.ctype(&Ty::List(Box::new(Ty::Int(IntTy::Byte))), span)?;
                (
                    "sg_file_read_bytes",
                    vec![text],
                    format!(
                        "uint8_t* bytes = NULL; int64_t n = 0; int code = sg_read_file(a0, &bytes, &n); if (code) {} \
                         if (n == 0) {{ free(bytes); return ({gives}){{ .tag = 0, .u.v0 = {{ ({list}){{ 0 }} }} }}; }} \
                         return ({gives}){{ .tag = 0, .u.v0 = {{ ({list}){{ bytes, n, n }} }} }};",
                        failed("sg_io_error(code)")
                    ),
                )
            }
            IoCall::WriteText | IoCall::AppendText | IoCall::WriteBytes => {
                let (fname, second) = match call {
                    IoCall::WriteText => ("sg_file_write_text", text.clone()),
                    IoCall::AppendText => ("sg_file_append_text", text.clone()),
                    _ => ("sg_file_write_bytes", Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))))),
                };
                (
                    fname,
                    vec![text, second],
                    format!(
                        "int code = sg_write_file(a0, a1.ptr, a1.len, {}); if (code) {} return ({gives}){{ .tag = 0 }};",
                        call == IoCall::AppendText,
                        failed("sg_io_error(code)")
                    ),
                )
            }
            IoCall::Open | IoCall::OpenRegular | IoCall::Create | IoCall::OpenAppend | IoCall::OpenWrite | IoCall::OpenUpdate => {
                let (fname, open, ctype) = match call {
                    IoCall::OpenUpdate => ("sg_file_open_update", "sg_open_writer(a0, 4, ", "sg_writer"),
                    IoCall::Open => ("sg_file_open", "sg_open_reader(a0, ", "sg_reader"),
                    IoCall::OpenRegular => ("sg_file_open_regular", "sg_open_regular(a0, ", "sg_reader"),
                    IoCall::Create => ("sg_file_create", "sg_open_writer(a0, 1, ", "sg_writer"),
                    IoCall::OpenAppend => ("sg_file_open_append", "sg_open_writer(a0, 2, ", "sg_writer"),
                    _ => ("sg_file_open_write", "sg_open_writer(a0, 3, ", "sg_writer"),
                };
                (fname, vec![text], format!("{ctype} s; int code = {open}&s); if (code) {} return ({gives}){{ .tag = 0, .u.v0 = {{ s }} }};", failed("sg_io_error(code)")))
            }
        };
        self.io_glue(fname, &params, &body, &gives, span)?;
        Ok(fname)
    }

    /// The methods of `StreamReader` and `StreamWriter`. Reading and writing go through the
    /// stream's address; `close` takes the writer.
    fn stream(&mut self, call: StreamCall, recv: &'a Expr, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        let span = expr.span;
        self.io_error(span)?;
        let gives = self.ctype(&expr.ty, span)?;
        let failed = |cause: &str| format!("return ({gives}){{ .tag = 1, .u.v1 = {{ {cause} }} }};");
        // `Ok()`, or the error a code stands for.
        let done = |code: &str| format!("({{ int c_ = {code}; c_ ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(c_) }} }} : ({gives}){{ .tag = 0 }}; }})");
        let before = self.mark();
        match call {
            StreamCall::Close => {
                let value = match recv.is_place() {
                    true => {
                        let place = self.lvalue(recv)?;
                        self.move_of(&Ty::Writer, &place)
                    }
                    false => self.value(recv)?,
                };
                let receiver = self.part(recv, &Ty::Writer, value, before);
                let body = format!("int code = sg_writer_close(&a0); if (code) {} return ({gives}){{ .tag = 0 }};", failed("sg_io_error(code)"));
                self.io_glue("sg_writer_close_r", &[Ty::Writer], &body, &gives, span)?;
                self.call("sg_writer_close_r".to_string(), Some(receiver), args, head, &expr.ty)
            }
            StreamCall::Lines => {
                let (temp, loc) = (self.temp(), self.loc(span));
                Ok(format!("({{ sg_reader* {temp} = {}; SG_IN_HOLD({temp}, false, {loc}); (sg_read_lines){{ {temp}, false, {loc} }}; }})", self.list_address(recv)?))
            }
            StreamCall::IsTerminal => {
                let ask = match recv.ty.strip_borrow() {
                    Ty::Reader(_) => "sg_reader_terminal",
                    _ => "sg_writer_terminal",
                };
                Ok(format!("{ask}({})", self.list_address(recv)?))
            }
            StreamCall::Position => {
                let temp = self.temp();
                let ask = match recv.ty.strip_borrow() {
                    Ty::Reader(_) => "sg_reader_position",
                    _ => "sg_writer_position",
                };
                let stream = self.list_address(recv)?;
                Ok(format!(
                    "({{ int64_t {temp}a = 0; int c_ = {ask}({stream}, &{temp}a); \
                     c_ ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(c_) }} }} : ({gives}){{ .tag = 0, .u.v0 = {{ {temp}a }} }}; }})"
                ))
            }
            StreamCall::OpenReader => {
                let temp = self.temp();
                let stream = self.list_address(recv)?;
                Ok(format!(
                    "({{ sg_reader {temp}r; int c_ = sg_writer_reader({stream}, &{temp}r); \
                     c_ ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(c_) }} }} : ({gives}){{ .tag = 0, .u.v0 = {{ {temp}r }} }}; }})"
                ))
            }
            StreamCall::Flush => Ok(done(&format!("sg_writer_flush({})", self.list_address(recv)?))),
            StreamCall::SyncData | StreamCall::Sync => {
                Ok(done(&format!("sg_writer_sync({}, {})", self.list_address(recv)?, call == StreamCall::SyncData)))
            }
            StreamCall::SetLength => {
                let (temp, writer) = (self.temp(), self.list_address(recv)?);
                let length = self.value(&args[0])?;
                Ok(format!("({{ sg_writer* {temp} = {writer}; {}; }})", done(&format!("sg_writer_set_length({temp}, {length})"))))
            }
            // The lock of the file (1979): a lock tried gives whether it was got.
            StreamCall::Lock | StreamCall::LockShared | StreamCall::TryLock | StreamCall::TryLockShared | StreamCall::Unlock => {
                let kind = match call {
                    StreamCall::Lock => 0,
                    StreamCall::LockShared => 1,
                    StreamCall::TryLock => 2,
                    StreamCall::TryLockShared => 3,
                    _ => 4,
                };
                let ask = match recv.ty.strip_borrow() {
                    Ty::Reader(_) => "sg_reader_lock",
                    _ => "sg_writer_lock",
                };
                let stream = self.list_address(recv)?;
                Ok(match kind {
                    2 | 3 => format!(
                        "({{ int c_ = {ask}({stream}, {kind}); c_ == SG_LOCK_BUSY ? ({gives}){{ .tag = 0, .u.v0 = {{ false }} }} : c_ ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(c_) }} }} : ({gives}){{ .tag = 0, .u.v0 = {{ true }} }}; }})"
                    ),
                    _ => done(&format!("{ask}({stream}, {kind})")),
                })
            }
            // The bytes the block holds, looked at where they are.
            StreamCall::Buffered => {
                let (window, temp) = (self.ctype(&expr.ty, span)?, self.temp());
                let reader = self.list_address(recv)?;
                let loc = self.loc(span);
                Ok(format!("({{ sg_reader* {temp} = {reader}; SG_IN_HOLD({temp}, true, {loc}); ({window}){{ {temp}->block + {temp}->at, {temp}->len - {temp}->at }}; }})"))
            }
            StreamCall::Consume => {
                let temp = self.temp();
                let reader = self.list_address(recv)?;
                let count = self.value(&args[0])?;
                let loc = self.loc(span);
                Ok(format!("({{ sg_reader* {temp} = {reader}; int64_t {temp}n = {count}; SG_IN_HOLD({temp}, true, {loc}); SG_IN_TAKE({temp}); sg_reader_consume({temp}, {temp}n, {loc}); SG_IN_GIVE({temp}); }})"))
            }
            // The glue of `fill` takes where the block ended for `fillAsync`, which the call
            // without `Async` does not look at.
            StreamCall::Fill => {
                let (fname, _) = self.stream_glue(call, &expr.ty, false, span)?;
                let (temp, loc) = (self.temp(), self.loc(span));
                Ok(format!("({{ sg_reader* {temp} = {}; SG_IN_HOLD({temp}, true, {loc}); {fname}({temp}, 0); }})", self.list_address(recv)?))
            }
            // `SeekFrom` holds a `long` in each of its variants (0 `Start`, 1 `End`, 2 `Current`).
            StreamCall::Seek => {
                let temp = self.temp();
                let stream = self.list_address(recv)?;
                let seek = if recv.ty.strip_borrow() == &Ty::Writer { "sg_writer_seek" } else { "sg_reader_seek" };
                let from_ty = self.ctype(&args[0].ty, span)?;
                let from = self.value(&args[0])?;
                Ok(format!(
                    "({{ {from_ty} {temp}f = {from}; int64_t {temp}o = {temp}f.tag == 0 ? {temp}f.u.v0.m_offset : {temp}f.tag == 1 ? {temp}f.u.v1.m_offset : {temp}f.u.v2.m_offset; \
                     int64_t {temp}a = 0; int c_ = {seek}({stream}, (int){temp}f.tag, {temp}o, &{temp}a); \
                     c_ ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(c_) }} }} : ({gives}){{ .tag = 0, .u.v0 = {{ {temp}a }} }}; }})"
                ))
            }
            // Where several tasks run, a standard stream is written through a block of the call's
            // own (`sg_std_put`); `SG_THREADS` is a constant, so elsewhere the test is gone.
            StreamCall::Write | StreamCall::WriteLine => {
                let temp = self.temp();
                let out = self.list_address(recv)?;
                let written = self.write_into(&format!("{temp}p"), &args[0])?;
                let end = if call == StreamCall::WriteLine { format!(" sg_put({temp}p, \"\\n\", 1);") } else { String::new() };
                let put = format!("({temp}p == &{temp}->buf ? sg_writer_wrote({temp}) : sg_std_put({temp}, {temp}p))");
                Ok(format!(
                    "({{ sg_writer* {temp} = {out}; sg_string {temp}b = SG_LIT(\"\", 0); sg_string* {temp}p = SG_THREADS && {temp}->std ? &{temp}b : &{temp}->buf; \
                     {written};{end} {}; }})",
                    done(&put)
                ))
            }
            StreamCall::ReadLine | StreamCall::ReadLineBytes | StreamCall::ReadText | StreamCall::ReadBytes | StreamCall::ReadSome | StreamCall::WriteBytes | StreamCall::WritePieces => {
                let (fname, params) = self.stream_glue(call, &expr.ty, false, span)?;
                let mut receiver = self.list_address(recv)?;
                if !matches!(call, StreamCall::WriteBytes | StreamCall::WritePieces) {
                    let (temp, loc) = (self.temp(), self.loc(span));
                    receiver = format!("({{ sg_reader* {temp} = {receiver}; SG_IN_HOLD({temp}, false, {loc}); {temp}; }})");
                }
                let receiver = self.part(recv, &params[0], receiver, before);
                self.call(fname.to_string(), Some(receiver), args, head, &expr.ty)
            }
        }
    }

    /// The function of the glue for a method of a stream that reads, or writes bytes, which
    /// gives `result`, written once: its name, and the types it is given, the stream first.
    /// With `unheld`, for a reader, a second function for the async read done in place (`_n`):
    /// its caller holds the input, it reads only what the block of the reader can give without
    /// the system, and it says whether it did, with what it gives in `out`.
    fn stream_glue(&mut self, call: StreamCall, result: &Ty, unheld: bool, span: Span) -> Res<(&'static str, Vec<Ty>)> {
        self.io_error(span)?;
        let gives = self.ctype(result, span)?;
        let reader = match call {
            StreamCall::WriteBytes | StreamCall::WritePieces => Ty::Ref(Box::new(Ty::Writer)),
            _ => Ty::Ref(Box::new(Ty::Reader(false))),
        };
        let bytes = |mode: fn(Box<Ty>) -> Ty| mode(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
        // The body, as the call holds the input and gives its value (`now` false), or as `_n`.
        let body = |now: bool| {
            let give = |value: String| match now {
                false => format!("return {value};"),
                true => format!("{{ *out = {value}; return true; }}"),
            };
            let failed = |cause: &str| give(format!("({gives}){{ .tag = 1, .u.v1 = {{ {cause} }} }}"));
            let (take, put) = if now { ("", "") } else { ("SG_IN_TAKE(a0); ", "SG_IN_GIVE(a0); ") };
            match call {
                StreamCall::ReadBytes => format!(
                    "{}int64_t got = 0; {take}int code = sg_read_bytes(a0, a1.ptr, a1.len, &got); {put}if (code) {} {}",
                    if now { "if (!a0->ended && a0->len - a0->at < a1.len) return false; " } else { "" },
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ got }} }}"))
                ),
                StreamCall::ReadSome => format!(
                    "{}int64_t got = 0; {take}int code = sg_read_some(a0, a1.ptr, a1.len, &got); {put}if (code) {} {}",
                    if now { "if (!a0->ended && a0->at == a0->len && a1.len > 0) return false; " } else { "" },
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ got }} }}"))
                ),
                StreamCall::WriteBytes => format!(
                    "int code = sg_writer_bytes(a0, a1.ptr, a1.len); if (code) {} {}",
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0 }}"))
                ),
                StreamCall::WritePieces => format!(
                    "int code = sg_writer_pieces(a0, (const sg_wpiece*)a1->ptr, a1->len); if (code) {} {}",
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0 }}"))
                ),
                // In place, the block answers when more came since the call began, at the end, or
                // when it is full; `a1`: where the bytes it held ended.
                StreamCall::Fill if now => format!(
                    "if (a0->done + (a0->len - a0->at) > a1 || a0->ended) {} int code = sg_reader_full(a0); if (code) {} return false;",
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ a0->done + (a0->len - a0->at) > a1 }} }}")),
                    failed("sg_io_error(code)"),
                ),
                StreamCall::Fill => format!(
                    "(void)a1; bool more = false; SG_IN_TAKE(a0); int code = sg_reader_more(a0, &more); SG_IN_GIVE(a0); if (code) {} {}",
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ more }} }}"))
                ),
                // The list of bytes is grown as a text is, both blocks of `malloc` with a length and
                // a room; no byte is checked.
                StreamCall::ReadLineBytes => format!(
                    "bool more = false; int64_t bad = 0; sg_string s = {{ a1->ptr, 0, a1->cap }}; {take}int code = sg_read_line_any(a0, &s, &more, &bad, {now}, false); {put}\
                     a1->ptr = s.ptr; a1->len = s.len; a1->cap = s.cap; {}if (code) {} {}",
                    if now { "if (code == -2) return false; " } else { "" },
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ more }} }}"))
                ),
                StreamCall::ReadLine => format!(
                    "bool more = false; int64_t bad = 0; {take}int code = sg_read_line_at(a0, a1, &more, &bad, {now}); {put}{}if (code == -1) {} if (code) {} {}",
                    if now { "if (code == -2) return false; " } else { "" },
                    failed("sg_io_bad_text(bad)"),
                    failed("sg_io_error(code)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ more }} }}"))
                ),
                _ => format!(
                    "{}{take}int64_t start = a0->done; sg_string text; int code = sg_read_rest(a0, &text); {put}if (code) {} \
                     int64_t bad = sg_utf8_bad(text.ptr, text.len); if (bad >= 0) {{ sg_drop_string(&text); {} }} {}",
                    if now { "if (!a0->ended) return false; " } else { "" },
                    failed("sg_io_error(code)"),
                    failed("sg_io_bad_text(start + bad)"),
                    give(format!("({gives}){{ .tag = 0, .u.v0 = {{ text }} }}"))
                ),
            }
        };
        let (fname, params) = match call {
            StreamCall::ReadBytes => ("sg_reader_bytes_r", vec![reader, bytes(Ty::Ref)]),
            StreamCall::ReadSome => ("sg_reader_some_r", vec![reader, bytes(Ty::Ref)]),
            StreamCall::WriteBytes => ("sg_writer_bytes_r", vec![reader, bytes(Ty::Read)]),
            StreamCall::WritePieces => ("sg_writer_pieces_r", vec![reader, Ty::Read(Box::new(Ty::List(Box::new(bytes(Ty::Read)))))]),
            StreamCall::ReadLine => ("sg_reader_line_r", vec![reader, Ty::Ref(Box::new(Ty::Str))]),
            StreamCall::ReadLineBytes => ("sg_reader_line_bytes_r", vec![reader, Ty::Ref(Box::new(Ty::List(Box::new(Ty::Int(IntTy::Byte)))))]),
            StreamCall::Fill => ("sg_reader_fill_r", vec![reader, Ty::Int(IntTy::Long)]),
            _ => ("sg_reader_text_r", vec![reader]),
        };
        self.io_glue(fname, &params, &body(false), &gives, span)?;
        if unheld && !matches!(call, StreamCall::WriteBytes | StreamCall::WritePieces) && self.made.insert(format!("{fname}_n")) {
            let mut written = Vec::new();
            for (index, param) in params.iter().enumerate() {
                written.push(format!("{} a{index}", self.ctype(param, span)?));
            }
            let _ = writeln!(self.glue, "static bool {fname}_n({}, {gives}* out) {{ {} }}", written.join(", "), body(true));
        }
        // The receiver is not one of the arguments the signature lists.
        let listed = params[1..].to_vec();
        self.sigs.insert(fname.to_string(), listed);
        Ok((fname, params))
    }

    /// `sg_read_lines_next`: the next line of `reader.lines()` as a text of its own, or the
    /// error that ends it. `item`: the `Result<string, IoError>` it gives.
    fn read_lines_glue(&mut self, span: Span) -> Res<()> {
        if !self.made.insert("sg_read_lines_next".to_string()) {
            return Ok(());
        }
        self.io_error(span)?;
        let item = self.ctype(&TextIter::ReadLines.item(), span)?;
        let _ = writeln!(
            self.glue,
            "static bool sg_read_lines_next(sg_read_lines* it, {item}* out) {{ if (it->done) return false; \
             sg_string line = SG_LIT(\"\", 0); bool more = false; int64_t bad = 0; SG_IN_HOLD(it->r, false, it->loc); SG_IN_TAKE(it->r); int code = sg_read_line(it->r, &line, &more, &bad); SG_IN_GIVE(it->r); \
             if (code == 0 && more) {{ *out = ({item}){{ .tag = 0, .u.v0 = {{ line }} }}; return true; }} \
             sg_drop_string(&line); it->done = true; if (code == 0) return false; \
             *out = ({item}){{ .tag = 1, .u.v1 = {{ code == -1 ? sg_io_bad_text(bad) : sg_io_error(code) }} }}; return true; }}"
        );
        Ok(())
    }

    /// `Task.run(work, a, b)`: a call of the starter of the function's type (`task_starter`),
    /// which is given where the task starts, the function and its arguments, as a call takes
    /// them: they go to the task, which owns them.
    fn task_run(&mut self, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        let Ty::Func(params, ret) = args[0].ty.strip_borrow().clone() else { unreachable!("the checker lets `Task.run` start only a function") };
        let func = Ty::Func(params.clone(), ret);
        let starter = self.task_starter(&func, expr.span)?;
        let name = match &args[0].kind {
            ExprKind::FuncRef(name) => c_string(short_name(name)),
            _ => "NULL".to_string(),
        };
        let site = self.site(name, expr.span);
        let mut takes = vec![func];
        takes.extend(params);
        self.sigs.insert(starter.clone(), takes);
        self.call(starter, Some(site), args, head, &expr.ty)
    }

    /// Where a task is started (`sg_site`), as the first value of the call that starts it: the
    /// name of its function, in C, and the line.
    fn site(&mut self, name: String, span: Span) -> Part {
        // The record is a constant, so a task started inside the language's own module is placed
        // where it is started there, not where the program called the module (`sg_caller`).
        let loc = match self.at {
            true => {
                self.locs.push((self.sources.snippet(span), false));
                format!("sg_loc_{}", self.locs.len() - 1)
            }
            false => self.loc(span),
        };
        // A task given to a group where it is started is under the group from its first line.
        match self.unwinds {
            true => self.sites.push(format!("{{ {name}, {loc}, {} }}", self.grouping == Some(span))),
            false => self.sites.push(format!("{{ {name}, {loc} }}")),
        }
        Part {
            ctype: "const sg_site*".to_string(),
            value: format!("(&sg_site_{})", self.sites.len() - 1),
            effect: Effect::Reads,
            settled: true,
            pre: (self.pre.len(), self.pre.len()),
            leaves: false,
            span,
            owns: None,
        }
    }

    /// `await e`, written before the statement: what it waits for is started, and the function
    /// comes back to the next line after it waited (`resume_point`), until it is there. The
    /// value is then kept in a temporary, since the room it is in is used by the next `await`.
    /// An async function awaited in place runs in a frame inside this one; a delay awaited in
    /// place is kept here too. Any other task is waited for as a task.
    fn await_value(&mut self, inner: &'a Expr, head: bool, expr: &'a Expr) -> Res<String> {
        let result = |this: &mut Self, value: String| -> Res<String> {
            if matches!(expr.ty, Ty::Void | Ty::Never) {
                if !value.is_empty() {
                    this.pre.push(format!("{value};"));
                }
                return Ok("((void)0)".to_string());
            }
            let (ctype, temp) = (this.ctype(&expr.ty, expr.span)?, this.temp());
            this.pre.push(format!("{ctype} {temp} = {value};"));
            Ok(temp)
        };
        // An async function or method awaited here runs in a frame of this one: its arguments
        // are put in the frame, then it runs until it waits, and again each time this resumes.
        let awaited = match &inner.kind {
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if self.asyncs.contains(name.as_str()) => Some((cname(name), None, args)),
            ExprKind::Call { args, callee: Callee::Static { owner, name }, .. } if self.async_methods.contains(&format!("{owner}.{name}")) => {
                Some((cname(&format!("{owner}.{name}")), None, args))
            }
            ExprKind::Method { recv, name, args, callee: Callee::Method { owner, this, whole }, .. } if self.async_methods.contains(&format!("{owner}.{name}")) => {
                Some((cname(&format!("{owner}.{name}")), Some((&**recv, owner, *this, *whole)), args))
            }
            _ => None,
        };
        if let Some((name, method, args)) = awaited {
            let frame = self.temp();
            self.pre.push(format!("F_{name} {frame};"));
            let mut leading = vec![Part {
                ctype: format!("F_{name}*"),
                value: format!("(&{frame})"),
                effect: Effect::Reads,
                settled: true,
                pre: (self.pre.len(), self.pre.len()),
                leaves: false,
                span: inner.span,
                owns: None,
            }];
            if let Some((recv, owner, this, whole)) = method {
                leading.push(self.method_receiver(recv, owner, this, whole)?);
            }
            self.site = Some(inner.span);
            let init = self.call_with(format!("a_init_{name}"), leading, args, head, &Ty::Void)?;
            self.pre.push(format!("{init};"));
            self.resume_point(expr.span);
            self.pre.push(format!("if (!a_poll_{name}(&{frame})) return false;"));
            return result(self, if matches!(expr.ty, Ty::Void | Ty::Never) { String::new() } else { format!("{frame}.sg_ret") });
        }
        match &inner.kind {
            // `await System.waitAsync(pid, read token, ref ended)`: a thread waits for the end of
            // the program while the task waits for the thread; the program is then taken away
            // here, at once.
            ExprKind::Method { args, callee: Callee::System(SystemCall::WaitAsync), .. } => {
                self.made.extend(["process".to_string(), "process async".to_string(), "async io".to_string(), "tasks".to_string(), "net".to_string()]);
                self.io_error(inner.span)?;
                let pid = self.value_as(&args[0], &Ty::Int(IntTy::Long))?;
                let token = format!("(*{})", self.value(&args[1])?);
                let ended = self.value(&args[2])?;
                let (wait, loc) = (self.temp(), self.loc(inner.span));
                self.pre.push(format!("sg_io_proc {wait}; sg_proc_wait_start(&{wait}, {pid}, {token}, {loc});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_proc_wait_ready(&{wait})) return false;"));
                let ctype = self.ctype(&expr.ty, expr.span)?;
                let reaped = self.temp();
                self.pre.push(format!(
                    "int64_t {reaped}[2]; {reaped}[0] = {reaped}[1] = 0; if ({wait}.state != SG_CANCELLED) {{ (void)sg_proc_reap({pid}, {reaped}); \
                     for (int64_t i = 0; i < 2 && i < ({ended}).len; i++) ({ended}).ptr[i] = {reaped}[i]; }}"
                ));
                result(self, format!("({wait}.state == SG_CANCELLED ? ({ctype}){{ .tag = 1, .u.v1 = {{ sg_io_cancelled() }} }} : ({ctype}){{ .tag = 0 }})"))
            }
            // `await System.udpSendAsync(...)` and `await System.udpReceiveAsync(...)`: a call of the
            // network in the frame (`sg_net_op`), as `stream.receiveAsync` is; several tasks may wait
            // for one socket, in its slot on the loop.
            ExprKind::Method { args, callee: Callee::System(call @ (SystemCall::UdpSendAsync | SystemCall::UdpReceiveAsync)), .. } => {
                self.made.extend(["net", "udp", "net async", "async io", "tasks"].map(str::to_string));
                self.io_error(inner.span)?;
                let gives = self.ctype(&expr.ty, expr.span)?;
                let (tmp, loc) = (self.temp(), self.loc(inner.span));
                // Every call of the network in a frame is in one room: one waits at a time.
                let op = NET_OP;
                let fd = self.value_as(&args[0], &Ty::Int(IntTy::Long))?;
                let buffer = self.value(&args[1])?;
                let slice = self.ctype(&args[1].ty, args[1].span)?;
                self.pre.push(format!("{slice} {tmp}b = {buffer};"));
                let (made, bits) = match call {
                    SystemCall::UdpSendAsync => {
                        let to = self.value(&args[2])?;
                        let v6 = self.value(&args[3])?;
                        let high = self.value_as(&args[4], &Ty::Int(IntTy::Ulong))?;
                        let low = self.value_as(&args[5], &Ty::Int(IntTy::Ulong))?;
                        let port = self.value_as(&args[6], &Ty::Int(IntTy::Int))?;
                        let scope = self.value_as(&args[7], &Ty::Int(IntTy::Uint))?;
                        let token = format!("(*{})", self.value(&args[8])?);
                        (format!("sg_net_udp_send_op({fd}, {tmp}b.ptr, {tmp}b.len, {to}, {v6}, {high}, {low}, {port}, {scope}, {token}, {loc})"), None)
                    }
                    _ => {
                        let bits = self.value(&args[2])?;
                        let bits_c = self.ctype(&args[2].ty, args[2].span)?;
                        self.pre.push(format!("{bits_c} {tmp}o = {bits};"));
                        let peek = self.value(&args[3])?;
                        let token = format!("(*{})", self.value(&args[4])?);
                        (format!("sg_net_udp_receive_op({fd}, {tmp}b.ptr, {tmp}b.len, {peek}, {token}, {loc})"), Some(format!("{tmp}o")))
                    }
                };
                self.pre.push(format!("sg_net_op {op} = {made}; sg_net_go(&{op});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_net_more(&{op})) return false;"));
                if let Some(bits) = bits {
                    self.pre.push(format!("if (!{op}.code) sg_udp_got({op}.done, &{op}.at, {bits}.ptr, {bits}.len);"));
                }
                result(self, format!("({op}.code ? ({gives}){{ .tag = 1, .u.v1 = {{ {op}.code == SG_CUT ? sg_io_cancelled() : sg_io_error({op}.code) }} }} : ({gives}){{ .tag = 0 }})"))
            }
            // `await System.lookupAsync(host, ref bits, read token)`: the name is looked up on a thread
            // of input and output while the task waits.
            ExprKind::Method { args, callee: Callee::System(SystemCall::LookupAsync), .. } => {
                self.made.extend(["net", "udp", "net async", "udp async", "async io", "tasks"].map(str::to_string));
                self.io_error(inner.span)?;
                let gives = self.ctype(&expr.ty, expr.span)?;
                let (wait, loc) = (self.temp(), self.loc(inner.span));
                let host = self.value(&args[0])?;
                let found = self.value(&args[1])?;
                let found_c = self.ctype(&args[1].ty, args[1].span)?;
                let token = format!("(*{})", self.value(&args[2])?);
                self.pre.push(format!("{found_c} {wait}o = {found}; sg_io_lookup {wait}; sg_udp_lookup_start(&{wait}, {host}, {token}, {loc});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_udp_lookup_ready(&{wait})) return false;"));
                self.pre.push(format!(
                    "if ({wait}.state != SG_CANCELLED && !{wait}.code) {{ int64_t {wait}n = sg_udp_found({wait}.list, NULL); \
                     if ({wait}n > 0) {{ if ({wait}o->len + {wait}n > {wait}o->cap) {wait}o->ptr = sg_reserve({wait}o->ptr, &{wait}o->cap, {wait}o->len + {wait}n, sizeof *{wait}o->ptr, _Alignof(__typeof__(*{wait}o->ptr))); \
                     (void)sg_udp_found({wait}.list, {wait}o->ptr + {wait}o->len); {wait}o->len += {wait}n; }} sg_freeaddrinfo({wait}.list); }}"
                ));
                result(self, format!(
                    "({wait}.state == SG_CANCELLED ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_cancelled() }} }} : {wait}.code ? ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error({wait}.code) }} }} : ({gives}){{ .tag = 0 }})"
                ))
            }
            // `await System.watchWaitAsync(watcher, read token)`: the task waits until the watcher
            // keeps a change or its folder is gone, or the token is cancelled.
            ExprKind::Method { args, callee: Callee::System(SystemCall::WatchWaitAsync), .. } => {
                self.made.extend(["watch", "watch async", "io", "files", "async io", "tasks"].map(str::to_string));
                let id = self.value_as(&args[0], &Ty::Int(IntTy::Long))?;
                let token = format!("(*{})", self.value(&args[1])?);
                let wait = self.temp();
                self.pre.push(format!("sg_fw_wait {wait}; sg_fw_wait_start(&{wait}, {id}, {token});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_fw_wait_ready(&{wait})) return false;"));
                let ctype = self.ctype(&expr.ty, expr.span)?;
                result(self, format!("({wait}.state == SG_CANCELLED ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})"))
            }
            // `await System.signalNextAsync(listener, read token, ref kind)`: the task waits until the
            // relay of the signals hands its listener one, or the token is cancelled.
            ExprKind::Method { args, callee: Callee::System(SystemCall::SignalNextAsync), .. } => {
                self.made.extend(["signals", "signals async", "async io", "tasks"].map(str::to_string));
                let id = self.value_as(&args[0], &Ty::Int(IntTy::Long))?;
                let token = format!("(*{})", self.value(&args[1])?);
                let kind = self.value(&args[2])?;
                let wait = self.temp();
                self.pre.push(format!("sg_sig_wait {wait}; sg_sig_wait_start(&{wait}, {id}, {token});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_sig_wait_ready(&{wait})) return false;"));
                self.pre.push(format!("if ({wait}.state == SG_OVER && ({kind}).len > 0) ({kind}).ptr[0] = {wait}.kind;"));
                let ctype = self.ctype(&expr.ty, expr.span)?;
                result(self, format!("({wait}.state == SG_CANCELLED ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})"))
            }
            ExprKind::Method { args, callee: Callee::Delay(told), .. } => {
                let delay = self.temp();
                let ms = self.value_as(&args[0], &Ty::Int(IntTy::Int))?;
                let token = match told {
                    true => format!("(*{})", self.value(&args[1])?),
                    false => "NULL".to_string(),
                };
                let loc = self.loc(inner.span);
                self.pre.push(format!("sg_delay {delay}; sg_delay_start(&{delay}, {ms}, {told}, {token}, {loc});"));
                self.resume_point(expr.span);
                // A delay given a token can say it was cancelled, so a task let go ends it (1692).
                let over = if *told { "sg_delay_over_told" } else { "sg_delay_over" };
                self.pre.push(format!("if (!{over}(&{delay})) return false;"));
                match told {
                    true => {
                        let ctype = self.ctype(&expr.ty, expr.span)?;
                        result(self, format!("(sg_delay_state(&{delay}) == SG_CANCELLED ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})"))
                    }
                    false => result(self, String::new()),
                }
            }
            ExprKind::Method { args, callee: Callee::IoAsync(call), .. } => {
                let fname = self.io_whole(*call, &expr.ty, inner.span)?;
                let params = self.sigs[fname].clone();
                let value = self.await_io(fname, &params, None, args, head, expr)?;
                result(self, value)
            }
            ExprKind::Method { args, callee: Callee::SystemAsync(call), .. } | ExprKind::Call { args, callee: Callee::SystemAsync(call), .. } => {
                let fname = self.system_glue(*call, &expr.ty, inner.span)?;
                let params = self.sigs[fname].clone();
                let value = self.await_io(fname, &params, None, args, head, expr)?;
                result(self, value)
            }
            ExprKind::Method { recv, args, callee: Callee::NetAsync(call), .. } => {
                let value = self.await_net(*call, recv, args, expr)?;
                result(self, value)
            }
            // `await sender.sendAsync(item)`, `await channel.receiveAsync()`: the wait lies in the
            // frame, with the item, and is looked at each time the task is woken.
            ExprKind::Method { recv, args, callee: Callee::ChanAsync(call, told), .. } => {
                let chan = format!("(*{})", self.list_address(recv)?);
                let (Ty::Channel(item) | Ty::Sender(item)) = chan_end(&recv.ty) else { unreachable!("the checker calls these on an end of a channel") };
                let held = self.ctype(&item, inner.span)?;
                let (wait, slot) = (self.temp(), self.temp());
                let sends = *call == ChanCall::Send;
                let token = match told {
                    true => format!("(*{})", self.value(&args[usize::from(sends)])?),
                    false => "NULL".to_string(),
                };
                match sends {
                    true => {
                        let value = self.value_as(&args[0], &item)?;
                        let loc = self.loc(inner.span);
                        self.pre.push(format!("{held} {slot} = {value}; sg_chan_wait {wait}; sg_chan_start(&{wait}, {chan}, true, &{slot}, {told}, {token}, {loc});"));
                    }
                    false => {
                        let loc = self.loc(inner.span);
                        self.pre.push(format!("{held} {slot}; sg_chan_wait {wait}; sg_chan_start(&{wait}, {chan}, false, &{slot}, {told}, {token}, {loc});"));
                    }
                }
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_chan_ready(&{wait})) return false;"));
                let gives = self.chan_gives(*call, *told, &item, &format!("({wait}.state == SG_CANCELLED ? -1 : {wait}.gave)"), &slot, inner.span)?;
                result(self, gives)
            }
            ExprKind::Method { recv, args, callee: Callee::StreamAsync(call), .. } if !matches!(call, StreamCall::ReadLine | StreamCall::ReadLineBytes | StreamCall::ReadText | StreamCall::ReadBytes | StreamCall::ReadSome | StreamCall::Fill) => {
                let value = self.await_writer(*call, recv, args, expr)?;
                result(self, value)
            }
            // The reader of a connection fills its block as `receiveAsync` receives (`SG_FILL`).
            ExprKind::Method { recv, args, callee: Callee::StreamAsync(StreamCall::Fill), .. } if *recv.ty.strip_borrow() == Ty::Reader(true) => {
                let value = self.await_fill(recv, args, expr)?;
                result(self, value)
            }
            ExprKind::Method { recv, args, callee: Callee::StreamAsync(call), .. } => {
                let (fname, params) = self.stream_glue(*call, &expr.ty, true, inner.span)?;
                let before = self.mark();
                let reader = self.list_address(recv)?;
                let receiver = self.part(recv, &params[0], reader, before);
                let value = self.await_io(fname, &params, Some(receiver), args, head, expr)?;
                result(self, value)
            }
            // `await group.whenRoom()`, `await group.whenAll()`: the wait lies in the frame, and is
            // looked at each time the task is woken; `whenAll` takes the group, and frees it after.
            ExprKind::Method { recv, args, callee: Callee::Group(call, told), .. } => {
                let all = *call == GroupCall::WhenAll;
                let (value, wait) = (self.group_of(recv, all)?, self.temp());
                let token = match told {
                    true => format!("(*{})", self.value(&args[0])?),
                    false => "NULL".to_string(),
                };
                let loc = self.loc(inner.span);
                self.pre.push(format!("sg_tgroup* {wait}g = {value}; sg_tgroup_wait {wait}; sg_tgroup_start(&{wait}, {wait}g, {all}, {told}, {token}, {loc});"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (!sg_tgroup_ready(&{wait})) return false;"));
                if all {
                    self.pre.push(format!("sg_tgroup_free({wait}g);"));
                }
                match told {
                    true => {
                        let ctype = self.ctype(&expr.ty, expr.span)?;
                        result(self, format!("({wait}.state == SG_CANCELLED ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})"))
                    }
                    false => result(self, String::new()),
                }
            }
            // `await Task.whenAll(tasks)`: the list is taken, and what its tasks gave is taken
            // once the group says all have ended.
            ExprKind::Method { args, callee: Callee::WhenAll, .. } => {
                let name = mangle(&args[0].ty).expect("a list has a C name");
                let value = self.first(&args[0], head)?;
                let (ctype, list) = (self.ctype(&args[0].ty, args[0].span)?, self.temp());
                self.pre.push(format!("{ctype} {list} = {value};"));
                self.resume_point(expr.span);
                // A task let go lets the tasks it waits for go (1691).
                self.pre.push(format!("if (sg_job_cut()) {{ sg_cut_tasks((void* const*){list}.ptr, {list}.len); }}"));
                let loc = self.loc(inner.span);
                self.pre.push(format!("if (!sg_group_all({list}.group, {list}.len, {loc})) return false;"));
                result(self, format!("sg_all_{name}(&{list})"))
            }
            // `await Task.whenAny(ref tasks)`: the first task the group says has ended is taken
            // out of the list.
            ExprKind::Method { args, callee: Callee::WhenAny, .. } => {
                let name = mangle(args[0].ty.strip_borrow()).expect("a list has a C name");
                let value = self.first(&args[0], head)?;
                let (ctype, list, task, loc) = (self.ctype(&args[0].ty, args[0].span)?, self.temp(), self.temp(), self.loc(inner.span));
                self.pre.push(format!("{ctype} {list} = {value}; if ({list}->len == 0) sg_when_any_empty({loc}); sg_task* {task} = NULL;"));
                self.resume_point(expr.span);
                self.pre.push(format!("if (sg_job_cut()) {{ sg_cut_tasks((void* const*){list}->ptr, {list}->len); }}"));
                self.pre.push(format!("if (!({task} = sg_group_any({list}->group, {loc}))) return false;"));
                result(self, format!("sg_any_{name}({list}, {task})"))
            }
            _ => {
                let value = self.first(inner, head)?;
                let (ctype, task) = (self.ctype(&inner.ty, inner.span)?, self.temp());
                self.pre.push(format!("{ctype} {task} = {value};"));
                self.resume_point(expr.span);
                let loc = self.loc(expr.span);
                self.pre.push(format!("if (!sg_ready(&{task}->head, {loc})) return false;"));
                result(self, format!("sg_wait_{}({task}, NULL)", mangle(&inner.ty).expect("a task has a C name")))
            }
        }
    }

    /// The calls of the network in code that is not async: a function of the glue for each
    /// that can fail, which waits for the socket with `poll` (see `NET_RUNTIME`).
    fn net(&mut self, call: NetCall, recv: &'a Expr, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        let span = expr.span;
        self.io_error(span)?;
        self.made.insert("net".to_string());
        if call == NetCall::Port {
            return Ok(format!("sg_net_port({})", self.list_address(recv)?));
        }
        // `conn.reader(limit)`: the reader points at the connection, which it borrows.
        if call == NetCall::Reader {
            let conn = self.list_address(recv)?;
            let (limit, loc) = match args.first() {
                Some(arg) => (self.value_as(arg, &Ty::Int(IntTy::Nint))?, self.loc(arg.span)),
                None => ("65536".to_string(), "NULL".to_string()),
            };
            return Ok(format!("sg_net_reader({conn}, {limit}, {loc})"));
        }
        let gives = self.ctype(&expr.ty, span)?;
        let failed = format!("if (code) return ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(code) }} }};");
        let bytes = |mode: fn(Box<Ty>) -> Ty| mode(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
        let text = Ty::Read(Box::new(Ty::Str));
        let (fname, params, body) = match call {
            NetCall::Bind => ("sg_net_bind_r", vec![text], format!("sg_listener l; int code = sg_net_bind(a0, &l); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ l }} }};")),
            NetCall::Connect => ("sg_net_connect_r", vec![text], format!("sg_socket c; int code = sg_net_connect(a0, &c); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ c }} }};")),
            NetCall::Accept if recv.ty.strip_borrow() == &Ty::Listener(Net::Unix) => (
                "sg_net_unix_accept_r",
                vec![Ty::Read(Box::new(Ty::Listener(Net::Unix)))],
                format!("sg_socket c; int code = sg_net_accept(&a0->l, &c); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ c }} }};"),
            ),
            NetCall::Accept => ("sg_net_accept_r", vec![Ty::Read(Box::new(Ty::Listener(Net::Tcp)))], format!("sg_socket c; int code = sg_net_accept(a0, &c); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ c }} }};")),
            NetCall::UnixBind => (
                "sg_net_unix_bind_r",
                vec![text],
                format!("sg_unix_listener l; int code = sg_net_unix_bind(a0, &l); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ l }} }};"),
            ),
            NetCall::UnixConnect => (
                "sg_net_unix_connect_r",
                vec![text],
                format!("sg_socket c; int code = sg_net_unix_connect(a0, &c); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ c }} }};"),
            ),
            NetCall::Receive => (
                "sg_net_receive_r",
                vec![Ty::Ref(Box::new(Ty::Socket(Net::Tcp))), bytes(Ty::Ref)],
                format!("int64_t got = 0; int code = sg_net_recv(a0, a1.ptr, a1.len, &got, false); {failed} return ({gives}){{ .tag = 0, .u.v0 = {{ got }} }};"),
            ),
            NetCall::Send => (
                "sg_net_send_r",
                vec![Ty::Ref(Box::new(Ty::Socket(Net::Tcp))), bytes(Ty::Read)],
                format!("int code = sg_net_send(a0, a1.ptr, a1.len); {failed} return ({gives}){{ .tag = 0 }};"),
            ),
            NetCall::SendPieces => (
                "sg_net_sendv_r",
                vec![Ty::Ref(Box::new(Ty::Socket(Net::Tcp))), Ty::Read(Box::new(Ty::List(Box::new(bytes(Ty::Read)))))],
                format!("int code = sg_net_sendv(a0, (const sg_piece*)a1->ptr, a1->len); {failed} return ({gives}){{ .tag = 0 }};"),
            ),
            NetCall::Port | NetCall::Reader => unreachable!("given above"),
        };
        self.io_glue(fname, &params, &body, &gives, span)?;
        if matches!(call, NetCall::Bind | NetCall::Connect | NetCall::UnixBind | NetCall::UnixConnect) {
            return self.call(fname.to_string(), None, args, head, &expr.ty);
        }
        // The receiver is not one of the arguments the signature lists.
        self.sigs.insert(fname.to_string(), params[1..].to_vec());
        let before = self.mark();
        let receiver = self.list_address(recv)?;
        let receiver = self.part(recv, &params[0], receiver, before);
        self.call(fname.to_string(), Some(receiver), args, head, &expr.ty)
    }

    /// `await listener.acceptAsync()`, `await stream.receiveAsync(ref buffer)` and the other
    /// async calls of the network: a call in the frame (`sg_net_op`) that goes on while the
    /// socket is ready, and otherwise waits for it on the loop of the network, until it is done
    /// (see `NET_ASYNC_RUNTIME`). A token is looked at before the work, and a cancel ends a wait.
    /// `await reader.fillAsync(token)` on the reader of a connection: a call of the network in
    /// the frame's one room (`NET_OP`), so that a connection that is served holds nothing more
    /// for it than for `receiveAsync`.
    fn await_fill(&mut self, recv: &'a Expr, args: &'a [Expr], expr: &'a Expr) -> Res<String> {
        let span = expr.span;
        self.io_error(span)?;
        for part in ["net", "net async", "async io", "tasks"] {
            self.made.insert(part.to_string());
        }
        let gives = self.ctype(&expr.ty, span)?;
        let loc = self.loc(span);
        let op = NET_OP;
        let token = match args.first() {
            Some(arg) => format!("(*{})", self.value(arg)?),
            None => "NULL".to_string(),
        };
        let reader = self.list_address(recv)?;
        self.pre.push(format!("sg_net_op {op} = sg_net_fill_op({reader}, {token}, {loc}); sg_net_go(&{op});"));
        self.resume_point(span);
        self.pre.push(format!("if (!sg_net_more(&{op})) return false;"));
        let failed = format!("({gives}){{ .tag = 1, .u.v1 = {{ {op}.code == SG_CUT ? sg_io_cancelled() : sg_io_error({op}.code) }} }}");
        Ok(format!("({op}.code ? {failed} : ({gives}){{ .tag = 0, .u.v0 = {{ {op}.done != 0 }} }})"))
    }

    fn await_net(&mut self, call: NetCall, recv: &'a Expr, args: &'a [Expr], expr: &'a Expr) -> Res<String> {
        let span = expr.span;
        self.io_error(span)?;
        for part in ["net", "net async", "async io", "tasks"] {
            self.made.insert(part.to_string());
        }
        let gives = self.ctype(&expr.ty, span)?;
        let given = usize::from(matches!(call, NetCall::Receive | NetCall::Send | NetCall::SendPieces | NetCall::Connect | NetCall::UnixConnect));
        let (tmp, loc) = (self.temp(), self.loc(span));
        // Every call of the network in a frame is in one room, `NET_OP`: one waits at a time, and
        // what it gives is taken out at once (`result`), before the next can start.
        let op = NET_OP;
        let token = match args.get(given) {
            Some(arg) => format!("(*{})", self.value(arg)?),
            None => "NULL".to_string(),
        };
        let made = match call {
            NetCall::Accept if recv.ty.strip_borrow() == &Ty::Listener(Net::Unix) => format!("sg_net_accept_op(&({})->l, {token}, {loc})", self.list_address(recv)?),
            NetCall::Accept => format!("sg_net_accept_op({}, {token}, {loc})", self.list_address(recv)?),
            NetCall::Receive | NetCall::Send => {
                let stream = self.list_address(recv)?;
                let buffer = self.value(&args[0])?;
                let slice = self.ctype(&args[0].ty, args[0].span)?;
                self.pre.push(format!("{slice} {tmp}b = {buffer};"));
                match call {
                    NetCall::Receive => format!("sg_net_receive_op({stream}, {tmp}b.ptr, {tmp}b.len, {token}, {loc})"),
                    _ => format!("sg_net_send_op({stream}, {tmp}b.ptr, {tmp}b.len, {token}, {loc})"),
                }
            }
            NetCall::Connect => format!("sg_net_connect_op({}, {token}, {loc})", self.value(&args[0])?),
            NetCall::UnixConnect => format!("sg_net_unix_connect_op({}, {token}, {loc})", self.value(&args[0])?),
            // The list stays where it is while the task waits: the call borrows it.
            NetCall::SendPieces => {
                let stream = self.list_address(recv)?;
                let list = self.value(&args[0])?;
                format!("sg_net_sendv_op({stream}, (const sg_piece*)({list})->ptr, ({list})->len, {token}, {loc})")
            }
            NetCall::Bind | NetCall::UnixBind | NetCall::Port | NetCall::Reader => unreachable!("not async"),
        };
        self.pre.push(format!("sg_net_op {op} = {made}; sg_net_go(&{op});"));
        self.resume_point(span);
        self.pre.push(format!("if (!sg_net_more(&{op})) return false;"));
        let failed = format!("({gives}){{ .tag = 1, .u.v1 = {{ {op}.code == SG_CUT ? sg_io_cancelled() : sg_io_error({op}.code) }} }}");
        let ok = match call {
            NetCall::Accept | NetCall::Connect | NetCall::UnixConnect => format!("({gives}){{ .tag = 0, .u.v0 = {{ (sg_socket){{ {op}.out, true }} }} }}"),
            NetCall::Receive => format!("({gives}){{ .tag = 0, .u.v0 = {{ {op}.done }} }}"),
            _ => format!("({gives}){{ .tag = 0 }}"),
        };
        Ok(format!("({op}.code ? {failed} : {ok})"))
    }

    /// `await writer.writeLineAsync(x)` and the other async methods of a writer. What the block
    /// can take is written into it in place, as the method without `Async` does; when it holds
    /// 64 KB, or for `flushAsync` when it holds anything, it is written out on a thread of input
    /// and output while the task waits (`sg_io_writer`), and so are the bytes of a
    /// `writeBytesAsync` of 64 KB or more. `closeAsync` always goes to a thread, with the writer.
    /// A standard stream is written in place, as `print` writes. A cancelled token gives the
    /// error and writes nothing; what was put into the block for the call is taken back.
    fn await_writer(&mut self, call: StreamCall, recv: &'a Expr, args: &'a [Expr], expr: &'a Expr) -> Res<String> {
        let span = expr.span;
        self.io_error(span)?;
        self.made.insert("async io".to_string());
        let gives = self.ctype(&expr.ty, span)?;
        let (w, c, loc) = (self.temp(), self.temp(), self.loc(span));
        // A task let go by an exit with an error is cancelled as a cancelled token is (1692).
        let token = |this: &mut Self, at: usize| -> Res<Option<String>> {
            match args.get(at) {
                Some(arg) => Ok(Some(format!("(sg_cancelled(*({})) || sg_job_cut())", this.value(arg)?))),
                None => Ok(Some("sg_job_cut()".to_string())),
            }
        };
        let big = match call {
            StreamCall::Close => {
                let value = match recv.is_place() {
                    true => {
                        let place = self.lvalue(recv)?;
                        self.move_of(&Ty::Writer, &place)
                    }
                    false => self.value(recv)?,
                };
                self.pre.push(format!("sg_io_writer {w}i = sg_io_writer_close({value}); sg_io_start(&{w}i.io, sg_io_run_writer, {loc});"));
                self.resume_point(span);
                self.pre.push(format!("if (!sg_io_done(&{w}i.io)) {{ return false; }} int {c} = {w}i.r;"));
                return Ok(self.writer_result(&c, &gives));
            }
            StreamCall::Write | StreamCall::WriteLine => {
                let out = self.list_address(recv)?;
                self.pre.push(format!(
                    "sg_writer* {w} = {out}; sg_string {w}b = SG_LIT(\"\", 0); sg_string* {w}p = SG_THREADS && {w}->std ? &{w}b : &{w}->buf; int64_t {w}n = {w}p->len;"
                ));
                let written = self.write_into(&format!("{w}p"), &args[0])?;
                let end = if call == StreamCall::WriteLine { format!(" sg_put({w}p, \"\\n\", 1);") } else { String::new() };
                self.pre.push(format!("{written};{end}"));
                let put = format!("{w}p == &{w}->buf ? sg_writer_wrote_n({w}) : sg_std_put({w}, {w}p)");
                match token(self, 1)? {
                    Some(cancelled) => self.pre.push(format!(
                        "int {c} = 0; if ({cancelled}) {{ {w}p->len = {w}n; if ({w}p == &{w}b) sg_drop_string(&{w}b); {c} = -2; }} else {c} = {put};"
                    )),
                    None => self.pre.push(format!("int {c} = {put};")),
                }
                "NULL, 0".to_string()
            }
            StreamCall::WriteBytes => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                let bytes = self.value(&args[0])?;
                let slice = self.ctype(&args[0].ty, args[0].span)?;
                self.pre.push(format!("{slice} {w}s = {bytes}; bool {w}g = false;"));
                let put = format!("sg_writer_bytes_n({w}, {w}s.ptr, {w}s.len, &{w}g)");
                match token(self, 1)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : {put};")),
                    None => self.pre.push(format!("int {c} = {put};")),
                }
                format!("{w}g ? {w}s.ptr : NULL, {w}g ? {w}s.len : 0")
            }
            // Pieces the block has room for are copied in place; others go out on a thread with it.
            StreamCall::WritePieces => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                let list = self.value(&args[0])?;
                self.pre.push(format!("const sg_wpiece* {w}p = (const sg_wpiece*)({list})->ptr; int64_t {w}k = ({list})->len;"));
                let put = format!("sg_writer_pieces_n({w}, {w}p, {w}k)");
                match token(self, 1)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : {put};")),
                    None => self.pre.push(format!("int {c} = {put};")),
                }
                let awaits = self.awaits.as_mut().expect("`await` is only in async functions");
                awaits.push(span);
                let mark = awaits.len() - 1;
                self.pre.push(format!(
                    "if ({c} == -1) {{ sg_io_writer {w}i = sg_io_writer_pieces({w}, {w}p, {w}k); sg_io_start(&{w}i.io, sg_io_run_writer, {loc}); \
                     SG_RESUME({mark}); if (!sg_io_done(&{w}i.io)) {{ return false; }} {c} = {w}i.r; }}"
                ));
                return Ok(self.writer_result(&c, &gives));
            }
            StreamCall::Flush => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                match token(self, 0)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : sg_writer_flush_n({w});")),
                    None => self.pre.push(format!("int {c} = sg_writer_flush_n({w});")),
                }
                "NULL, 0".to_string()
            }
            // The block and the call of the system both go to a thread: a sync may take long.
            StreamCall::SyncData | StreamCall::Sync | StreamCall::SetLength => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                let (then, length, start) = match call {
                    StreamCall::SetLength => {
                        let length = self.value(&args[0])?;
                        self.pre.push(format!("int64_t {w}l = {length};"));
                        (3, format!("{w}l"), format!("sg_writer_set_length_n({w}, {w}l)"))
                    }
                    _ => {
                        let data = call == StreamCall::SyncData;
                        (if data { 1 } else { 2 }, "0".to_string(), format!("sg_writer_sync_n({w}, {data})"))
                    }
                };
                let given = usize::from(call == StreamCall::SetLength);
                match token(self, given)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : {start};")),
                    None => self.pre.push(format!("int {c} = {start};")),
                }
                let awaits = self.awaits.as_mut().expect("`await` is only in async functions");
                awaits.push(span);
                let mark = awaits.len() - 1;
                self.pre.push(format!(
                    "if ({c} == -1) {{ sg_io_writer {w}i = sg_io_writer_then({w}, {then}, {length}); sg_io_start(&{w}i.io, sg_io_run_writer, {loc}); \
                     SG_RESUME({mark}); if (!sg_io_done(&{w}i.io)) {{ return false; }} {c} = {w}i.r; }}"
                ));
                return Ok(self.writer_result(&c, &gives));
            }
            // `unlockAsync` (1985): in place when the block is empty, else on a thread with it.
            StreamCall::Unlock => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                match token(self, 0)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : sg_writer_unlock_n({w});")),
                    None => self.pre.push(format!("int {c} = sg_writer_unlock_n({w});")),
                }
                let awaits = self.awaits.as_mut().expect("`await` is only in async functions");
                awaits.push(span);
                let mark = awaits.len() - 1;
                self.pre.push(format!(
                    "if ({c} == -1) {{ sg_io_writer {w}i = sg_io_writer_then({w}, 4, 0); sg_io_start(&{w}i.io, sg_io_run_writer, {loc}); \
                     SG_RESUME({mark}); if (!sg_io_done(&{w}i.io)) {{ return false; }} {c} = {w}i.r; }}"
                ));
                return Ok(self.writer_result(&c, &gives));
            }
            StreamCall::ReadLine | StreamCall::ReadLineBytes | StreamCall::ReadText | StreamCall::ReadBytes | StreamCall::ReadSome | StreamCall::Lines | StreamCall::Fill => unreachable!("a reader is read by `await_io`"),
            StreamCall::Buffered
            | StreamCall::Consume
            | StreamCall::IsTerminal
            | StreamCall::Position
            | StreamCall::OpenReader
            | StreamCall::Lock
            | StreamCall::LockShared
            | StreamCall::TryLock
            | StreamCall::TryLockShared => {
                unreachable!("the checker gives these no async form, or does them in the language's own module")
            }
            // What the writer holds goes out as `flushAsync` writes it; the seek itself is quick.
            StreamCall::Seek => {
                let out = self.list_address(recv)?;
                self.pre.push(format!("sg_writer* {w} = {out};"));
                let from_ty = self.ctype(&args[0].ty, args[0].span)?;
                let from = self.value(&args[0])?;
                self.pre.push(format!("{from_ty} {w}f = {from};"));
                match token(self, 1)? {
                    Some(cancelled) => self.pre.push(format!("int {c} = {cancelled} ? -2 : sg_writer_flush_n({w});")),
                    None => self.pre.push(format!("int {c} = sg_writer_flush_n({w});")),
                }
                "NULL, 0".to_string()
            }
        };
        let awaits = self.awaits.as_mut().expect("`await` is only in async functions");
        awaits.push(span);
        let mark = awaits.len() - 1;
        self.pre.push(format!(
            "if ({c} == -1) {{ sg_io_writer {w}i = sg_io_writer_out({w}, {big}); sg_io_start(&{w}i.io, sg_io_run_writer, {loc}); \
             SG_RESUME({mark}); if (!sg_io_done(&{w}i.io)) {{ return false; }} {c} = {w}i.r; }}"
        ));
        if call == StreamCall::Seek {
            self.pre.push(format!(
                "int64_t {w}a = 0; if ({c} == 0) {c} = sg_writer_seek({w}, (int){w}f.tag, {w}f.tag == 0 ? {w}f.u.v0.m_offset : {w}f.tag == 1 ? {w}f.u.v1.m_offset : {w}f.u.v2.m_offset, &{w}a);"
            ));
            return Ok(format!(
                "({c} == 0 ? ({gives}){{ .tag = 0, .u.v0 = {{ {w}a }} }} : ({gives}){{ .tag = 1, .u.v1 = {{ {c} == -2 ? sg_io_cancelled() : sg_io_error({c}) }} }})"
            ));
        }
        Ok(self.writer_result(&c, &gives))
    }

    /// What an async method of a writer gives, from its code: 0, -2 for a cancelled token, or
    /// the error of the system.
    fn writer_result(&self, code: &str, gives: &str) -> String {
        format!("({code} == 0 ? ({gives}){{ .tag = 0 }} : ({gives}){{ .tag = 1, .u.v1 = {{ {code} == -2 ? sg_io_cancelled() : sg_io_error({code}) }} }})")
    }

    /// `await File.readTextAsync(path)`, `await Stdin.readLineAsync(ref line, read token)`: the
    /// function of the glue `fname`, which takes `params`, is done on a thread of input and
    /// output (`ASYNC_IO_RUNTIME`) while the task waits. Its arguments, and the room for what it
    /// gives, are a block in the frame (`sg_io_F`), written by a function that takes them as the
    /// call would (`sg_io_of_F`, `_t` with a token, which it looks at then). A cancelled token
    /// gives the error at once, and a read of a reader its block can answer is done in place
    /// (`reader`: the reader). What it gave is the value. A panic of a reader's read points
    /// at the call of its method, inside the `await`.
    fn await_io(&mut self, fname: &str, params: &[Ty], reader: Option<Part>, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        self.made.insert("async io".to_string());
        let span = expr.span;
        // `fillAsync` keeps where the bytes of the block ended when it began (`a1`), which
        // the program does not give.
        let hidden = usize::from(fname == "sg_reader_fill_r");
        let told = args.len() + usize::from(reader.is_some()) + hidden > params.len();
        let setter = format!("sg_io_of_{fname}{}", if told { "_t" } else { "" });
        if self.made.insert(format!("sg_io_{fname}")) {
            let gives = self.ctype(&expr.ty, span)?;
            let (mut fields, mut takes, mut sets, mut gets) = (String::new(), Vec::new(), String::new(), Vec::new());
            for (index, param) in params.iter().enumerate() {
                let ctype = self.ctype(param, span)?;
                let _ = write!(fields, " {ctype} a{index};");
                gets.push(format!("x->a{index}"));
                if hidden == 1 && index == 1 {
                    let _ = write!(sets, " .a1 = a0->done + (a0->len - a0->at),");
                    continue;
                }
                takes.push(format!("{ctype} a{index}"));
                let _ = write!(sets, " .a{index} = a{index},");
            }
            let _ = writeln!(self.late_types, "typedef struct {{ sg_io io;{fields} bool cancelled; sg_cancel* tk; int mode; sg_wait w; {gives} r; }} sg_io_{fname};");
            let gets = gets.join(", ");
            let takes = takes.join(", ");
            let token = self.ctype(&Ty::Read(Box::new(Ty::Token)), span)?;
            let comma = if takes.is_empty() { "" } else { ", " };
            let _ = writeln!(
                self.glue,
                "static void sg_io_run_{fname}(sg_io* io) {{ sg_io_{fname}* x = (sg_io_{fname}*)io; x->r = {fname}({gets}); }}\n\
                 static inline sg_io_{fname} sg_io_of_{fname}({}) {{ return (sg_io_{fname}){{{sets} .cancelled = sg_job_cut(), .tk = NULL }}; }}\n\
                 static inline sg_io_{fname} sg_io_of_{fname}_t({takes}{comma}{token} tk) {{ return (sg_io_{fname}){{{sets} .cancelled = sg_cancelled(*tk) || sg_job_cut(), .tk = *tk }}; }}",
                if takes.is_empty() { "void" } else { &takes }
            );
            // A read its block can answer is done in place; the input that can make the program
            // wait has a thread fill its block while the task waits, which a cancel ends
            // (`sg_in_wait`); anything else is read on a thread.
            let cancelled = format!("x->r = ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_cancelled() }} }}; x->io.done = 1; return;");
            // The reader of a connection receives into its block, waiting on the loop of the
            // network while nothing comes (`sg_reader_net`), until the block can answer.
            let need = match fname {
                "sg_reader_line_r" | "sg_reader_line_bytes_r" => "SG_NEED_LINE, 0",
                "sg_reader_text_r" => "SG_NEED_TEXT, 0",
                "sg_reader_bytes_r" => "SG_NEED_BYTES, x->a1.len",
                "sg_reader_fill_r" => "SG_NEED_MORE, x->a1",
                _ => "SG_NEED_SOME, x->a1.len",
            };
            let net = match &reader {
                Some(_) => format!(
                    "\n#if SG_NET\n if (x->a0->sock) for (;;) {{ if ({fname}_n({gets}, &x->r)) {{ x->io.done = 1; return; }} \
                     int code = 0; int st = sg_reader_net(x->a0, {need}, &x->w, x->tk, loc, &code); \
                     if (st == SG_WAITING) {{ x->mode = 2; return; }} if (st == SG_CANCELLED) {{ {cancelled} }} \
                     if (code) {{ x->r = ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(code) }} }}; x->io.done = 1; return; }} }}\n#endif\n"
                ),
                None => String::new(),
            };
            // The pipe of another program on Windows: a thread fills the block while the task
            // waits, and a cancel ends the wait and the call (`sg_lap_wait`).
            let lapped = match &reader {
                Some(_) => format!(
                    "\n#if defined(_WIN32)\n if (SG_LAPPED(x->a0->fd)) for (;;) {{ int code = sg_lap_settle(x->a0); \
                     if (code) {{ x->r = ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_error(code) }} }}; x->io.done = 1; return; }} \
                     if ({fname}_n({gets}, &x->r)) {{ x->io.done = 1; return; }} \
                     int st = sg_lap_wait(x->a0, &x->w, x->tk, loc); \
                     if (st == SG_WAITING) {{ x->mode = 1; return; }} if (st == SG_CANCELLED) {{ {cancelled} }} if (st != SG_OVER) break; }}\n#endif\n"
                ),
                None => String::new(),
            };
            // A read of the input looks whether another task holds it (1746), each time it goes on.
            let hold = match &reader {
                Some(_) => format!("SG_IN_HOLD(x->a0, {}, loc); ", hidden == 1),
                None => String::new(),
            };
            let now = match &reader {
                Some(_) => format!(
                    " for (;;) {{ if (!sg_reader_try(x->a0)) break; if ({fname}_n({gets}, &x->r)) {{ SG_IN_GIVE(x->a0); x->io.done = 1; return; }} \
                     int st = x->a0 == &sg_stdin && sg_in_waits() ? sg_in_wait(&x->w, x->tk, loc) : -1; SG_IN_GIVE(x->a0); \
                     if (st == SG_WAITING) {{ x->mode = 1; return; }} if (st == SG_CANCELLED) {{ {cancelled} }} if (st != SG_OVER) break; }}"
                ),
                None => String::new(),
            };
            // On Linux the stat, the open and the read of a file are first tried on the task's own
            // thread in the forms the kernel keeps from waiting, and go to a thread of input and
            // output only when it would wait (1872; `sg_nowait` in `IO_RUNTIME`). Not the input,
            // which a thread of its own may be filling, nor a connection, read on the loop.
            // What the try gave is let go of before the thread gives its own: an error that would
            // have waited names the path it was given (2443).
            let dropped = if self.droppable(&expr.ty) { self.drop_of(&expr.ty, "x->r") } else { String::new() };
            let tried = match (fname, &reader) {
                ("sg_system_status" | "sg_file_open" | "sg_file_open_regular" | "sg_system_root_status" | "sg_system_root_reader", _) => format!(
                    "\n#if defined(__linux__)\n {{ sg_nowait = true; sg_would_wait = false; x->r = {fname}({gets}); sg_nowait = false; \
                     if (!sg_would_wait) {{ x->io.done = 1; return; }} {dropped} }}\n#endif\n"
                ),
                ("sg_reader_some_r", Some(_)) => format!(
                    "\n#if defined(__linux__)\n if (x->a0 != &sg_stdin\n#if SG_NET\n && !x->a0->sock\n#endif\n) \
                     {{ sg_nowait = true; sg_would_wait = false; x->r = {fname}({gets}); sg_nowait = false; \
                     if (!sg_would_wait) {{ x->io.done = 1; return; }} {dropped} }}\n#endif\n"
                ),
                _ => String::new(),
            };
            let _ = writeln!(
                self.glue,
                "static void sg_io_go_{fname}(sg_io_{fname}* x, const char* loc) {{ x->mode = 0; {hold}\
                 if (x->cancelled) {{ {cancelled} }}{net}{lapped}{now}{tried} \
                 sg_io_start(&x->io, sg_io_run_{fname}, loc); }}\n\
                 static bool sg_io_ready_{fname}(sg_io_{fname}* x, const char* loc) {{ if (x->mode == 0) return sg_io_done(&x->io); \
                 if (!sg_wait_settled(&x->w)) return false; \
                 if (sg_wait_state(&x->w) == SG_CANCELLED) {{ x->mode = 0; x->r = ({gives}){{ .tag = 1, .u.v1 = {{ sg_io_cancelled() }} }}; x->io.done = 1; return true; }} \
                 x->cancelled = sg_cancelled(x->tk) || sg_job_cut(); sg_io_go_{fname}(x, loc); return x->mode == 0 && sg_io_done(&x->io); }}"
            );
        }
        let skip = usize::from(reader.is_some());
        let mut takes = params[skip..params.len() - hidden].to_vec();
        if told {
            takes.push(Ty::Read(Box::new(Ty::Token)));
        }
        self.sigs.insert(setter.clone(), takes);
        let at = match (&reader, &expr.kind) {
            (Some(_), ExprKind::Await(inner)) => inner.span,
            _ => span,
        };
        let value = self.call(setter, reader, args, head, &Ty::Void)?;
        let (io, loc) = (self.temp(), self.loc(at));
        self.pre.push(format!("sg_io_{fname} {io} = {value};"));
        self.pre.push(format!("sg_io_go_{fname}(&{io}, {loc});"));
        self.resume_point(span);
        self.pre.push(format!("if (!sg_io_ready_{fname}(&{io}, {loc})) return false;"));
        Ok(format!("{io}.r"))
    }

    /// The function that starts a task through a function of this type, written once: it
    /// puts the function and its arguments into a block that starts with the task, and starts
    /// the thread, which calls the function with them and puts what it returns in the task.
    fn task_starter(&mut self, func: &Ty, span: Span) -> Res<String> {
        let Ty::Func(params, ret) = func else { unreachable!("a task starts a function") };
        let name = mangle(func).expect("a function type has a C name");
        let starter = format!("sg_start_{name}");
        if !self.made.insert(starter.clone()) {
            return Ok(starter);
        }
        let task_ty = Ty::Task(ret.clone());
        let task = self.ctype(&task_ty, span)?;
        let task = task.trim_end_matches('*').to_string();
        let fctype = self.ctype(func, span)?;
        let mut fields = String::new();
        let (mut takes, mut puts, mut gives) = (Vec::new(), String::new(), Vec::new());
        for (position, param) in params.iter().enumerate() {
            let ctype = self.ctype(param, span)?;
            let _ = write!(fields, " {ctype} a{position};");
            takes.push(format!(", {ctype} a{position}"));
            let _ = write!(puts, " r->a{position} = a{position};");
            gives.push(format!("r->a{position}"));
        }
        let run = format!("sg_run_{name}");
        let _ = writeln!(self.late_types, "typedef struct {{ {task} base; {fctype} f;{fields} }} {run};");
        let called = format!("r->f({})", gives.join(", "));
        let body = if **ret == Ty::Void { format!("{called};") } else { format!("r->base.result = {called};") };
        let takes = takes.concat();
        let _ = writeln!(self.glue_protos, "static {task}* {starter}(const sg_site* site, {fctype} f{takes});");
        let _ = writeln!(self.glue, "static void sg_go_{name}(sg_task* task) {{ {run}* r = ({run}*)task; {body} }}");
        let grouped = if self.unwinds { ", site->grouped" } else { "" };
        let _ = writeln!(
            self.glue,
            "static {task}* {starter}(const sg_site* site, {fctype} f{takes}) {{\n    {run}* r = sg_alloc(sizeof *r, _Alignof({run}));\n    if (!r) abort();\n    r->base.head.aligned = _Alignof({run}) > 16;\n    r->f = f;{puts}\n    \
             sg_task_start(&r->base.head, sg_go_{name}, site->name ? site->name : sg_func_name((void (*)(void))f), site->at{grouped});\n    return &r->base;\n}}"
        );
        Ok(starter)
    }

    /// `exit(code)`: what was printed goes out and the program ends. In a test it fails the
    /// test instead, as the interpreter does (`sg_exit` looks at `sg_in_tests`).
    fn exit(&mut self, expr: &'a Expr) -> Res<String> {
        let ExprKind::Call { args, .. } = &expr.kind else { unreachable!("`exit` is a call") };
        let code = self.value_as(&args[0], &Ty::Int(IntTy::Byte))?;
        Ok(format!("sg_exit({code}, {})", self.loc(expr.span)))
    }

    /// `printError(x)`: as `print`, to the standard error; what was printed before goes out first.
    fn print_error(&mut self, arg: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        self.head = !matches!(arg.kind, ExprKind::Interp(_));
        let formatted = self.format(arg);
        self.head = false;
        let (mut format, values) = formatted?;
        format.push('\n');
        self.flush_pre(pad, out);
        let _ = writeln!(out, "{pad}sg_out_flush(); sg_eprint({}{values});", c_string(&format));
        self.flush_post(pad, out);
        Ok(())
    }

    fn print(&mut self, arg: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        // One value is the whole line: it can be `try ...`.
        self.head = !matches!(arg.kind, ExprKind::Interp(_));
        let formatted = self.format_values(arg);
        self.head = false;
        let (mut format, values) = formatted?;
        format.push('\n');
        self.flush_pre(pad, out);
        match steps(&format, &values) {
            // A line without widths is written piece by piece into the block of the output
            // (choices 1544, 1545). Its values are computed first, from left to right, before
            // the lock is taken: one that panics leaves no part of the line written.
            Some(steps) => {
                let mut line = String::new();
                let mut calls = String::new();
                for step in steps {
                    match step {
                        Step::Bytes(text) => {
                            let _ = write!(calls, " sg_out_put({}, {});", c_string(&text), text.len());
                        }
                        Step::Text(len, ptr) => {
                            let temp = self.temp();
                            let _ = write!(line, " int64_t {temp}n = {len}; const char* {temp} = {ptr};");
                            let _ = write!(calls, " sg_out_put({temp}, {temp}n);");
                        }
                        Step::Word(word) => {
                            let temp = self.temp();
                            let _ = write!(line, " const char* {temp} = {word};");
                            let _ = write!(calls, " sg_out_str({temp});");
                        }
                        Step::Int(value, least) => {
                            let temp = self.temp();
                            let _ = write!(line, " long long {temp} = {value};");
                            let _ = write!(calls, " sg_out_int({temp}, {least});");
                        }
                        Step::Uint(value, least) => {
                            let temp = self.temp();
                            let _ = write!(line, " unsigned long long {temp} = {value};");
                            let _ = write!(calls, " sg_out_uint({temp}, {least});");
                        }
                        Step::Hex(value, least, upper) => {
                            let temp = self.temp();
                            let _ = write!(line, " unsigned long long {temp} = {value}; char {temp}d[20];");
                            let _ = write!(calls, " sg_out_put({temp}d, sg_hex_digits({temp}d, {temp}, {least}, {upper}));");
                        }
                    }
                }
                let _ = writeln!(out, "{pad}{{{line} sg_out_begin();{calls} sg_out_said(); }}");
            }
            None => {
                let values: String = values.iter().map(|value| format!(", {value}")).collect();
                let _ = writeln!(out, "{pad}sg_print({}{values});", c_string(&format));
            }
        }
        self.flush_post(pad, out);
        Ok(())
    }

    /// `assert(cond)`: on failure the text of the condition and, for a comparison, both sides.
    fn assert(&mut self, call: &'a Expr, cond: &'a Expr, pad: &str, out: &mut String) -> Res<()> {
        // The text of the condition is the file's: written as a mistake's line is (`plain`).
        let text = c_string(&crate::plain::message(self.text(cond.span)));
        let loc = self.loc(call.span);
        if let ExprKind::Binary(op, left, right) = &cond.kind {
            // A `T?` on a side (choice 2131): both are lent as a `read T?`, and on failure each
            // is written as its value or `null`.
            let held = [left, right].iter().find_map(|side| match side.ty.strip_borrow() {
                Ty::Nullable(inner) => Some(inner.strip_borrow().clone()),
                _ => None,
            });
            if let (Some(held), BinOp::Eq | BinOp::Ne) = (held, op) {
                let option = Ty::Nullable(Box::new(held));
                let lent = Ty::Read(Box::new(option.clone()));
                let (l, r, ctype) = (self.temp(), self.temp(), self.ctype(&lent, cond.span)?);
                let (left, right) = (self.lent_option_side(left, &option)?, self.lent_option_side(right, &option)?);
                let same = self.same_at(&lent, &l, &r, cond.span)?;
                let not = if *op == BinOp::Ne { "!" } else { "" };
                let (show_l, show_r) = (self.show_at(&lent, &l, cond.span)?, self.show_at(&lent, &r, cond.span)?);
                self.flush_pre(pad, out);
                let _ = writeln!(
                    out,
                    "{pad}{{ {ctype} {l} = {left}; {ctype} {r} = {right}; if (!({not}({same}))) {{ sg_string {l}s = SG_LIT(\"\", 0), {r}s = SG_LIT(\"\", 0); \
                     {{ sg_string* out = &{l}s; {show_l} }} {{ sg_string* out = &{r}s; {show_r} }} sg_assert_fail_t({text}, sg_view(&{l}s), sg_view(&{r}s), {loc}); }} }}"
                );
                self.flush_post(pad, out);
                return Ok(());
            }
            // Two structs, enums or lists: on failure each is written as `print` would write it.
            let ty = left.ty.strip_borrow().clone();
            if op.is_comparison() && matches!(ty, Ty::Struct(_) | Ty::Enum(_) | Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Result(..) | Ty::Array(..) | Ty::Slice(_)) {
                let (l, r, ctype) = (self.temp(), self.temp(), self.ctype(&ty, left.span)?);
                // Each side is kept under a name before the next is computed, so a `try` can
                // leave from either (`assert(try load() == expected)`).
                let left = self.at_head(|emitter| emitter.pointer(left))?;
                let right = self.at_head(|emitter| emitter.pointer(right))?;
                let (test, shower) = (self.compared(*op, &ty, &l, &r, cond.span)?, self.shower(&ty, cond.span)?);
                self.flush_pre(pad, out);
                let _ = writeln!(
                    out,
                    "{pad}{{ {ctype} const* {l} = {left}; {ctype} const* {r} = {right}; if (!({test})) {{ sg_string {l}s = SG_LIT(\"\", 0), {r}s = SG_LIT(\"\", 0); \
                     {shower}(&{l}s, {l}); {shower}(&{r}s, {r}); sg_assert_fail_t({text}, sg_view(&{l}s), sg_view(&{r}s), {loc}); }} }}"
                );
                self.flush_post(pad, out);
                return Ok(());
            }
            let sides = match left.ty.strip_borrow() {
                Ty::Int(_) => Some(("sg_assert_fail_i", "__int128")),
                Ty::Float(FloatTy::Double) => Some(("sg_assert_fail_d", "double")),
                Ty::Float(FloatTy::Float) => Some(("sg_assert_fail_f", "double")),
                Ty::Bool => Some(("sg_assert_fail_b", "bool")),
                Ty::Char => Some(("sg_assert_fail_c", "uint32_t")),
                Ty::Str => Some(("sg_assert_fail_s", "")),
                _ => None,
            };
            if let (true, Some((fail, shown))) = (op.is_comparison(), sides) {
                let (l, r) = (self.temp(), self.temp());
                let line = if shown.is_empty() {
                    let left = self.at_head(|emitter| emitter.view(left))?;
                    let right = self.at_head(|emitter| emitter.view(right))?;
                    let test = match op {
                        BinOp::Eq => format!("sg_eq({l}, {r})"),
                        BinOp::Ne => format!("!sg_eq({l}, {r})"),
                        _ => format!("sg_cmp({l}, {r}) {} 0", op.symbol()),
                    };
                    format!("{{ sg_str {l} = {left}; sg_str {r} = {right}; if (!({test})) {fail}({text}, {l}, {r}, {loc}); }}")
                } else {
                    let ty = self.ctype(left.ty.strip_borrow(), left.span)?;
                    // Each side is a line of its own and a number or a `bool`, which owns
                    // nothing: a `try` can leave from either (`assert(try load() == 42)`).
                    let (left, right) = (self.first(left, true)?, self.first(right, true)?);
                    format!("{{ {ty} {l} = {left}; {ty} {r} = {right}; if (!({l} {} {r})) {fail}({text}, ({shown}){l}, ({shown}){r}, {loc}); }}", op.symbol())
                };
                self.flush_pre(pad, out);
                let _ = writeln!(out, "{pad}{line}");
                self.flush_post(pad, out);
                return Ok(());
            }
        }
        let cond = self.first(cond, true)?;
        self.flush_pre(pad, out);
        let _ = writeln!(out, "{pad}if (!({cond})) sg_assert_fail({text}, {loc});");
        self.flush_post(pad, out);
        Ok(())
    }

    // ---- expressions ----

    /// Whether a variable declared as a value and a flag is used here as the value alone: after
    /// `if x is not null` the checker gives `x` the type without the `?`.
    fn narrowed(&self, name: &str, used_as: &Ty) -> bool {
        is_option(self.local(name).ty.strip_borrow()) && !matches!(used_as.strip_borrow(), Ty::Nullable(_))
    }

    /// A place as C writes it: something that can be assigned to and whose address can be taken.
    /// A variable that is a pointer stands for what it points at.
    fn lvalue(&mut self, expr: &'a Expr) -> Res<String> {
        if let Some(kept) = self.kept_place(expr) {
            return Ok(kept);
        }
        match &expr.kind {
            ExprKind::Var(name) => {
                let cname = self.local(name).cname.clone();
                // A `read T?` variable is a pointer to the `T`. Known to hold a value, it
                // stands for that value; read as a `T?`, the pair is made for the statement.
                if let Some(option) = lent_option(&self.local(name).ty).cloned() {
                    return match self.narrowed(name, &expr.ty) {
                        true if self.lent_none(&option) == "NULL" => Ok(format!("(*{cname})")),
                        true => Ok(cname),
                        false => self.boxed(&cname, &option, expr.span),
                    };
                }
                let local = &self.local(name).ty;
                let place = if expr.ty.is_borrow() && !is_text_view(local) && !is_wide(local) { format!("(*{cname})") } else { cname };
                Ok(if self.narrowed(name, &expr.ty) { format!("{place}.value") } else { place })
            }
            // A `shared checked` value whose contents are reached: the same place, opened.
            ExprKind::Open { inner, how } => {
                let place = self.look(inner)?;
                Ok(match self.opening(&place, *how, inner) {
                    Some(open) => format!("(*({open}, &{place}))"),
                    None => place,
                })
            }
            // A field is reached through any number of `T*` on its own.
            ExprKind::Field { recv, name, .. } => {
                // A field that borrows stands for what it points at, as a borrowed variable does.
                let field = self.field_place(recv, name)?;
                if let Some(option) = lent_option(&expr.ty) {
                    return self.boxed(&field, option, expr.span);
                }
                Ok(if expr.ty.is_borrow() && !is_text_view(&expr.ty) && !is_wide(&expr.ty) { format!("(*{field})") } else { field })
            }
            // An item of a list: the index is checked, and the item is used where it is.
            ExprKind::Index { recv, index, kind: IndexKind::List } => {
                let Some((list, _)) = list_behind(&recv.ty) else { return Err(not_yet(expr.span, "this place")) };
                let Ty::List(item) = list else { unreachable!("it is a list") };
                let (name, held) = (mangle(list).ok_or_else(|| not_yet(expr.span, &format!("the type `{list}`")))?, self.ctype(item, expr.span)?);
                self.ctype(list, expr.span)?;
                // A place may be written more than once in a statement (`xs[i] += 1`): what
                // finds it is computed once if computing it does more than read.
                let once = self.effect(index).max(self.effect(recv)) >= Effect::Acts;
                let mut address = self.list_address(recv)?;
                // `xs[^n]` (1921): the list is found once, and its length read where it is.
                let mut from_end_at = None;
                if let Some(count) = from_end(index) {
                    let temp = self.temp();
                    // Typed, not `__auto_type`, so that an async function can keep it in its
                    // frame across an `await`.
                    let list_c = self.ctype(list, expr.span)?;
                    self.pre.push(format!("const {list_c}* {temp} = {address};"));
                    let count = self.value(count)?;
                    from_end_at = Some(format!("sg_from_end({count}, {temp}->len, {})", self.loc(expr.span)));
                    address = temp;
                }
                let sum = if from_end_at.is_some() { None } else { self.index_sum(index)? };
                let found = match sum {
                    _ if from_end_at.is_some() => format!("sg_at_{name}({address}, {}, {})", from_end_at.unwrap_or_default(), self.loc(expr.span)),
                    Some((at, sum)) => format!("sg_ats_{name}({address}, {at}, &{sum}, {})", self.loc(expr.span)),
                    None => {
                        let at = self.value(index)?;
                        format!("sg_at_{name}({address}, {at}, {})", self.loc(expr.span))
                    }
                };
                // An item of a list of borrows (1732) stands for what it points at, as a
                // borrowed variable does.
                let lent = lent_item(&recv.ty);
                let place = |at: String| if lent { format!("(**{at})") } else { format!("(*{at})") };
                if !once {
                    return Ok(place(found));
                }
                let temp = self.temp();
                self.pre.push(format!("{held}* {temp} = {found};"));
                Ok(place(temp))
            }
            // An item of an array in a field of a `packed` struct, at any depth: reached through
            // the field, with the index checked, never through a pointer to the array's type,
            // which may not lie where C can reach one.
            ExprKind::Index { recv, index, kind: IndexKind::Array } if from_end(index).is_none() && matches!(recv.ty, Ty::Array(..)) && self.in_packed(recv) => {
                let Ty::Array(_, length) = &recv.ty else { unreachable!("matched") };
                let base = self.lvalue(recv)?;
                let (at, sum) = self.index_or_sum(index)?;
                let loc = self.loc(expr.span);
                let checked = match sum {
                    Some(sum) => format!("sg_item_indexs({at}, {length}, &{sum}, {loc})"),
                    None => format!("sg_item_index({at}, {length}, {loc})"),
                };
                if self.effect(index) >= Effect::Acts {
                    let temp = self.temp();
                    self.pre.push(format!("int64_t {temp} = {checked};"));
                    return Ok(format!("({base}).items[{temp}]"));
                }
                Ok(format!("({base}).items[{checked}]"))
            }
            // An item of an array or of a window, where it is: the index is checked.
            ExprKind::Index { recv, index, kind: IndexKind::Array } => {
                let Some(items) = items_behind(&recv.ty) else { return Err(not_yet(expr.span, "this place")) };
                let (Ty::Array(item, _) | Ty::Slice(item)) = items else { unreachable!("it is an array or a slice") };
                let (name, held) = (mangle(items).ok_or_else(|| not_yet(expr.span, &format!("the type `{items}`")))?, self.ctype(item, expr.span)?);
                self.ctype(items, expr.span)?;
                let once = self.effect(index).max(self.effect(recv)) >= Effect::Acts;
                // A window is given as it is, an array through a pointer to it.
                let before = self.mark();
                let (mut from, from_ty) = match items {
                    Ty::Slice(_) => (self.window(recv)?, Ty::Read(Box::new(items.clone()))),
                    _ => (self.list_address(recv)?, Ty::Ref(Box::new(items.clone()))),
                };
                // `xs[^n]` (1921): an array's length is its type's; a window is found once.
                let length = match items {
                    Ty::Array(_, length) => length.to_string(),
                    _ if from_end(index).is_some() => {
                        let temp = self.temp();
                        self.pre.push(format!("__auto_type {temp} = {from};"));
                        from = temp;
                        format!("{from}.len")
                    }
                    _ => String::new(),
                };
                let mut parts = vec![self.part(recv, &from_ty, from, before)];
                let before = self.mark();
                let (at, sum) = match from_end(index) {
                    Some(count) => (format!("sg_from_end({}, {length}, {})", self.value(count)?, self.loc(expr.span)), None),
                    None => self.index_or_sum(index)?,
                };
                parts.push(self.part(index, &index.ty, at, before));
                let (values, names) = self.in_order(parts)?;
                let loc = self.loc(expr.span);
                let found = match sum {
                    Some(sum) => sequence(&names, format!("sg_ats_{name}({}, {}, &{sum}, {loc})", values[0], values[1])),
                    None => sequence(&names, format!("sg_at_{name}({}, {}, {loc})", values[0], values[1])),
                };
                if !once {
                    return Ok(format!("(*{found})"));
                }
                let temp = self.temp();
                self.pre.push(format!("{held}* {temp} = {found};"));
                Ok(format!("(*{temp})"))
            }
            // An item of raw memory, where it is: nothing is checked (it is written inside `unsafe`).
            ExprKind::Index { recv, index, kind: IndexKind::Raw, .. } => {
                let once = self.effect(index).max(self.effect(recv)) >= Effect::Acts;
                let mut pointer = self.look(recv)?;
                // A debug build tests that the pointer lies where its type may.
                if self.checked {
                    let (held, loc) = (self.ctype(&expr.ty, expr.span)?, self.loc(expr.span));
                    self.made.insert("raw".to_string());
                    pointer = format!("(({held}*)sg_raw_aligned({pointer}, _Alignof({held}), {}, {loc}))", c_string(&expr.ty.to_string()));
                }
                let at = self.value(index)?;
                if !once {
                    return Ok(format!("({pointer}[{at}])"));
                }
                let (held, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                self.pre.push(format!("{held}* {temp} = &{pointer}[{at}];"));
                Ok(format!("(*{temp})"))
            }
            // What a map keeps under a key: the key has to be there.
            ExprKind::Index { recv, index, kind: IndexKind::Map, .. } => {
                let Some((table, _)) = table_behind(&recv.ty) else { return Err(not_yet(expr.span, "this place")) };
                let Ty::Map(_, value) = &table else { return Err(not_yet(expr.span, "this place")) };
                let (name, held) = (mangle(table).ok_or_else(|| not_yet(expr.span, &format!("the type `{table}`")))?, self.ctype(value, expr.span)?);
                self.ctype(table, expr.span)?;
                let once = self.effect(index).max(self.effect(recv)) >= Effect::Acts;
                let (address, key) = (self.list_address(recv)?, self.key(table, index)?);
                let loc = self.loc(expr.span);
                let found = format!("sg_at_{name}({address}, {key}, {loc})");
                if !once {
                    return Ok(format!("(*{found})"));
                }
                let temp = self.temp();
                self.pre.push(format!("{held}* {temp} = {found};"));
                Ok(format!("(*{temp})"))
            }
            _ => Err(not_yet(expr.span, "this place")),
        }
    }

    /// The field itself, as the struct holds it: a field that borrows is the pointer (or the
    /// view), not what it points at.
    fn field_place(&mut self, recv: &'a Expr, name: &str) -> Res<String> {
        // A field of a value that has no name (`longer(a, b).text`): the value is kept for the
        // statement.
        let mut place = self.look(recv)?;
        let mut ty = recv.ty.strip_borrow();
        while let Some(inner) = pointee(ty) {
            place = format!("(*{place})");
            ty = inner;
        }
        Ok(format!("{place}.m_{name}"))
    }

    /// A place that is written to as a whole (`x = v`, `x.take()`, `x.replace(v)`) and the type
    /// it was declared with: a variable known to hold a value is still a `T?` slot.
    fn slot(&mut self, expr: &'a Expr) -> Res<(String, Ty)> {
        match &expr.kind {
            ExprKind::Var(name) => {
                // Whatever is written here, the variable holds a value afterwards.
                self.local_mut(name).gone = false;
                let local = self.local(name);
                Ok(match local.ty.is_borrow() {
                    true => (format!("(*{})", local.cname), local.ty.strip_borrow().clone()),
                    false => (local.cname.clone(), local.ty.clone()),
                })
            }
            _ => Ok((self.lvalue(expr)?, expr.ty.strip_borrow().clone())),
        }
    }

    /// A value that is only looked at, as something C can name more than once. A value that
    /// has no name and owns something is kept in a temporary and dropped after the statement.
    fn look(&mut self, expr: &'a Expr) -> Res<String> {
        if matches!(expr.kind, ExprKind::Var(_) | ExprKind::Field { .. } | ExprKind::Index { kind: IndexKind::List | IndexKind::Map | IndexKind::Array | IndexKind::Raw, .. } | ExprKind::Open { .. }) {
            return self.lvalue(expr);
        }
        let late = self.late.take();
        let before = (self.pre.len(), self.post.len());
        let value = self.value(expr)?;
        if expr.ty.is_borrow() && !is_wide(&expr.ty) {
            self.late = late;
            // A call that gives a borrow (`b.next().name`) is made once, however often the
            // place is named (`b.next().n += 1` reads and writes it).
            if self.effect(expr) >= Effect::Acts {
                let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                self.pre.push(format!("{ctype} {temp} = {value};"));
                return Ok(format!("(*{temp})"));
            }
            return Ok(format!("(*{value})"));
        }
        let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
        // Made only where the test runs, since what comes after the first `&&` or `||` runs only
        // sometimes, and kept as long as the names that point into it: declared before the
        // statement, made in the condition with the lines it needs, and, when it owns
        // something, dropped with the statement's temporaries if it was made (choice 2344).
        // The flag is cleared by the drop, so a `while` that makes it again in its next round,
        // or does not, drops each value once.
        if let Some((mut decls, mut sets)) = late {
            let pre: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
            let (lets_go, post): (Vec<String>, Vec<String>) = self.post.drain(before.1..).partition(|line| lets_go_of_borrow(line));
            self.post.extend(lets_go);
            let post: String = post.into_iter().rev().map(|line| format!("{line} ")).collect();
            decls.push(format!("{ctype} {temp};"));
            let made = match self.droppable(&expr.ty) {
                true => {
                    decls.push(format!("bool {temp}m = false;"));
                    self.post.push(format!("if ({temp}m) {{ {temp}m = false; {} }}", self.drop_of(&expr.ty, &temp)));
                    format!(" {temp}m = true;")
                }
                false => String::new(),
            };
            sets.push(match (pre.is_empty() && post.is_empty(), made.is_empty()) {
                (true, true) => format!("{temp} = {value}"),
                _ => format!("({{ {pre}{temp} = {value};{made} {post}}})"),
            });
            self.late = Some((decls, sets));
            return Ok(temp);
        }
        self.pre.push(format!("{ctype} {temp} = {value};"));
        if self.droppable(&expr.ty) {
            self.post.push(self.drop_of(&expr.ty, &temp));
        }
        Ok(temp)
    }

    /// What `f.write(x)` and `text.write(x)` become: each piece of `x` added at the end of the
    /// text that `out` points to.
    fn write_into(&mut self, out: &str, arg: &'a Expr) -> Res<String> {
        if matches!(arg.ty.strip_borrow(), Ty::Char) {
            let value = self.value(arg)?;
            return Ok(format!("sg_put_char({out}, {value})"));
        }
        let mut lines = Vec::new();
        for piece in self.pieces(arg, true)? {
            lines.push(match piece {
                Piece::Text(format, values) if values.is_empty() => {
                    let text = format.replace("%%", "%");
                    format!("sg_put({out}, {}, {})", c_string(&text), text.len())
                }
                Piece::Text(format, values) => match steps(&format, &values) {
                    // Each value is computed first, from left to right, as `sg_putf` has them
                    // all before it writes: a value that reads the text sees it as it was.
                    Some(steps) => {
                        let mut line = String::new();
                        let mut calls = Vec::new();
                        for step in steps {
                            calls.push(match step {
                                Step::Bytes(text) => format!("sg_put({out}, {}, {})", c_string(&text), text.len()),
                                Step::Text(len, ptr) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "int64_t {temp}n = {len}; const char* {temp} = {ptr}; ");
                                    format!("sg_put({out}, {temp}, {temp}n)")
                                }
                                Step::Word(word) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "const char* {temp} = {word}; ");
                                    format!("sg_puts({out}, {temp})")
                                }
                                Step::Int(value, 1) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "long long {temp} = {value}; ");
                                    format!("sg_put_int({out}, {temp})")
                                }
                                Step::Uint(value, 1) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "unsigned long long {temp} = {value}; ");
                                    format!("sg_put_uint({out}, {temp})")
                                }
                                Step::Int(value, least) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "long long {temp} = {value}; ");
                                    format!("sg_put_int_least({out}, {temp}, {least})")
                                }
                                Step::Uint(value, least) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "unsigned long long {temp} = {value}; ");
                                    format!("sg_put_uint_least({out}, {temp}, {least})")
                                }
                                Step::Hex(value, least, upper) => {
                                    let temp = self.temp();
                                    let _ = write!(line, "unsigned long long {temp} = {value}; ");
                                    format!("sg_put_hex({out}, {temp}, {least}, {upper})")
                                }
                            });
                        }
                        if line.is_empty() && calls.len() == 1 {
                            calls.pop().unwrap_or_default()
                        } else {
                            format!("({{ {line}{}; }})", calls.join("; "))
                        }
                    }
                    None => format!("sg_putf({out}, {}{})", c_string(&format), values.iter().map(|value| format!(", {value}")).collect::<String>()),
                },
                Piece::Show(shower, at, 0) => format!("{shower}({out}, {at})"),
                Piece::Show(shower, at, width) => {
                    let from = self.temp();
                    format!("int64_t {from} = ({out})->len; {shower}({out}, {at}); sg_pad_from({out}, {from}, {width})")
                }
            });
        }
        match lines.len() {
            1 => Ok(lines.concat()),
            _ => Ok(format!("({{ {}; }})", lines.join("; "))),
        }
    }

    /// An atomic operation, through GCC's and Clang's `__atomic` builtins, which Clang has on
    /// Windows too. A `bool` is worked on as its byte; a `float` and a `double` through the
    /// forms that take addresses, with a loop of `compareExchange` for `fetchAdd`.
    #[allow(clippy::too_many_arguments)]
    fn atomic(&mut self, op: AtomicOp, order: Order, failure: Order, recv: &'a Expr, args: &'a [Expr], head: bool, expr: &'a Expr) -> Res<String> {
        let o = order.c_name();
        match op {
            AtomicOp::Fence => return Ok(format!("__atomic_thread_fence({o})")),
            AtomicOp::CompilerFence => return Ok(format!("__atomic_signal_fence({o})")),
            AtomicOp::SpinLoop => {
                if self.made.insert("sg_spin_loop".to_string()) {
                    let _ = writeln!(
                        self.glue,
                        "static inline void sg_spin_loop(void) {{\n#if defined(__x86_64__) || defined(__i386__)\n    __builtin_ia32_pause();\n#elif defined(__aarch64__) || defined(__arm__)\n    __asm__ __volatile__(\"yield\");\n#endif\n}}"
                    );
                }
                return Ok("sg_spin_loop()".to_string());
            }
            _ => {}
        }
        // The pointer to the value: where the place is, or what the borrows and owners on the
        // way point at.
        let mut ty = &recv.ty;
        let mut at = match ty {
            Ty::Atomic(_) if recv.is_place() => {
                self.head = head;
                let place = self.lvalue(recv);
                self.head = false;
                format!("(&{})", place?)
            }
            Ty::Atomic(_) => {
                let (ctype, temp, value) = (self.ctype(ty, recv.span)?, self.temp(), self.first(recv, head)?);
                self.pre.push(format!("{ctype} {temp} = {value};"));
                format!("(&{temp})")
            }
            _ => self.first(recv, head)?,
        };
        let after = self.pre.len();
        while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) | Ty::Shared(inner, _) = ty {
            if matches!(**inner, Ty::Atomic(_)) {
                break;
            }
            at = format!("(*{at})");
            ty = inner;
        }
        let item = match ty {
            Ty::Atomic(item) => (**item).clone(),
            Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) | Ty::Shared(inner, _) => match &**inner {
                Ty::Atomic(item) => (**item).clone(),
                _ => unreachable!("the checker calls an atomic operation on an atomic value"),
            },
            _ => unreachable!("the checker calls an atomic operation on an atomic value"),
        };
        let ctype = self.ctype(&item, expr.span)?;
        let mut parts = Vec::new();
        for arg in args {
            let before = self.mark();
            let value = self.value_as(arg, &item)?;
            parts.push(self.part(arg, &item, value, before));
        }
        let (values, names) = self.in_order(parts)?;
        // The value worked on is found before the arguments are computed.
        let at = self.receiver_first(&format!("{ctype}*"), at, after);
        let (p, f) = (self.temp(), failure.c_name());
        let weak = matches!(op, AtomicOp::CompareExchange(true));
        let pointer = format!("{ctype}* {p} = {at};");
        let result = |checker: &mut Self, e: &str| -> Res<String> {
            let gives = checker.ctype(&expr.ty, expr.span)?;
            Ok(format!("(ok ? ({gives}){{ .tag = 0, .u.v0 = {{ {e} }} }} : ({gives}){{ .tag = 1, .u.v1 = {{ {e} }} }})"))
        };
        // A wait or a notify (2385): the table of waiters, and the count of threads asleep.
        let parked = matches!(op, AtomicOp::Wait | AtomicOp::NotifyOne | AtomicOp::NotifyAll);
        if parked {
            self.made.insert("threads".to_string());
            self.made.insert("atomic wait".to_string());
        }
        let waits_at = if op == AtomicOp::Wait { self.loc(expr.span) } else { String::new() };
        let code = match &item {
            Ty::Float(_) => match op {
                AtomicOp::Load => format!("({{ {pointer} {ctype} r; __atomic_load({p}, &r, {o}); r; }})"),
                AtomicOp::Store => format!("({{ {pointer} {ctype} v = {}; __atomic_store({p}, &v, {o}); }})", values[0]),
                AtomicOp::Exchange => format!("({{ {pointer} {ctype} v = {}, r; __atomic_exchange({p}, &v, &r, {o}); r; }})", values[0]),
                AtomicOp::CompareExchange(_) => {
                    let made = result(self, "e")?;
                    format!("({{ {pointer} {ctype} e = {}, d = {}; bool ok = __atomic_compare_exchange({p}, &e, &d, {weak}, {o}, {f}); {made}; }})", values[0], values[1])
                }
                AtomicOp::FetchAdd(_) | AtomicOp::FetchSub(_) => {
                    let sign = if matches!(op, AtomicOp::FetchAdd(_)) { "+" } else { "-" };
                    format!(
                        "({{ {pointer} {ctype} d = {}, old, new; __atomic_load({p}, &old, __ATOMIC_RELAXED); \
                         do {{ new = old {sign} d; }} while (!__atomic_compare_exchange({p}, &old, &new, true, {o}, __ATOMIC_RELAXED)); old; }})",
                        values[0]
                    )
                }
                _ => unreachable!("the checker takes no bits of a fractional number"),
            },
            Ty::Bool => {
                let p8 = format!("((uint8_t*){p})");
                match op {
                    AtomicOp::Load => format!("({{ {pointer} (bool)__atomic_load_n({p8}, {o}); }})"),
                    AtomicOp::Store => format!("({{ {pointer} __atomic_store_n({p8}, (uint8_t){}, {o}); }})", values[0]),
                    AtomicOp::Exchange => format!("({{ {pointer} (bool)__atomic_exchange_n({p8}, (uint8_t){}, {o}); }})", values[0]),
                    AtomicOp::CompareExchange(_) => {
                        let made = result(self, "(bool)e")?;
                        format!("({{ {pointer} uint8_t e = (uint8_t){}; bool ok = __atomic_compare_exchange_n({p8}, &e, (uint8_t){}, {weak}, {o}, {f}); {made}; }})", values[0], values[1])
                    }
                    AtomicOp::FetchAnd | AtomicOp::FetchOr | AtomicOp::FetchXor => {
                        let name = &op.name()[5..].to_lowercase();
                        format!("({{ {pointer} (bool)__atomic_fetch_{name}({p8}, (uint8_t){}, {o}); }})", values[0])
                    }
                    AtomicOp::Wait => format!("({{ {pointer} sg_atomic_wait({p8}, (uint8_t){}, {o}, {waits_at}); }})", values[0]),
                    AtomicOp::NotifyOne | AtomicOp::NotifyAll => format!("({{ {pointer} sg_atomic_notify({p8}); }})"),
                    _ => unreachable!("the checker adds nothing to a `bool`"),
                }
            }
            _ => match op {
                AtomicOp::Load => format!("({{ {pointer} __atomic_load_n({p}, {o}); }})"),
                AtomicOp::Store => format!("({{ {pointer} __atomic_store_n({p}, {}, {o}); }})", values[0]),
                AtomicOp::Exchange => format!("({{ {pointer} __atomic_exchange_n({p}, {}, {o}); }})", values[0]),
                AtomicOp::CompareExchange(_) => {
                    let made = result(self, "e")?;
                    format!("({{ {pointer} {ctype} e = {}; bool ok = __atomic_compare_exchange_n({p}, &e, {}, {weak}, {o}, {f}); {made}; }})", values[0], values[1])
                }
                // Checked, the sum is tested after the step, from the value before it: the
                // operation stays one step, and the panic ends the program.
                AtomicOp::FetchAdd(wrapping) | AtomicOp::FetchSub(wrapping) => {
                    let (name, short) = if matches!(op, AtomicOp::FetchAdd(_)) { ("add", "add") } else { ("sub", "sub") };
                    let Ty::Int(int) = item else { unreachable!("the checker adds integers here") };
                    match self.checked && !wrapping {
                        true => {
                            let loc = self.loc(expr.span);
                            let sign = if short == "add" { "+" } else { "-" };
                            format!(
                                "({{ {pointer} {ctype} d = {}, r; {ctype} old = __atomic_fetch_{name}({p}, d, {o}); \
                                 if (__builtin_expect(__builtin_{short}_overflow(old, d, &r), 0)) sg_overflow_atomic(old, \"{sign}\", d, \"{}\", {loc}); old; }})",
                                values[0],
                                int.name()
                            )
                        }
                        false => format!("({{ {pointer} __atomic_fetch_{name}({p}, {}, {o}); }})", values[0]),
                    }
                }
                AtomicOp::FetchAnd | AtomicOp::FetchOr | AtomicOp::FetchXor => {
                    let name = op.name()[5..].to_lowercase();
                    format!("({{ {pointer} __atomic_fetch_{name}({p}, {}, {o}); }})", values[0])
                }
                // Clang's builtin is one instruction where the processor has one (`ldsmax` on
                // arm64 with LSE); elsewhere, GCC among them, a loop of compare and exchange.
                AtomicOp::FetchMax | AtomicOp::FetchMin => {
                    let name = op.name()[5..].to_lowercase();
                    format!("({{ {pointer} sg_fetch_{name}({p}, {}, {o}, {f}); }})", values[0])
                }
                AtomicOp::Wait => format!("({{ {pointer} sg_atomic_wait({p}, {}, {o}, {waits_at}); }})", values[0]),
                AtomicOp::NotifyOne | AtomicOp::NotifyAll => format!("({{ {pointer} sg_atomic_notify({p}); }})"),
                AtomicOp::Fence | AtomicOp::CompilerFence | AtomicOp::SpinLoop => unreachable!("written above"),
            },
        };
        Ok(sequence(&names, code))
    }

    /// A borrow held apart from another of the same place (choices 2011-2015): kept in a
    /// temporary, where a later part of the call finds it, and compared with each borrow it is
    /// held apart from, which a variable holds or an earlier part of the call kept.
    fn window_value(&mut self, expr: &'a Expr, key: (usize, usize)) -> Res<String> {
        // What the items are counted from: the window, or the address of the item or of its
        // field. A `read string` and a `read T?` are kept as a view and as an option, not as an
        // address, so the address is found first and they are made from it, as `view` and the
        // borrow of an option make them.
        let (value, kept, counted) = match &expr.kind {
            ExprKind::Borrow { expr: inner, .. } if inner.is_place() && !inner.ty.is_borrow() && (is_text_view(&expr.ty) || lent_option(&expr.ty).is_some()) => {
                let address = self.address(inner)?;
                let (temp, ctype) = (self.temp(), self.ctype(&inner.ty, inner.span)?);
                self.pre.push(format!("{ctype}* {temp} = {address};"));
                let value = match lent_option(&expr.ty) {
                    Some(option) => self.lend(&temp, option, expr.span)?,
                    None => format!("sg_view({temp})"),
                };
                (value, temp, Ty::Ref(Box::new(inner.ty.clone())))
            }
            _ => {
                self.windowing.insert(key);
                let value = self.value(expr);
                self.windowing.remove(&key);
                let value = value?;
                let ctype = self.ctype(&expr.ty, expr.span)?;
                let temp = self.temp();
                self.pre.push(format!("{ctype} {temp} = {value};"));
                (temp.clone(), temp, expr.ty.clone())
            }
        };
        // Kept where the variable it is given to is declared, for the borrows taken beside it later.
        self.window_temps.insert(key, (kept.clone(), counted.clone()));
        let Some(checks) = self.windows.get(&key) else { return Ok(value) };
        let step = window_step(expr).expect("the checker holds apart only borrows of items");
        let base = self.window(step.base)?;
        let item = match step.base.ty.strip_borrow() {
            Ty::List(item) | Ty::Array(item, _) | Ty::Slice(item) => (**item).clone(),
            _ => unreachable!("a window step is of a list, an array or a window"),
        };
        // The first item and the end of a window, of an item, or of the item a field lies in.
        let region = |ty: &Ty, value: &str| match ty.strip_borrow() {
            Ty::Slice(_) => format!("(int64_t)({value}.ptr - {base}.ptr), (int64_t)({value}.ptr - {base}.ptr) + {value}.len"),
            inner if *inner == item => format!("(int64_t)({value} - {base}.ptr), (int64_t)({value} - {base}.ptr) + 1"),
            _ => {
                let at = format!("(int64_t)(((const char*){value} - (const char*){base}.ptr) / (int64_t)sizeof(*{base}.ptr))");
                format!("{at}, {at} + 1")
            }
        };
        let mine = region(&counted, &kept);
        let loc = self.loc(expr.span);
        for check in checks {
            let other = match self.window_temps.get(&check.other) {
                Some((other, ty)) => region(ty, other),
                None => return Err(not_yet(expr.span, "a borrow held apart from one that was not kept before it")),
            };
            let (head, tail) = (c_string(&check.head), c_string(&check.tail));
            // The place is a variable and its fields: found again, at no cost, with no name
            // declared (an async function keeps the names of its statements in its frame).
            self.pre.push(format!("sg_apart({mine}, {other}, {head}, {tail}, {loc});"));
        }
        Ok(value)
    }

    /// The address of a place, for `read x`, `ref x` and the receiver of a method.
    fn address(&mut self, place: &'a Expr) -> Res<String> {
        if let ExprKind::Var(name) = &place.kind {
            self.local_mut(name).gone = false;
        }
        // A field of a `packed` struct, or a part of one, may lie where a pointer to its type
        // cannot point: it is only looked at (the checker lends it to nothing else), so a copy
        // of it is.
        if self.in_packed(place) {
            let (ctype, value, temp) = (self.ctype(&place.ty, place.span)?, self.lvalue(place)?, self.temp());
            self.pre.push(format!("{ctype} {temp} = {value};"));
            return Ok(format!("(&{temp})"));
        }
        match &place.kind {
            ExprKind::Var(name) if place.ty.is_borrow() && !is_text_view(&place.ty) && !self.narrowed(name, &place.ty) => Ok(self.local(name).cname.clone()),
            _ => Ok(format!("(&{})", self.lvalue(place)?)),
        }
    }

    /// Text that is only looked at, as a pointer and a length. An owned text that has no
    /// name (the result of a call) is kept in a temporary and dropped after the statement.
    fn view(&mut self, expr: &'a Expr) -> Res<String> {
        match (&expr.kind, &expr.ty) {
            (ExprKind::Str(text), _) => Ok(format!("SG_STR({}, {})", c_string(text), text.len())),
            (ExprKind::Borrow { .. }, _) if self.windows_kept.contains(&(expr.span.start, expr.span.end)) && !self.windowing.contains(&(expr.span.start, expr.span.end)) => {
                self.window_value(expr, (expr.span.start, expr.span.end))
            }
            (ExprKind::Borrow { expr: inner, .. }, _) if is_text(&inner.ty) => self.view(inner),
            (_, ty) if is_text_view(ty) => self.value(expr),
            (_, Ty::Ref(_)) => Ok(format!("sg_view({})", self.value(expr)?)),
            (ExprKind::Var(_) | ExprKind::Field { .. } | ExprKind::Index { kind: IndexKind::List | IndexKind::Map | IndexKind::Array, .. }, Ty::Str) => {
                Ok(format!("sg_view(&{})", self.lvalue(expr)?))
            }
            (_, Ty::Str) => {
                let (value, temp) = (self.value(expr)?, self.temp());
                self.pre.push(format!("sg_string {temp} = {value};"));
                self.post.push(format!("sg_drop_string(&{temp});"));
                Ok(format!("sg_view(&{temp})"))
            }
            // Text on the heap is looked at where it is: `name.length()` with `string* name`.
            (_, ty) if is_text_behind_pointer(ty) => {
                let mut place = self.look(expr)?;
                let mut ty = ty.strip_borrow();
                while let Some(inner) = pointee(ty) {
                    place = format!("(*{place})");
                    ty = inner;
                }
                Ok(format!("sg_view(&{place})"))
            }
            (_, other) => Err(not_yet(expr.span, &format!("a `{other}` used as text"))),
        }
    }

    /// An operation on two integers of the same type. In a debug build `+`, `-` and `*` panic
    /// on overflow; in a release build they wrap, written with unsigned arithmetic so that it
    /// is defined in C too. Division checks for zero in every build. A shift count follows
    /// the overflow rule: checked in a debug build, cut to the bits of the type in a release
    /// build (what the shift of the machine does by itself). `&`, `|` and `^` cannot fail.
    fn arithmetic(&mut self, op: BinOp, ty: IntTy, left: &str, right: &str, span: Span) -> String {
        if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) {
            return format!("(({})({left} {} {right}))", int_ctype(ty), op.symbol());
        }
        let (name, wrapping) = match op {
            BinOp::Shl => ("shl", Some("wshl")),
            BinOp::Shr => ("shr", Some("wshr")),
            BinOp::Add => ("add", Some("wadd")),
            BinOp::Sub => ("sub", Some("wsub")),
            BinOp::Mul => ("mul", Some("wmul")),
            BinOp::Div => ("div", None),
            _ => ("rem", None),
        };
        match (self.checked, wrapping) {
            (false, Some(wrapping)) => format!("sg_{wrapping}_{}({left}, {right})", int_name(ty)),
            _ => {
                let loc = self.loc(span);
                format!("sg_{name}_{}({left}, {right}, {loc})", int_name(ty))
            }
        }
    }

    /// Two values that are computed one after the other, the left one first.
    fn two(&mut self, left: &'a Expr, right: &'a Expr, mut head: bool) -> Res<(Vec<String>, String)> {
        let mut parts = Vec::new();
        for side in [left, right] {
            let before = self.mark();
            let value = self.first(side, head)?;
            head = head && !self.droppable(&side.ty);
            parts.push(self.part(side, &side.ty, value, before));
        }
        self.in_order(parts)
    }

    /// The value of an expression as C writes it. A use that the checker marked as a move
    /// takes the value out of its place and leaves the place empty.
    fn value(&mut self, expr: &'a Expr) -> Res<String> {
        if let Some(kept) = self.kept_place(expr) {
            return Ok(kept);
        }
        if !self.windows_kept.is_empty() && matches!(expr.kind, ExprKind::Borrow { .. } | ExprKind::Slice { .. }) {
            let key = (expr.span.start, expr.span.end);
            if self.windows_kept.contains(&key) && !self.windowing.contains(&key) {
                return self.window_value(expr, key);
            }
        }
        if matches!(expr.ty, Ty::Array(..) | Ty::Struct(_) | Ty::Enum(_) | Ty::Nullable(_) | Ty::Result(..)) {
            self.on_stack(&expr.ty);
        }
        let head = std::mem::replace(&mut self.head, false);
        match &expr.kind {
            ExprKind::Int(value, ty) => Ok(int_literal(*value, *ty)),
            ExprKind::Char(value) => Ok(format!("((uint32_t){}u)", *value as u32)),
            ExprKind::Float(text, ty) => Ok(float_literal(text, *ty)),
            ExprKind::Bool(value) => Ok(value.to_string()),
            // A constant is a `string` with no capacity: nothing is allocated and nothing freed.
            ExprKind::Str(text) => Ok(format!("SG_LIT({}, {})", c_string(text), text.len())),
            ExprKind::Var(_) | ExprKind::Field { .. } if expr.moved && self.droppable(&expr.ty) => {
                let place = self.lvalue(expr)?;
                // A whole variable moved on a line that always runs: its drop is not written.
                if let (ExprKind::Var(name), 0) = (&expr.kind, self.maybe) {
                    let local = self.local_mut(name);
                    local.gone = !local.ty.is_borrow();
                }
                Ok(self.move_of(&expr.ty, &place))
            }
            // A variable that holds a value and a flag, used as the value alone.
            ExprKind::Var(name) if self.narrowed(name, &expr.ty) => {
                let place = self.lvalue(expr)?;
                Ok(match &expr.ty {
                    // A `read string?` that holds a text is the window itself, and so is a
                    // `read T[]?` that holds a slice (1774).
                    ty if (is_text_view(ty) || is_window(ty)) && lent_option(&self.local(name).ty).is_some() => place,
                    ty if is_text_view(ty) => format!("sg_view(&{place})"),
                    ty if ty.is_borrow() => format!("(&{place})"),
                    _ => place,
                })
            }
            ExprKind::Var(name) => Ok(self.local(name).cname.clone()),
            // The value of a field that borrows is the pointer it holds.
            ExprKind::Field { recv, name, .. } if lent_option(&expr.ty).is_some() => {
                let mut place = self.look(recv)?;
                let mut ty = recv.ty.strip_borrow();
                while let Some(inner) = pointee(ty) {
                    place = format!("(*{place})");
                    ty = inner;
                }
                Ok(format!("{place}.m_{name}"))
            }
            ExprKind::Field { .. } if expr.ty.is_borrow() && !is_text_view(&expr.ty) && !is_wide(&expr.ty) => Ok(format!("(&{})", self.lvalue(expr)?)),
            ExprKind::Field { .. } => self.lvalue(expr),
            // The name of a function, as a value: its address.
            // A function C can call, as a `CFunc`: an `export` function by the name C sees, a
            // function of C itself (one of a C file through a function written after the file).
            ExprKind::FuncRef(name) if matches!(expr.ty, Ty::CFunc(..)) => {
                let Some(foreign) = self.foreign_of(name) else { return Ok(short_name(name).to_string()) };
                let ctype = self.ctype(&expr.ty, expr.span)?;
                Ok(match foreign.path.is_some() {
                    true => format!("sg_fa_{}()", cname(name)),
                    false => format!("(({ctype})(void (*)(void))sg_c_{})", short_name(name)),
                })
            }
            ExprKind::FuncRef(name) => Ok(format!("f_{}", cname(name))),
            ExprKind::CVar(name) => Ok(format!("sg_cv_{}()", cname(name))),
            ExprKind::Constant { ty, name } => Ok(constant(ty, name)),
            // A const of a number, a `bool` or a `char` is its value; one of an array, a struct or
            // an enum is lent where it lies, outside the functions, and only read.
            ExprKind::Const(name) => match &expr.ty {
                Ty::Read(held) => {
                    self.consts_used.insert(name.clone());
                    let ctype = self.ctype(held, expr.span)?;
                    Ok(format!("(({ctype}*)&{})", const_cname(name)))
                }
                _ => Ok(const_scalar(&self.consts[name].1)),
            },
            // A static is reached through its address: a number is read there, anything else
            // lent where it lies.
            ExprKind::Static(name) => {
                let at = self.static_at(name, expr.span)?;
                if let Some(option) = lent_option(&expr.ty) {
                    return self.lend(&at, &option.clone(), expr.span);
                }
                Ok(match &expr.ty {
                    // A `read string` is a view of the text, not a pointer.
                    ty if is_text_view(ty) => format!("sg_view({at})"),
                    Ty::Read(_) => at,
                    _ => format!("(*{at})"),
                })
            }
            ExprKind::Embed(_) => unreachable!("`embed` is written only where a const is given its value"),
            // A number read out of a pointer that has no name: the pointer is freed after the statement.
            ExprKind::Load(inner) if matches!(inner.ty, Ty::Ptr(_) | Ty::Shared(..)) => Ok(format!("(*{})", self.look(inner)?)),
            // A `T?` copied out of a `read T?`.
            ExprKind::Load(inner) if lent_option(&inner.ty).is_some() => {
                let value = self.first(inner, head)?;
                self.unlent(&value, lent_option(&inner.ty).expect("just tested"), expr.span)
            }
            ExprKind::Load(inner) => Ok(format!("(*{})", self.first(inner, head)?)),
            // A borrow of a `T*` or a `shared T` used as a borrow of the `T`: one step along the
            // pointer. A text lent as `read string` is a view of it, not the `string` itself.
            ExprKind::Unbox(inner) if is_text_view(&expr.ty) => self.view(inner),
            ExprKind::Unbox(inner) => Ok(format!("(*{})", self.value(inner)?)),
            // The value and its first owner; a debug build notes where it was made, for the
            // leak report.
            ExprKind::NewShared { value: inner, .. } => {
                let Ty::Shared(target, _) = &expr.ty else { return Err(not_yet(expr.span, "this `new`")) };
                let target = if let Ty::Locked(held) = &**target { held } else { target };
                self.ctype(&expr.ty, expr.span)?;
                let value = self.first_as(inner, target, head)?;
                let made = if self.checked { self.loc(expr.span) } else { "NULL".to_string() };
                Ok(format!("sg_new_{}({value}, {made})", mangle(&expr.ty).expect("it has a C type")))
            }
            // `share x` is one more owner; `share w`, an owner while one is left.
            ExprKind::Share(inner) => {
                let (pointer, of) = self.counted(inner)?;
                let target = self.ctype(&expr.ty, expr.span)?;
                let core = if let Ty::Nullable(held) = &of { &**held } else { &of };
                let how = if matches!(core, Ty::Weak(..)) { "sg_rc_upgrade" } else { "sg_rc_share" };
                Ok(format!("(({target}){how}({pointer}))"))
            }
            ExprKind::WeakOf(inner) => {
                let (pointer, _) = self.counted(inner)?;
                let target = self.ctype(&expr.ty, expr.span)?;
                Ok(format!("(({target})sg_rc_weaken({pointer}))"))
            }
            // A borrow of a `shared checked` value, opened: its value is a pointer, as a borrow's is.
            ExprKind::Open { .. } if expr.ty.is_borrow() => Ok(format!("(&{})", self.lvalue(expr)?)),
            ExprKind::Open { .. } => self.lvalue(expr),
            // What was lent while the value was computed ends with it.
            ExprKind::Within(inner) => {
                let from = self.guards.len();
                let value = self.value(inner)?;
                let ended = self.end_guards(from);
                if ended.is_empty() {
                    return Ok(value);
                }
                let temp = self.temp();
                Ok(match &inner.ty {
                    Ty::Void | Ty::Never => format!("({{ {value}; {ended} }})"),
                    _ => format!("({{ __auto_type {temp} = {value}; {ended} {temp}; }})"),
                })
            }
            // An atomic value is laid out as the value.
            ExprKind::Atomic(inner) => {
                let Ty::Atomic(item) = &expr.ty else { unreachable!("the checker makes `atomic e` an `atomic T`") };
                self.first_as(inner, item, head)
            }
            ExprKind::New(inner) => {
                let Ty::Ptr(target) = &expr.ty else { return Err(not_yet(expr.span, "this `new`")) };
                self.ctype(&expr.ty, expr.span)?;
                let value = self.first_as(inner, target, head)?;
                Ok(format!("sg_new_{}({value})", mangle(&expr.ty).expect("it has a C type")))
            }
            ExprKind::IsNull { expr: inner, negated } => {
                // A `read T?` is asked whether it points at something; a copy of it is not made.
                let inner = match &inner.kind {
                    ExprKind::Load(lent) if lent_option(&lent.ty).is_some() => lent,
                    _ => inner,
                };
                if let Some(option) = lent_option(&inner.ty) {
                    let value = self.value(inner)?;
                    let holds = self.lent_holds(option, &value);
                    return Ok(if *negated { holds } else { format!("(!{holds})") });
                }
                let ty = inner.ty.strip_borrow();
                if !matches!(ty, Ty::Nullable(_)) {
                    return Err(not_yet(expr.span, &format!("`is null` on `{ty}`")));
                }
                let subject = self.look(inner)?;
                let holds = if is_option(ty) { format!("{subject}.has") } else { format!("({subject} != NULL)") };
                Ok(if *negated { holds } else { format!("(!{holds})") })
            }
            // `x ?? return y`: with no value the function ends here.
            ExprKind::Coalesce { left, right, on_result } if matches!(right.kind, ExprKind::Return(_)) => {
                let ExprKind::Return(returned) = &right.kind else { unreachable!("matched above") };
                if !head {
                    return self.leave_in_turn(expr);
                }
                let unwind = std::mem::take(&mut self.unwind);
                let value = self.first(left, true)?;
                let temp = self.temp();
                // The `return` has its own temporaries; the ones made so far are dropped on its way out.
                let (pre, post) = (std::mem::take(&mut self.pre), std::mem::take(&mut self.post));
                // The error of a `Result` is dropped: the `return` gives one of its own.
                let mut pending = Vec::new();
                if unwind {
                    pending.push(UNWIND.to_string());
                }
                if let (true, Ty::Result(_, error)) = (*on_result, &left.ty) {
                    if self.droppable(error) {
                        pending.push(self.drop_of(error, &format!("{temp}.u.v1.m_cause")));
                    }
                }
                pending.extend(post.iter().rev().cloned());
                // What the `return` moves is moved only on that way out.
                let before = self.gone();
                let exit = self.return_lines(returned.as_deref(), &pending, right.span);
                self.set_gone(&before);
                (self.pre, self.post) = (pre, post);
                self.open(&left.ty, &temp, value, exit?, left.span)
            }
            // `cached ?? await fallback()`, `found ?? try load()` (choice 2261): a right side
            // that can wait or leave the function runs in an `if` of its own before the
            // statement, as on the right of `&&` and `||`.
            // Not first in its statement, it is computed there in its turn (choice 2340), and a
            // way out on the right drops what was kept before it (`UNWIND`).
            ExprKind::Coalesce { left, right, on_result } if may_leave_or_wait(right) => {
                let error = match (&left.ty, on_result) {
                    (Ty::Result(_, error), true) => Some(&**error),
                    (_, false) if self.held_in(&left.ty, "").is_some() => None,
                    _ => return Err(not_yet(left.span, &format!("`??` on `{}`", left.ty))),
                };
                let value = self.first(left, head)?;
                let (ctype, temp) = (self.ctype(&left.ty, left.span)?, self.temp());
                let (holds, held) = self.held_in(&left.ty, &temp).expect("tested above");
                let (result_ctype, result) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                self.pre.push(format!("{ctype} {temp} = {value};"));
                self.pre.push(format!("{result_ctype} {result};"));
                let before = (self.pre.len(), self.post.len());
                self.maybe += 1;
                self.unwind = !head;
                let right_value = self.first(right, true);
                self.unwind = false;
                self.maybe -= 1;
                let right_value = right_value?;
                let pre: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
                let post: String = self.post.drain(before.1..).rev().map(|line| format!(" {line}")).collect();
                let dropped = match error.filter(|error| self.droppable(error)) {
                    Some(error) => format!("{} ", self.drop_of(error, &format!("{temp}.u.v1.m_cause"))),
                    None => String::new(),
                };
                self.pre.push(format!("if ({holds}) {{ {result} = {held}; }} else {{ {dropped}{pre}{result} = {right_value};{post} }}"));
                Ok(result)
            }
            // The right side runs only when there is no value. On a `Result` the error is dropped first.
            ExprKind::Coalesce { left, right, on_result } => {
                let error = match (&left.ty, on_result) {
                    (Ty::Result(_, error), true) => Some(&**error),
                    (_, false) if self.held_in(&left.ty, "").is_some() => None,
                    _ => return Err(not_yet(left.span, &format!("`??` on `{}`", left.ty))),
                };
                if holds_await(right) {
                    // The reason in place of the list of what the back end compiles (#28).
                    return Err(Diag::error(right.span, "`await` on the right of `??` inside a larger expression is not in the C back end yet")
                        .note("the right of `??` runs only when the left has no value, so it waits in a statement of its own")
                        .hint("give the value a name first: `var x = ... ?? await ...`"));
                }
                let value = self.first(left, head)?;
                let before = (self.pre.len(), self.post.len());
                self.maybe += 1;
                let fallback = self.value(right);
                self.maybe -= 1;
                let fallback = fallback?;
                let fallback = match (before == (self.pre.len(), self.post.len()), &right.ty) {
                    (true, _) => fallback,
                    (false, Ty::Int(_) | Ty::Float(_) | Ty::Bool) => self.enclosed(before, fallback, &right.ty, right.span)?,
                    // A value that owns what it is, made with lines of its own: the `??` is an
                    // `if` before the statement, and what was made for the value is dropped in
                    // its branch, after the value is taken (choice 2340).
                    (false, ty) if !ty.is_borrow() && right.ty != Ty::Never => {
                        let pre: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
                        let post: String = self.post.drain(before.1..).rev().map(|line| format!(" {line}")).collect();
                        let (ctype, temp) = (self.ctype(&left.ty, left.span)?, self.temp());
                        let (holds, held) = self.held_in(&left.ty, &temp).expect("tested above");
                        let (result_ctype, result) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                        let dropped = match error.filter(|error| self.droppable(error)) {
                            Some(error) => format!("{} ", self.drop_of(error, &format!("{temp}.u.v1.m_cause"))),
                            None => String::new(),
                        };
                        self.pre.push(format!("{ctype} {temp} = {value};"));
                        self.pre.push(format!("{result_ctype} {result};"));
                        self.pre.push(format!("if ({holds}) {{ {result} = {held}; }} else {{ {dropped}{pre}{result} = {fallback};{post} }}"));
                        return Ok(result);
                    }
                    // A borrow could point at what was made for it.
                    (false, _) => return Err(not_yet(right.span, "a value that needs a temporary on the right of `??`").hint("give it a name first")),
                };
                let (ctype, temp) = (self.ctype(&left.ty, left.span)?, self.temp());
                let (holds, held) = self.held_in(&left.ty, &temp).expect("tested above");
                // A right side that never gives a value (`panic`) still has to have the type in C.
                let fallback = if right.ty == Ty::Never { format!("({fallback}, {held})") } else { fallback };
                let fallback = match error.filter(|error| self.droppable(error)) {
                    Some(error) => format!("({{ {} {fallback}; }})", self.drop_of(error, &format!("{temp}.u.v1.m_cause"))),
                    None => fallback,
                };
                Ok(format!("({{ {ctype} {temp} = {value}; {holds} ? {held} : {fallback}; }})"))
            }
            // `try e`: with no value the function ends here, and gives its caller `null` or the error.
            ExprKind::Try { expr: inner, kind } => {
                // Computed first, under a name: what comes before it only reads (choice 1817).
                if !head && self.hoist.is_some_and(|at| std::ptr::eq(at, expr)) && self.post.is_empty() {
                    self.hoist = None;
                    let value = self.first(expr, true)?;
                    let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                    self.pre.push(format!("{ctype} {temp} = {value};"));
                    if !self.droppable(&expr.ty) {
                        return Ok(temp);
                    }
                    self.post.push(self.drop_of(&expr.ty, &temp));
                    return Ok(self.move_of(&expr.ty, &temp));
                }
                if !head {
                    return self.leave_in_turn(expr);
                }
                let unwind = std::mem::take(&mut self.unwind);
                let value = self.first(inner, true)?;
                let temp = self.temp();
                let ret = self.ret.clone();
                let returned = match kind {
                    TryKind::Null => self.lift(String::new(), &Ty::Null, &ret, expr.span)?,
                    // In a test the error is written and the test ends: there is no caller.
                    TryKind::Result(_) if self.in_test => {
                        let Ty::Result(_, error) = &inner.ty else { return Err(not_yet(expr.span, "`try` on this in a test")) };
                        let cause = format!("{temp}.u.v1.m_cause");
                        let mut exit: Vec<String> = unwind.then(|| UNWIND.to_string()).into_iter().collect();
                        exit.push(match &**error {
                            Ty::Str => format!("sg_test_failed(sg_view(&{cause}));"),
                            other => {
                                let shower = self.shower(other, expr.span)?;
                                format!("{{ sg_string sg_text = SG_LIT(\"\", 0); {shower}(&sg_text, &{cause}); sg_test_failed(sg_view(&sg_text)); sg_drop_string(&sg_text); }}")
                            }
                        });
                        if self.droppable(error) {
                            exit.push(self.drop_of(error, &cause));
                        }
                        exit.extend(self.post.iter().rev().cloned());
                        exit.extend(self.drops(self.floor()));
                        exit.push(self.return_line(None));
                        return self.open(&inner.ty, &temp, value, exit, inner.span);
                    }
                    TryKind::Result(convert) => {
                        if !matches!(ret, Ty::Result(..)) {
                            return Err(not_yet(expr.span, "`try` on a `Result` here"));
                        }
                        // The error goes to the caller as it is, or inside the variant of
                        // the caller's error type that carries it.
                        let cause = format!("{temp}.u.v1.m_cause");
                        let cause = match convert {
                            Some((owner, index)) => format!("((E_{}){{ .tag = {index}, .u.v{index} = {{ {cause} }} }})", cname(owner)),
                            None => cause,
                        };
                        format!("(({}){{ .tag = 1, .u.v1 = {{ {cause} }} }})", self.ctype(&ret, expr.span)?)
                    }
                };
                // What is returned is made of the opened value alone, so it can be written last.
                let mut exit: Vec<String> = unwind.then(|| UNWIND.to_string()).into_iter().collect();
                exit.extend(self.post.iter().rev().cloned());
                if self.awaits.is_some() {
                    // In an async function the rest of the way out is written after the body,
                    // where a task it has to await on the way can be awaited.
                    let label = format!("sg_x{}", self.exit_blocks.len());
                    let mut block = format!("{label}:;\n");
                    for line in self.drops(0) {
                        let _ = writeln!(block, "    {line}");
                    }
                    block.push_str("    return true;\n");
                    self.exit_blocks.push(block);
                    exit.push(format!("sg_f->sg_ret = {returned}; goto {label};"));
                } else {
                    exit.extend(self.drops(self.floor()));
                    exit.push(self.return_line(Some(&returned)));
                }
                self.open(&inner.ty, &temp, value, exit, inner.span)
            }
            ExprKind::Widen(ty, inner) => {
                let ctype = self.ctype(ty, expr.span)?;
                let widened = self.checked.then(|| crate::check::widened_arithmetic(&self.sources.text, ty, inner)).flatten();
                let pushed = widened.is_some();
                self.widened.extend(widened);
                let value = self.first(inner, head);
                if pushed {
                    self.widened.pop();
                }
                match (ty, inner.ty.strip_borrow()) {
                    (Ty::Float(FloatTy::Double), Ty::Float(FloatTy::Float)) => Ok(format!("sg_quiet_d((double)({}))", value?)),
                    _ => Ok(format!("(({ctype}){})", value?)),
                }
            }
            // `read limit` with `int? limit`: the flag is tested here, and what is lent is a
            // pointer to the number or no pointer.
            ExprKind::Borrow { expr: inner, .. } if lent_option(&expr.ty).is_some() => {
                let option = lent_option(&expr.ty).expect("just tested");
                if lent_option(&inner.ty).is_some() {
                    return self.value(inner);
                }
                let address = match inner.is_place() {
                    true => {
                        if let ExprKind::Var(name) = &inner.kind {
                            self.local_mut(name).gone = false;
                        }
                        format!("(&{})", self.lvalue(inner)?)
                    }
                    false => format!("(&{})", self.look(inner)?),
                };
                self.lend(&address, option, expr.span)
            }
            ExprKind::Borrow { expr: inner, .. } if is_text_view(&expr.ty) => self.view(inner),
            // A window that is lent again is the same window.
            ExprKind::Borrow { expr: inner, .. } if is_window(&expr.ty) => self.window(inner),
            // And a value of an interface lent again is the same two words.
            ExprKind::Borrow { expr: inner, .. } if is_dyn(&expr.ty) => self.value(inner),
            ExprKind::Borrow { expr: inner, .. } if inner.is_place() => self.address(inner),
            // A value that has no name, lent: it is kept until the statement ends.
            ExprKind::Borrow { expr: inner, .. } if !inner.ty.is_borrow() => Ok(format!("(&{})", self.look(inner)?)),
            // A value of an enum, and `Ok(...)` and `Error(...)` of a `Result`.
            ExprKind::Variant { index, args, .. } => {
                let Some(variants) = self.variants(&expr.ty, expr.span)? else { return Err(not_yet(expr.span, &format!("a value of `{}`", expr.ty))) };
                let ctype = self.ctype(&expr.ty, expr.span)?;
                let mut parts = Vec::new();
                let mut taking = Taking { head, handed: Vec::new() };
                for (position, (arg, (_, want, _))) in args.iter().zip(&variants[*index]).enumerate() {
                    let before = self.mark();
                    let value = self.first_as(arg, want, taking.head)?;
                    parts.push(self.taken(arg, value, want, before, args[position + 1..].iter().any(may_leave), &mut taking)?);
                }
                let (values, names) = self.in_order(parts)?;
                let made = match values.is_empty() {
                    true => format!("(({ctype}){{ .tag = {} }})", self.tag(&expr.ty, *index)),
                    false => format!("(({ctype}){{ .tag = {index}, .u.v{index} = {{ {} }} }})", values.join(", ")),
                };
                let made = self.handed_over(made, &expr.ty, &taking.handed, expr.span)?;
                Ok(sequence(&names, made))
            }
            ExprKind::IsVariant { .. } => Ok(self.variant_test(expr)?.0),
            // A `match` inside a larger expression: it is written before the statement, as the
            // statements it is, and gives its value through a name. The parts of the statement
            // that come before it are computed before it too (see `in_order`).
            ExprKind::Match { .. } | ExprKind::Cond { .. } | ExprKind::Select { .. } if !matches!(expr.ty, Ty::Void | Ty::Never) && self.ctype(&expr.ty, expr.span).is_ok() => {
                let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                let (pre, post) = (std::mem::take(&mut self.pre), std::mem::take(&mut self.post));
                // What the statement keeps so far is freed on every way out of an arm. Not first
                // in its statement, a way out also drops what `in_order` keeps before it, at the
                // mark `UNWIND` (choice 2340).
                let kept = !post.is_empty() || !head;
                if kept {
                    let mut drop = if head { String::new() } else { format!("{UNWIND} ") };
                    drop.push_str(&newest_first(&post));
                    self.scopes.push(vec![Local { name: String::new(), cname: String::new(), ty: Ty::Void, gone: false, drop: Some(drop) }]);
                }
                let (ways_out, gone) = (self.ways_out, self.gone());
                let mut text = format!("{ctype} {temp};\n");
                let written = self.branch_stmt(expr, &Dest::Place(temp.clone(), expr.ty.clone()), 1, &mut text);
                if kept {
                    self.scopes.pop();
                }
                // What the arms lent is let go with the statement.
                let arms = std::mem::replace(&mut self.post, post);
                self.pre = pre;
                self.post.extend(arms);
                written?;
                // A way out of an arm leaves the part: what comes before it is kept under names.
                if self.ways_out > ways_out && !head {
                    self.exits += 1;
                }
                // On a side that runs only sometimes, what the arms moved is not certain.
                if self.maybe > 0 {
                    self.gone_only_if(&gone);
                }
                self.pre.push(text.trim_end().to_string());
                Ok(temp)
            }
            ExprKind::Match { .. } | ExprKind::Cond { .. } | ExprKind::Select { .. } => {
                let (what, start) = branch_words(expr);
                Err(not_yet(expr.span, &format!("{what} inside a larger expression")).hint(format!("give the value a name first: `var x = {start}`")))
            }
            ExprKind::Unary(UnOp::Not, operand) => Ok(format!("(!{})", self.first(operand, head)?)),
            // In C a `byte` becomes an `int` before `~`: the result is cut back to its type.
            // `~access`: the flags of the enum that the set does not have.
            ExprKind::Unary(UnOp::BitNot, operand) if self.flags(&expr.ty).is_some() => {
                let (numbers, all) = self.flags(&expr.ty).expect("tested above");
                let ctype = self.ctype(&expr.ty, expr.span)?;
                Ok(format!("(({ctype}){{ .tag = ({})(~({}).tag & {}) }})", int_ctype(numbers), self.first(operand, head)?, int_literal(all, numbers)))
            }
            ExprKind::Unary(UnOp::BitNot, operand) => {
                let Ty::Int(ty) = &expr.ty else { return Err(not_yet(expr.span, "this operator")) };
                Ok(format!("(({})~({}))", int_ctype(*ty), self.first(operand, head)?))
            }
            ExprKind::Unary(UnOp::Neg, operand) if matches!(expr.ty, Ty::Float(_)) => Ok(format!("(-{})", self.first(operand, head)?)),
            ExprKind::Unary(UnOp::Neg, operand) => {
                let Ty::Int(ty) = &expr.ty else { return Err(not_yet(expr.span, "this operator")) };
                let operand = self.first(operand, head)?;
                if !self.checked {
                    return Ok(format!("sg_wsub_{0}(({1})0, {operand})", int_name(*ty), int_ctype(*ty)));
                }
                let loc = self.loc(expr.span);
                Ok(format!("sg_neg_{}({operand}, {loc})", int_name(*ty)))
            }
            // The names of an `is` in the chain last until it ends.
            ExprKind::Binary(BinOp::And | BinOp::Or, ..) if names_in_chain(expr) => {
                self.scopes.push(Vec::new());
                let test = self.chain(expr, head);
                self.scopes.pop();
                let (test, decls) = test?;
                self.pre.extend(decls);
                Ok(test)
            }
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), left, right) if head && may_leave_or_wait(right) => {
                // A right side that can leave the function or wait runs in an `if` of its own
                // before the statement, after the left side, which owns nothing then: the way out
                // and the place to come back to are statements there.
                let left = self.first(left, head)?;
                let temp = self.temp();
                self.pre.push(format!("bool {temp} = {left};"));
                let before = (self.pre.len(), self.post.len());
                self.maybe += 1;
                let right_value = self.first(right, true);
                self.maybe -= 1;
                let right_value = right_value?;
                let pre: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
                let post: String = self.post.drain(before.1..).rev().map(|line| format!(" {line}")).collect();
                let test = if *op == BinOp::And { temp.clone() } else { format!("!{temp}") };
                self.pre.push(format!("if ({test}) {{ {pre}{temp} = {right_value};{post} }}"));
                Ok(temp)
            }
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), left, right) => {
                let left = self.first(left, head)?;
                // The right side runs only sometimes, so it cannot need a line before the statement.
                let before = (self.pre.len(), self.post.len());
                self.maybe += 1;
                let right_value = self.value(right);
                self.maybe -= 1;
                let right_value = self.enclosed(before, right_value?, &Ty::Bool, right.span)?;
                Ok(format!("({left} {} {right_value})", op.symbol()))
            }
            // `a == b` with a `T?` on a side (choice 2131): both sides are lent as a `read T?`,
            // equal when both are `null` or both hold equal values.
            ExprKind::Binary(op @ (BinOp::Eq | BinOp::Ne), left, right) if [left, right].iter().any(|side| matches!(side.ty.strip_borrow(), Ty::Nullable(_))) => {
                let held = [left, right]
                    .iter()
                    .find_map(|side| match side.ty.strip_borrow() {
                        Ty::Nullable(inner) => Some(inner.strip_borrow().clone()),
                        _ => None,
                    })
                    .expect("a side is a `T?`");
                let option = Ty::Nullable(Box::new(held));
                let lent = Ty::Read(Box::new(option.clone()));
                let mut parts = Vec::new();
                for side in [left, right] {
                    let before = self.mark();
                    let value = self.lent_option_side(side, &option)?;
                    parts.push(self.part(side, &lent, value, before));
                }
                let (values, names) = self.in_order(parts)?;
                let (ctype, a, b) = (self.ctype(&lent, expr.span)?, self.temp(), self.temp());
                let same = self.same_at(&lent, &a, &b, expr.span)?;
                let not = if *op == BinOp::Ne { "!" } else { "" };
                Ok(sequence(&names, format!("({{ {ctype} {a} = {}; {ctype} {b} = {}; {not}({same}); }})", values[0], values[1])))
            }
            ExprKind::Binary(op, left, right) if is_text(&left.ty) => {
                let view = Ty::Read(Box::new(Ty::Str));
                let mut parts = Vec::new();
                for side in [left, right] {
                    let before = self.mark();
                    let value = self.view(side)?;
                    parts.push(self.part(side, &view, value, before));
                }
                let (values, names) = self.in_order(parts)?;
                let (left, right) = (&values[0], &values[1]);
                Ok(sequence(&names, match op {
                    BinOp::Eq => format!("sg_eq({left}, {right})"),
                    BinOp::Ne => format!("(!sg_eq({left}, {right}))"),
                    _ => format!("(sg_cmp({left}, {right}) {} 0)", op.symbol()),
                }))
            }
            // Two pointers to functions of C, or one and `null`.
            ExprKind::Binary(op, left, right) if matches!(left.ty.strip_borrow(), Ty::CFunc(..)) || matches!(right.ty.strip_borrow(), Ty::CFunc(..)) => {
                let (left, right) = match (&left.kind, &right.kind) {
                    (ExprKind::Null, _) => ("NULL".to_string(), self.first(right, head)?),
                    (_, ExprKind::Null) => (self.first(left, head)?, "NULL".to_string()),
                    _ => {
                        let (values, names) = self.two(left, right, head)?;
                        return Ok(sequence(&names, format!("({} {} {})", values[0], op.symbol(), values[1])));
                    }
                };
                Ok(format!("({left} {} {right})", op.symbol()))
            }
            // `p + n` moves by items, as C's does; two addresses, or one and `null`, are compared.
            ExprKind::Binary(op, left, right) if matches!(left.ty.strip_borrow(), Ty::Raw(_)) || matches!(right.ty.strip_borrow(), Ty::Raw(_)) => {
                let (left, right) = match (&left.kind, &right.kind) {
                    (ExprKind::Null, _) => ("NULL".to_string(), self.first(right, head)?),
                    (_, ExprKind::Null) => (self.first(left, head)?, "NULL".to_string()),
                    _ => {
                        let both = matches!(right.ty.strip_borrow(), Ty::Raw(_)) && matches!(left.ty.strip_borrow(), Ty::Raw(_));
                        let item = match left.ty.strip_borrow() {
                            Ty::Raw(item) if both && *op == BinOp::Sub => Some(self.ctype(item, expr.span)?),
                            _ => None,
                        };
                        let (values, names) = self.two(left, right, head)?;
                        let (a, b) = (&values[0], &values[1]);
                        // The order and the difference of two addresses are taken as numbers, so
                        // that two pointers into two blocks are no undefined behaviour in C.
                        let text = match op {
                            BinOp::Sub if item.is_some() => format!("((intptr_t)((uintptr_t)({a}) - (uintptr_t)({b})) / (intptr_t)sizeof({}))", item.expect("tested")),
                            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge if both => format!("((uintptr_t)({a}) {} (uintptr_t)({b}))", op.symbol()),
                            _ => format!("({a} {} {b})", op.symbol()),
                        };
                        return Ok(sequence(&names, text));
                    }
                };
                Ok(format!("({left} {} {right})", op.symbol()))
            }
            // Two sets of a `flags enum`: the operator on their bits.
            ExprKind::Binary(op @ (BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor), left, right) if self.flags(&expr.ty).is_some() => {
                let (numbers, _) = self.flags(&expr.ty).expect("tested above");
                let ctype = self.ctype(&expr.ty, expr.span)?;
                let (values, names) = self.two(left, right, head)?;
                Ok(sequence(&names, format!("(({ctype}){{ .tag = ({})(({}).tag {} ({}).tag) }})", int_ctype(numbers), values[0], op.symbol(), values[1])))
            }
            // Structs, enums and lists are compared where they are, through pointers.
            ExprKind::Binary(op, left, right)
                if matches!(left.ty.strip_borrow(), Ty::Struct(_) | Ty::Enum(_) | Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Result(..) | Ty::Array(..) | Ty::Slice(_) | Ty::Shared(..)) =>
            {
                let ty = left.ty.strip_borrow().clone();
                let lent = Ty::Read(Box::new(ty.clone()));
                let mut parts = Vec::new();
                for side in [left, right] {
                    let before = self.mark();
                    let value = self.pointer(side)?;
                    let mut part = self.part(side, &lent, value, before);
                    // A window is compared through a pointer to where it is kept.
                    if matches!(ty, Ty::Slice(_)) {
                        part.ctype = format!("{}*", self.ctype(&ty, side.span)?);
                    }
                    parts.push(part);
                }
                let (values, names) = self.in_order(parts)?;
                Ok(sequence(&names, self.compared(*op, &ty, &values[0], &values[1], expr.span)?))
            }
            ExprKind::Binary(op, left, right) => {
                let operands = left.ty.strip_borrow().clone();
                let (values, names) = self.two(left, right, head)?;
                let (left, right) = (&values[0], &values[1]);
                match (&operands, op.is_comparison()) {
                    (Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char, true) => Ok(sequence(&names, format!("({left} {} {right})", op.symbol()))),
                    (Ty::Int(ty), false) => Ok(sequence(&names, self.arithmetic(*op, *ty, left, right, expr.span))),
                    (Ty::Float(ty), false) => Ok(sequence(&names, fractional(*op, *ty, left, right))),
                    (other, _) => Err(not_yet(expr.span, &format!("`{}` on `{other}`", op.symbol()))),
                }
            }
            // A narrowing conversion follows the overflow rule: checked in a debug build, cut
            // to size in a release build.
            // From a fractional number to an integer: the fraction is dropped, and a value
            // that does not fit (`NaN` too) panics in a debug build; a release build gives the
            // nearest value the type holds, and 0 for `NaN`, as Rust does.
            ExprKind::Cast { ty, expr: inner } => {
                let from = inner.ty.strip_borrow().clone();
                let inner = self.first(inner, head)?;
                match (ty, from) {
                    // `(vector byte[16])items` and `(byte[16])v` (2414).
                    (Ty::Vector(..), _) => Ok(format!("sg_to_{}({inner})", mangle(ty).expect("a vector has a C type"))),
                    (Ty::Array(..), from @ Ty::Vector(..)) => Ok(format!("sg_from_{}({inner})", mangle(&from).expect("a vector has a C type"))),
                    // `(nuint)p`: the address as a number.
                    // The bits of a set of flags, which the checker writes for `Access.Read`
                    // and `Access.none()`.
                    (Ty::Enum(_), Ty::Int(_)) => Ok(format!("(({}){{ .tag = {inner} }})", self.ctype(ty, expr.span)?)),
                    (Ty::Float(FloatTy::Float), Ty::Float(FloatTy::Double)) => Ok(format!("sg_quiet_f((float)({inner}))")),
                    (Ty::Float(FloatTy::Double), Ty::Float(FloatTy::Float)) => Ok(format!("sg_quiet_d((double)({inner}))")),
                    (Ty::Int(to), Ty::Raw(_) | Ty::Null) => Ok(format!("(({})(uintptr_t)({inner}))", int_ctype(*to))),
                    (Ty::Int(to), Ty::Float(from)) => {
                        if !self.checked {
                            return Ok(format!("sg_sat_{}((double)({inner}))", int_name(*to)));
                        }
                        let loc = self.loc(expr.span);
                        Ok(format!("sg_fcast_{}((double)({inner}), {}, {loc})", int_name(*to), from == FloatTy::Float))
                    }
                    (Ty::Char, Ty::Char) => Ok(inner),
                    (Ty::Char, _) => {
                        let loc = self.loc(expr.span);
                        Ok(format!("sg_to_char((__int128)({inner}), {loc})"))
                    }
                    // The code of a character fits every type of 32 bits or more.
                    (Ty::Int(to), Ty::Char) if !self.checked || to.bits() >= 32 => Ok(format!("(({})({inner}))", int_ctype(*to))),
                    (Ty::Int(to), Ty::Char) => {
                        let (loc, temp) = (self.loc(expr.span), self.temp());
                        Ok(format!(
                            "({{ uint32_t {temp} = {inner}; if (__builtin_expect({temp} > {}u, 0)) sg_code_fail({temp}, \"{}\", {loc}); ({}){temp}; }})",
                            to.max(),
                            to.name(),
                            int_ctype(*to)
                        ))
                    }
                    (Ty::Int(to), _) => {
                        if !self.checked {
                            return Ok(format!("(({})({inner}))", int_ctype(*to)));
                        }
                        let loc = self.loc(expr.span);
                        Ok(format!("sg_cast_{}((__int128)({inner}), {loc})", int_name(*to)))
                    }
                    (to, _) => Ok(format!("(({})({inner}))", self.ctype(to, expr.span)?)),
                }
            }
            // An item of a list of borrows (1732) is, as a value, the pointer it holds; as a
            // place it stands for what that points at.
            ExprKind::Index { recv, kind: IndexKind::List, .. } if lent_item(&recv.ty) => Ok(format!("(&{})", self.lvalue(expr)?)),
            ExprKind::Index { kind: IndexKind::List | IndexKind::Map | IndexKind::Array | IndexKind::Raw, .. } => self.lvalue(expr),
            ExprKind::Unsafe(inner) => self.value(inner),
            // `(raw byte)p`: the same address, read as another pointer.
            // `(ref State)data`: the address is the borrow, or what a `read string` and a
            // `read T?` are made of.
            ExprKind::RawCast { expr: inner, .. } if expr.ty.is_borrow() => {
                let pointer = self.first(inner, head)?;
                let held = expr.ty.strip_borrow().clone();
                let ctype = self.ctype(&held, expr.span)?;
                if is_text_view(&expr.ty) {
                    return Ok(format!("sg_view(({ctype}*)({pointer}))"));
                }
                if let Some(option) = lent_option(&expr.ty) {
                    return self.lend(&format!("(({ctype}*)({pointer}))"), option, expr.span);
                }
                if is_window(&expr.ty) {
                    return Err(not_yet(expr.span, "a slice lent from an address"));
                }
                Ok(format!("(({ctype}*)({pointer}))"))
            }
            ExprKind::RawCast { expr: inner, .. } => {
                let pointer = self.first(inner, head)?;
                let ctype = self.ctype(&expr.ty, expr.span)?;
                // `(raw byte)n`: a number of the width of an address made into one.
                Ok(match inner.ty.strip_borrow() {
                    Ty::Int(_) => format!("(({ctype})(uintptr_t)({pointer}))"),
                    _ => format!("(({ctype})({pointer}))"),
                })
            }
            // `Memory.allocate<T>(n)`: zeroed memory from `calloc` (see `RAW_RUNTIME`).
            ExprKind::Allocate { args, .. } => {
                let Ty::Raw(item) = &expr.ty else { unreachable!("the checker gives a raw pointer") };
                let ctype = self.ctype(item, expr.span)?;
                let count = self.first(&args[0], head)?;
                self.made.insert("raw".to_string());
                let loc = self.loc(expr.span);
                Ok(format!("(({ctype}*)sg_raw_alloc({count}, sizeof({ctype}), _Alignof({ctype}), {}, {loc}))", c_string(&item.to_string())))
            }
            // `Memory.sizeOf<T>()`, `Memory.alignOf<T>()`: what the compiler of C has.
            // `Memory.offsetOf<T>(header.length)`: what the compiler of C has, for the machine it
            // compiles for.
            ExprKind::SizeOf { of, path, .. } if !path.is_empty() => {
                let ctype = self.ctype(of, expr.span)?;
                Ok(format!("(({})offsetof({ctype}, {}))", int_ctype(IntTy::Nint), offset_member(path)))
            }
            ExprKind::SizeOf { align, of, .. } => {
                let ctype = self.ctype(of, expr.span)?;
                Ok(format!("(({})({}({ctype})))", int_ctype(IntTy::Nint), if *align { "_Alignof" } else { "sizeof" }))
            }
            // A borrow of a list or of an array, used as a window onto all of it.
            ExprKind::AsSlice(inner) => self.window(inner),
            // A borrow or an owner of a value, used as one of an interface its type has: where
            // the value lies, and the table of its type for the interface (choice 2928).
            ExprKind::AsInterface { inner, from, interface } => {
                let to = self.ctype(&expr.ty, expr.span)?;
                match from {
                    // From an interface over this one: the table is in the table it has.
                    Ty::Interface(over) => {
                        let decl: &'a InterfaceDecl = self.interfaces[over.as_str()];
                        let place = decl.under.iter().position(|under| under == interface).expect("the checker found the interface under it");
                        let (held, value, temp) = (self.ctype(&inner.ty, inner.span)?, self.first(inner, head)?, self.temp());
                        Ok(format!("({{ {held} {temp} = {value}; ({to}){{ {temp}.at, {temp}.table->i{place} }}; }})"))
                    }
                    _ => {
                        let table = self.table(from, interface, expr.span)?;
                        let value = self.first(inner, head)?;
                        Ok(format!("(({to}){{ (void*){value}, &{table} }})"))
                    }
                }
            }
            // A new array. With braces, each item is written; with one value in parentheses,
            // every item gets it; with neither, every item is zero.
            ExprKind::Array { args, items, .. } => {
                let Ty::Array(item, _) = &expr.ty else { return Err(not_yet(expr.span, &format!("a `{}`", expr.ty))) };
                let ctype = self.ctype(&expr.ty, expr.span)?;
                match (items, args.as_slice()) {
                    (Some(items), _) => {
                        let mut parts = Vec::new();
                        let mut taking = Taking { head, handed: Vec::new() };
                        for (position, given) in items.iter().enumerate() {
                            let before = self.mark();
                            let value = self.first_as(given, item, taking.head)?;
                            parts.push(self.taken(given, value, item, before, items[position + 1..].iter().any(may_leave), &mut taking)?);
                        }
                        let (values, names) = self.in_order(parts)?;
                        let made = self.handed_over(format!("(({ctype}){{ {{ {} }} }})", values.join(", ")), &expr.ty, &taking.handed, expr.span)?;
                        Ok(sequence(&names, made))
                    }
                    // In an array of arrays every item of the innermost array gets the value
                    // (2392): a loop for each level.
                    (None, [value]) => {
                        let bottom = crate::check::innermost(item);
                        let (held, temp) = (self.ctype(bottom, expr.span)?, self.temp());
                        let value = self.first_as(value, bottom, head)?;
                        let (mut loops, mut place, mut level, mut at) = (String::new(), temp.clone(), 0, &expr.ty);
                        while let Ty::Array(inner, count) = at {
                            let _ = write!(loops, "for (int64_t {temp}i{level} = 0; {temp}i{level} < {count}; {temp}i{level}++) ");
                            let _ = write!(place, ".items[{temp}i{level}]");
                            (level, at) = (level + 1, inner);
                        }
                        Ok(format!("({{ {ctype} {temp}; {held} {temp}v = {value}; {loops}{place} = {temp}v; {temp}; }})"))
                    }
                    // Every item at its zero value, written in the shape of the struct that holds
                    // the array, each level of an array of arrays a struct of its own: a `T?`
                    // kept as a flag and a value is a struct of its own too.
                    (None, _) => {
                        let bottom = crate::check::innermost(item);
                        let mut zero = if is_option(bottom) { "{ 0 }".to_string() } else { "0".to_string() };
                        let mut at = &**item;
                        while let Ty::Array(inner, _) = at {
                            zero = format!("{{ {{ {zero} }} }}");
                            at = inner;
                        }
                        Ok(format!("(({ctype}){{ {{ {zero} }} }})"))
                    }
                }
            }
            // A new list: the items are added one after the other.
            // A new map or set: an entry is added for each item; a key written twice stops the program.
            ExprKind::Collection { items, .. } if matches!(expr.ty, Ty::Map(..) | Ty::Set(_)) => {
                let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                let name = mangle(&expr.ty).expect("it has a C type");
                let wanted: Vec<Ty> = match &expr.ty {
                    Ty::Map(key, value) => vec![(**key).clone(), (**value).clone()],
                    Ty::Set(key) => vec![(**key).clone()],
                    _ => unreachable!("matched above"),
                };
                // A key or value that owns something is kept under a name when one after it
                // can leave the function (`try`), as the values of a call are (see `taken`).
                let given: Vec<(&'a Expr, &Ty)> = items.iter().flatten().flat_map(|given| given.values.iter().zip(&wanted)).collect();
                let spans: Vec<Span> = items.iter().flatten().map(|given| given.span).collect();
                let mut parts = Vec::new();
                let mut taking = Taking { head, handed: Vec::new() };
                for (position, (value, want)) in given.iter().enumerate() {
                    let before = self.mark();
                    let written = self.first_as(value, want, taking.head)?;
                    parts.push(self.taken(value, written, want, before, given[position + 1..].iter().any(|(later, _)| may_leave(later)), &mut taking)?);
                }
                let (values, names) = self.items_in_order(parts)?;
                let mut adds = String::new();
                for (entry, span) in values.chunks(wanted.len()).zip(spans) {
                    let _ = match wanted.len() {
                        2 => write!(adds, "sg_add_{name}(&{temp}, {}, {}, {}); ", entry[0], entry[1], self.loc(span)),
                        _ => write!(adds, "sg_add_{name}(&{temp}, {}); ", entry[0]),
                    };
                }
                let made = self.handed_over(format!("({{ {ctype} {temp} = {{ 0 }}; {adds}{temp}; }})"), &expr.ty, &taking.handed, expr.span)?;
                Ok(sequence(&names, made))
            }
            // `Channel<T>(n)`: the block of the channel, with what drops an item left in it.
            ExprKind::Collection { args, .. } if matches!(expr.ty, Ty::Channel(_)) => {
                let Ty::Channel(item) = &expr.ty else { unreachable!("matched above") };
                self.ctype(&expr.ty, expr.span)?;
                let held = self.ctype(item, expr.span)?;
                let drop = self.chan_item_drop(item);
                let room = self.value_as(&args[0], &Ty::Int(IntTy::Nint))?;
                Ok(format!("sg_chan_new({room}, sizeof({held}), _Alignof({held}), {drop}, {})", self.loc(args[0].span)))
            }
            ExprKind::Collection { items, .. } => {
                let Ty::List(item) = &expr.ty else { return Err(not_yet(expr.span, &format!("a `{}`", expr.ty))) };
                let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                let name = mangle(&expr.ty).expect("it has a C type");
                // An item that owns something is kept under a name when an item after it can
                // leave the function (`try`), as the values of a call are (see `taken`).
                let given: Vec<&'a Expr> = items.iter().flatten().map(|given| &given.values[0]).collect();
                let mut parts = Vec::new();
                let mut taking = Taking { head, handed: Vec::new() };
                for (position, value) in given.iter().enumerate() {
                    let before = self.mark();
                    let written = self.first_as(value, item, taking.head)?;
                    parts.push(self.taken(value, written, item, before, given[position + 1..].iter().any(|later| may_leave(later)), &mut taking)?);
                }
                let (values, names) = self.items_in_order(parts)?;
                let adds: String = values.iter().map(|value| format!("sg_add_{name}(&{temp}, {value}); ")).collect();
                let made = self.handed_over(format!("({{ {ctype} {temp} = {{ 0 }}; {adds}{temp}; }})"), &expr.ty, &taking.handed, expr.span)?;
                Ok(sequence(&names, made))
            }
            // A byte of text and a range of it: checked in every build.
            ExprKind::Index { recv, index, kind: IndexKind::Text, .. } => {
                let before = self.mark();
                let mut text = self.view(recv)?;
                // `text[^n]` (1921): the text is found once, and its length read there.
                if from_end(index).is_some() {
                    let temp = self.temp();
                    self.pre.push(format!("sg_str {temp} = {text};"));
                    text = temp;
                }
                let mut parts = vec![self.part(recv, &Ty::Read(Box::new(Ty::Str)), text.clone(), before)];
                let before = self.mark();
                let (at, sum) = match from_end(index) {
                    Some(count) => (format!("sg_from_end({}, {text}.len, {})", self.value(count)?, self.loc(expr.span)), None),
                    None => self.index_or_sum(index)?,
                };
                parts.push(self.part(index, &index.ty, at, before));
                let (values, names) = self.in_order(parts)?;
                let loc = self.loc(expr.span);
                Ok(match sum {
                    Some(sum) => sequence(&names, format!("sg_ats({}, {}, &{sum}, {loc})", values[0], values[1])),
                    None => sequence(&names, format!("sg_at({}, {}, {loc})", values[0], values[1])),
                })
            }
            // A range of items: a window onto a part of them. The ends are checked in every build.
            ExprKind::Slice { recv, from, to } if !is_text_view(&expr.ty) => {
                let slice = flat(&expr.ty).strip_borrow().clone();
                let name = mangle(&slice).ok_or_else(|| not_yet(expr.span, &format!("the type `{slice}`")))?;
                let before = self.mark();
                let mut whole = self.window(recv)?;
                if from.is_none() && to.is_none() {
                    return Ok(whole);
                }
                // `xs[a..^n]` (1921): the window is found once, and its length read there. Its
                // type is written, so that an async function can keep it in its frame.
                if from.iter().chain(to).any(|end| from_end(end).is_some()) {
                    let (temp, ctype) = (self.temp(), self.ctype(&slice, expr.span)?);
                    self.pre.push(format!("{ctype} {temp} = {whole};"));
                    whole = temp;
                }
                let length = format!("{whole}.len");
                let mut parts = vec![self.part(recv, &expr.ty, whole, before)];
                let mut sums = Vec::new();
                for (end, may_sum) in self.range_ends(from, to) {
                    let before = self.mark();
                    let (value, sum) = match from_end(end) {
                        Some(count) => (format!("sg_bound_from_end({}, {length}, {})", self.value(count)?, self.loc(expr.span)), None),
                        None if may_sum => self.index_or_sum(end)?,
                        None => (self.value(end)?, None),
                    };
                    parts.push(self.part(end, &end.ty, value, before));
                    sums.push(sum);
                }
                let (values, names) = self.in_order(parts)?;
                let helper = match (from, to) {
                    (Some(_), Some(_)) => "cut",
                    (Some(_), None) => "after",
                    _ => "before",
                };
                let loc = self.loc(expr.span);
                if sums.iter().all(Option::is_none) {
                    return Ok(sequence(&names, format!("sg_{helper}_{name}({}, {loc})", values.join(", "))));
                }
                let sums: Vec<String> = sums.into_iter().map(|sum| sum.map_or_else(|| "NULL".to_string(), |sum| format!("&{sum}"))).collect();
                Ok(sequence(&names, format!("sg_{helper}s_{name}({}, {}, {loc})", values.join(", "), sums.join(", "))))
            }
            ExprKind::Slice { recv, from, to } => {
                let text = self.view(recv)?;
                if from.is_none() && to.is_none() {
                    return Ok(text);
                }
                // The text is named once: its length is one of the ends.
                let temp = self.temp();
                self.pre.push(format!("sg_str {temp} = {text};"));
                let mut parts = Vec::new();
                let mut sums = Vec::new();
                for (end, may_sum) in self.range_ends(from, to) {
                    let before = self.mark();
                    let (value, sum) = match from_end(end) {
                        Some(count) => (format!("sg_bound_from_end({}, {temp}.len, {})", self.value(count)?, self.loc(expr.span)), None),
                        None if may_sum => self.index_or_sum(end)?,
                        None => (self.value(end)?, None),
                    };
                    parts.push(self.part(end, &end.ty, value, before));
                    sums.push(sum.map_or_else(|| "NULL".to_string(), |sum| format!("&{sum}")));
                }
                let (values, names) = self.in_order(parts)?;
                let (from, to, sf, st) = match (from, to) {
                    (Some(_), Some(_)) => (values[0].clone(), values[1].clone(), sums[0].clone(), sums[1].clone()),
                    (Some(_), None) => (values[0].clone(), format!("{temp}.len"), sums[0].clone(), "NULL".to_string()),
                    (None, Some(_)) => ("0".to_string(), values[0].clone(), "NULL".to_string(), sums[0].clone()),
                    (None, None) => unreachable!("handled above"),
                };
                let loc = self.loc(expr.span);
                if sf == "NULL" && st == "NULL" {
                    return Ok(sequence(&names, format!("sg_slice({temp}, {from}, {to}, {loc})")));
                }
                Ok(sequence(&names, format!("sg_slices({temp}, {from}, {to}, {sf}, {st}, {loc})")))
            }
            ExprKind::StructLit { name, fields, .. } => {
                let mut parts = Vec::new();
                let decl: &'a StructDecl = self.structs[name.as_str()];
                let mut taking = Taking { head, handed: Vec::new() };
                for (position, field) in fields.iter().enumerate() {
                    let want = self.written(&decl.fields[field.index].ty)?;
                    let before = self.mark();
                    let value = self.first_as(&field.value, &want, taking.head)?;
                    let later = fields[position + 1..].iter().any(|field| may_leave(&field.value));
                    parts.push(self.taken(&field.value, value, &want, before, later, &mut taking)?);
                }
                let (values, names) = self.in_order(parts)?;
                let mut inits: Vec<String> = Vec::new();
                for (field, value) in fields.iter().zip(values) {
                    let value = match (decl.fields[field.index].bits, self.checked, self.written(&decl.fields[field.index].ty)?) {
                        (Some((width, _)), true, Ty::Int(ty)) => {
                            let loc = self.loc(field.value.span);
                            format!("({})sg_bits_{}({value}, {width}, {loc})", int_ctype(ty), if ty.signed() { "s" } else { "u" })
                        }
                        _ => value,
                    };
                    inits.push(format!(".m_{} = {value}", field.name));
                }
                let made = self.handed_over(format!("((S_{}){{ {} }})", cname(name), inits.join(", ")), &expr.ty, &taking.handed, expr.span)?;
                Ok(sequence(&names, made))
            }
            // `p with { x = 3 }`: the value of `p` in a temporary, each field written dropped
            // there and given its new value; `p` first, then the fields in the order written.
            ExprKind::With { base, fields } => {
                let Ty::Struct(name) = &expr.ty else { unreachable!("the checker gives `with` a struct") };
                let decl: &'a StructDecl = self.structs[name.as_str()];
                let mut taking = Taking { head, handed: Vec::new() };
                let before = self.mark();
                let value = self.first_as(base, &expr.ty, taking.head)?;
                let later = fields.iter().any(|field| may_leave(&field.value));
                let mut parts = vec![self.taken(base, value, &expr.ty, before, later, &mut taking)?];
                let mut wants = Vec::new();
                for (position, field) in fields.iter().enumerate() {
                    let want = self.written(&decl.fields[field.index].ty)?;
                    let before = self.mark();
                    let value = self.first_as(&field.value, &want, taking.head)?;
                    let later = fields[position + 1..].iter().any(|field| may_leave(&field.value));
                    parts.push(self.taken(&field.value, value, &want, before, later, &mut taking)?);
                    wants.push(want);
                }
                let (values, names) = self.in_order(parts)?;
                let temp = self.temp();
                let mut lines = format!("S_{} {temp} = {}; ", cname(name), values[0]);
                for ((field, value), want) in fields.iter().zip(&values[1..]).zip(&wants) {
                    let value = match (decl.fields[field.index].bits, self.checked, want) {
                        (Some((width, _)), true, Ty::Int(ty)) => {
                            let loc = self.loc(field.value.span);
                            format!("({})sg_bits_{}({value}, {width}, {loc})", int_ctype(*ty), if ty.signed() { "s" } else { "u" })
                        }
                        _ => value.clone(),
                    };
                    let place = format!("{temp}.m_{}", field.name);
                    if self.droppable(want) {
                        lines.push_str(&self.drop_of(want, &place));
                        lines.push(' ');
                    }
                    let _ = write!(lines, "{place} = {value}; ");
                }
                let made = self.handed_over(format!("({{ {lines}{temp}; }})"), &expr.ty, &taking.handed, expr.span)?;
                Ok(sequence(&names, made))
            }
            ExprKind::Await(inner) => self.await_value(inner, head, expr),
            // An async function called without `await`: a task, started at once.
            ExprKind::Call { name, args, callee: Callee::Plain, .. } if self.asyncs.contains(name.as_str()) => {
                let site = self.site(c_string(short_name(name)), expr.span);
                self.site = Some(expr.span);
                self.call(format!("a_start_{}", cname(name)), Some(site), args, head, &expr.ty)
            }
            ExprKind::Call { name, args, callee, .. } => match callee {
                // `same(a, b)`: one object, whatever it holds.
                Callee::Plain if name == "same" => {
                    let (a, _) = self.counted(&args[0])?;
                    let (b, _) = self.counted(&args[1])?;
                    Ok(format!("((void*){a} == (void*){b})"))
                }
                // `x ?? panic("...")`: the program stops, so there is no value to shape.
                Callee::Plain if name == "panic" => {
                    let before = (self.pre.len(), self.post.len());
                    let (format, values) = self.format(&args[0])?;
                    let loc = self.loc(expr.span);
                    // What the message needed is made here, where the program stops, and
                    // not before the statement; nothing is left to free.
                    let made: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
                    self.post.truncate(before.1);
                    let stop = format!("sg_panic_said({loc}, {}{values})", c_string(&format));
                    Ok(if made.is_empty() { stop } else { format!("({{ {made}{stop}; }})") })
                }
                // `x ?? exit(2)`: as `panic` above.
                Callee::Plain if name == "exit" => {
                    let before = (self.pre.len(), self.post.len());
                    let stop = self.exit(expr)?;
                    let made: String = self.pre.drain(before.0..).map(|line| format!("{line} ")).collect();
                    self.post.truncate(before.1);
                    Ok(if made.is_empty() { stop } else { format!("({{ {made}{stop}; }})") })
                }
                // `swap(ref a, ref b)`: a function of C for each type, which the C compiler puts
                // in place; the arguments go as those of any call (choices 2334-2336). The same
                // place twice is right too: `t` holds the value until it is written back.
                Callee::Plain if name == "swap" => {
                    let held = crate::check::swapped(&args[0]);
                    let ty = held.clone().unwrap_or_else(|| args[0].ty.strip_borrow().clone());
                    let swap = format!("sg_swap_{}", mangle(&ty).ok_or_else(|| not_yet(expr.span, &format!("`swap` of the type `{ty}`")))?);
                    let ctype = self.ctype(&ty, expr.span)?;
                    if self.made.insert(swap.clone()) {
                        let _ = writeln!(self.glue, "static inline void {swap}({ctype}* a, {ctype}* b) {{ {ctype} t = *a; *a = *b; *b = t; }}");
                        self.sigs.insert(swap.clone(), vec![Ty::Ref(Box::new(ty.clone())), Ty::Ref(Box::new(ty))]);
                    }
                    if held.is_none() {
                        return self.call(swap, None, args, head, &expr.ty);
                    }
                    // Two places that hold a `read` borrow: their addresses, the first taken first
                    // (choice 2601).
                    let (first, second) = (self.value(&args[0])?, self.value(&args[1])?);
                    let at = self.temp();
                    Ok(format!("({{ {ctype}* {at} = {first}; {swap}({at}, {second}); }})"))
                }
                Callee::Plain if matches!(name.as_str(), "print" | "printError" | "assert") => Err(not_yet(expr.span, &format!("`{name}` used as a value"))),
                Callee::Cancel(CancelCall::New) => {
                    self.made.insert("tasks".to_string());
                    Ok("sg_cancel_new()".to_string())
                }
                Callee::Group(GroupCall::New(limited), _) => {
                    self.made.insert("tasks".to_string());
                    let limit = match limited {
                        true => self.value_as(&args[0], &Ty::Int(IntTy::Int))?,
                        false => "0".to_string(),
                    };
                    Ok(format!("sg_tgroup_new({limited}, {limit}, {})", self.loc(expr.span)))
                }
                Callee::Plain => {
                    self.door(name, format!("f_{}", cname(name)));
                    self.call_at(expr.span, format!("f_{}", cname(name)), None, args, head, &expr.ty)
                }
                // A function of C, through the adapter `foreign_func` wrote.
                Callee::Extern => {
                    if self.clean {
                        self.renamed = Some(format!("sg_xq_{}", cname(name)));
                    }
                    self.call(format!("sg_x_{}", cname(name)), None, args, head, &expr.ty)
                }
                // One declared with `...`, through the adapter of the types of this call.
                Callee::Variadic(params) => {
                    let number = self.variadic[&crate::ffi::adapter_key(name, params)].1;
                    if self.clean {
                        self.renamed = Some(format!("sg_xq_{}_v{number}", cname(name)));
                    }
                    self.call(format!("sg_x_{}_v{number}", cname(name)), None, args, head, &expr.ty)
                }
                Callee::Static { owner, name } if self.async_methods.contains(&format!("{owner}.{name}")) => {
                    let site = self.site(c_string(name), expr.span);
                    self.site = Some(expr.span);
                    self.call(format!("a_start_{}", cname(&format!("{owner}.{name}"))), Some(site), args, head, &expr.ty)
                }
                Callee::Static { owner, name } => {
                    self.door(&format!("{owner}.{name}"), method_cname(owner, name));
                    self.call_at(expr.span, method_cname(owner, name), None, args, head, &expr.ty)
                }
                // A call through a function value kept in a variable.
                Callee::Value => {
                    let local = self.local(name);
                    let (callee, ty) = (if local.ty.is_borrow() { format!("(*{})", local.cname) } else { local.cname.clone() }, local.ty.strip_borrow().clone());
                    let Ty::Func(params, _) = ty else { return Err(not_yet(expr.span, "this call")) };
                    self.sigs.insert(callee.clone(), params);
                    self.call(callee, None, args, false, &expr.ty)
                }
                // A call through a `CFunc`: a panic if it is `null`.
                Callee::CValue(params) => {
                    let local = self.local(name);
                    let place = if local.ty.is_borrow() { format!("(*{})", local.cname) } else { local.cname.clone() };
                    let callee = self.live_c_func(&place, name, expr.span);
                    self.sigs.insert(callee.clone(), params.clone());
                    self.call(callee, None, args, false, &expr.ty)
                }
                _ => Err(not_yet(expr.span, "this call")),
            },
            ExprKind::Method { recv, name, args, callee, .. } => match callee {
                Callee::TaskRun => self.task_run(args, head, expr),
                // `Task.delay(ms)` kept as a task (one with a token is awaited in place).
                Callee::Delay(_) => {
                    let ms = self.value_as(&args[0], &Ty::Int(IntTy::Int))?;
                    let (ctype, loc) = (self.ctype(&expr.ty, expr.span)?, self.loc(expr.span));
                    Ok(format!("(({ctype})sg_delay_task_new({ms}, {loc}))"))
                }
                Callee::IoAsync(_) | Callee::SystemAsync(_) | Callee::StreamAsync(_) | Callee::NetAsync(_) => unreachable!("the checker has async input and output awaited where it is written"),
                Callee::Cancel(CancelCall::After) => {
                    self.made.insert("tasks".to_string());
                    let ms = self.value_as(&args[0], &Ty::Int(IntTy::Int))?;
                    Ok(format!("sg_cancel_after({ms}, {})", self.loc(expr.span)))
                }
                // The token is lent: a pointer to it, which is the source or NULL.
                Callee::Cancel(CancelCall::Linked) => {
                    self.made.insert("tasks".to_string());
                    let token = self.value(&args[0])?;
                    Ok(format!("sg_cancel_linked((*{token}))"))
                }
                // A source and its tokens are one block; each method looks at it through a borrow.
                Callee::Cancel(call) => {
                    // A token that a call has just made (`source.token().check()`) is dropped
                    // after the statement, as any value with no name is.
                    let mut source = match recv.is_place() || recv.ty.is_borrow() {
                        true => self.value(recv)?,
                        false => self.look(recv)?,
                    };
                    let mut ty = &recv.ty;
                    while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Shared(inner, _) = ty {
                        source = format!("(*{source})");
                        ty = inner;
                    }
                    Ok(match call {
                        CancelCall::Cancel => format!("sg_cancel_now({source})"),
                        CancelCall::CancelAfter => {
                            let ms = self.value_as(&args[0], &Ty::Int(IntTy::Int))?;
                            format!("sg_cancel_after_again({source}, {ms}, {})", self.loc(expr.span))
                        }
                        CancelCall::Token | CancelCall::Clone => format!("sg_cancel_more({source})"),
                        CancelCall::IsCancelled => format!("sg_cancelled({source})"),
                        CancelCall::CanBeCancelled => format!("({source} != NULL)"),
                        CancelCall::Check => {
                            let ctype = self.ctype(&expr.ty, expr.span)?;
                            format!("(sg_cancelled({source}) ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})")
                        }
                        CancelCall::New | CancelCall::After | CancelCall::Linked => unreachable!("functions of the type, written above"),
                    })
                }
                Callee::Chan(call, told) => self.chan_call(*call, *told, recv, args, expr),
                Callee::Group(GroupCall::Add, _) => {
                    let group = format!("(*{})", self.list_address(recv)?);
                    let grouping = self.grouping.replace(args[0].span);
                    let task = self.value(&args[0]);
                    self.grouping = grouping;
                    let task = task?;
                    Ok(format!("sg_tgroup_add({group}, &({task})->head)"))
                }
                Callee::Group(GroupCall::Count, _) => Ok(format!("sg_tgroup_count((*{}))", self.list_address(recv)?)),
                Callee::Group(..) => unreachable!("the checker has `whenRoom` and `whenAll` awaited or waited for where they are written"),
                // `group.whenRoom().wait()`, `group.whenAll().wait()`: the thread sleeps until the
                // group lets it go on; `whenAll` takes the group, and frees it after.
                Callee::Wait if matches!(&recv.kind, ExprKind::Method { callee: Callee::Group(..), .. }) => {
                    let ExprKind::Method { recv: group, args: given, callee: Callee::Group(call, told), .. } = &recv.kind else { unreachable!("just seen") };
                    let all = *call == GroupCall::WhenAll;
                    let (value, temp) = (self.group_of(group, all)?, self.temp());
                    let token = match told {
                        true => format!("(*{})", self.value(&given[0])?),
                        false => "NULL".to_string(),
                    };
                    let free = if all { format!(" sg_tgroup_free({temp});") } else { String::new() };
                    let loc = self.loc(recv.span);
                    self.pre.push(format!("sg_tgroup* {temp} = {value}; int {temp}s = sg_tgroup_block({temp}, {all}, {told}, {token}, {loc});{free}"));
                    match told {
                        true => {
                            let ctype = self.ctype(&expr.ty, expr.span)?;
                            Ok(format!("({temp}s == SG_CANCELLED ? ({ctype}){{ .tag = 1 }} : ({ctype}){{ .tag = 0 }})"))
                        }
                        false => Ok(format!("(void){temp}s")),
                    }
                }
                // `t.wait()`: the task is taken (the checker marked the move), joined and freed.
                // `Task.whenAll(tasks).wait()`, `Task.whenAny(ref tasks).wait()`: the thread
                // sleeps until the group says the tasks have ended.
                Callee::Wait if matches!(&recv.kind, ExprKind::Method { callee: Callee::WhenAll | Callee::WhenAny, .. }) => {
                    let ExprKind::Method { args: given, callee: when, .. } = &recv.kind else { unreachable!("just seen") };
                    let list_ty = given[0].ty.strip_borrow();
                    let name = mangle(list_ty).expect("a list has a C name");
                    let value = self.first(&given[0], head)?;
                    let (ctype, list) = (self.ctype(&given[0].ty, given[0].span)?, self.temp());
                    if *when == Callee::WhenAll {
                        let loc = self.loc(recv.span);
                        self.pre.push(format!("{ctype} {list} = {value}; sg_group_park_all({list}.group, {list}.len, {loc});"));
                        return Ok(format!("sg_all_{name}(&{list})"));
                    }
                    let loc = self.loc(recv.span);
                    self.pre.push(format!("{ctype} {list} = {value}; if ({list}->len == 0) sg_when_any_empty({loc});"));
                    Ok(format!("sg_any_{name}({list}, sg_group_park_any({list}->group, {loc}))"))
                }
                Callee::WhenAll | Callee::WhenAny => unreachable!("the checker has them awaited or waited for where they are written"),
                Callee::Wait => {
                    let task = self.first(recv, head)?;
                    let loc = self.loc(expr.span);
                    Ok(format!("sg_wait_{}({task}, {loc})", mangle(recv.ty.strip_borrow()).expect("a task has a C name")))
                }
                Callee::Static { owner, name } if self.async_methods.contains(&format!("{owner}.{name}")) => {
                    let site = self.site(c_string(name), expr.span);
                    self.site = Some(expr.span);
                    self.call(format!("a_start_{}", cname(&format!("{owner}.{name}"))), Some(site), args, head, &expr.ty)
                }
                Callee::Static { owner, name } => {
                    self.door(&format!("{owner}.{name}"), method_cname(owner, name));
                    self.call_at(expr.span, method_cname(owner, name), None, args, head, &expr.ty)
                }
                // `read FolderRef this`: the method borrows the owner, not what it holds (it is not
                // opened); `FolderRef this` takes an owner of its own. An async method called
                // without `await` starts as a task, with `this` in front of its arguments.
                // A call through an interface (choice 2920): the two words of the value, then
                    // the arguments, given to what finds the method in the table.
                Callee::Interface { interface, this, .. } => {
                    let held = recv.ty.strip_borrow().clone();
                    let fat_ty = Ty::Read(Box::new(Ty::Interface(interface.clone())));
                    self.ctype(&fat_ty, expr.span)?;
                    let before = self.mark();
                    let fat = match (&held, this) {
                        // `read IShape`, `ref IShape`: the two words as they are.
                        (Ty::Interface(_), _) => self.value(recv)?,
                        // `this` by value: the `IShape*` gives the value away, and what the
                        // table calls frees its block.
                        (Ty::Ptr(inner), This::Value) if matches!(**inner, Ty::Interface(_)) => self.value(recv)?,
                        (_, This::Value) => return Err(not_yet(recv.span, "a method that takes `this` called through an interface on a pointer to its owner").hint("give the owner a name first")),
                        // An `IShape*` that has a name, or is lent: read where it is, along
                        // the pointers above it.
                        _ if recv.is_place() || recv.ty.is_borrow() => {
                            let mut address = if recv.is_place() { self.address(recv)? } else { self.value(recv)? };
                            let mut ty = &held;
                            while let Some(inner) = pointee(ty) {
                                address = format!("(*{address})");
                                ty = inner;
                            }
                            format!("(*{address})")
                        }
                        // One with no name is kept until the statement ends.
                        _ => {
                            let mut place = self.look(recv)?;
                            let mut ty = &held;
                            while let Some(inner) = pointee(ty) {
                                place = format!("(*{place})");
                                ty = inner;
                            }
                            place
                        }
                    };
                    let receiver = self.part(recv, &fat_ty, fat, before);
                    self.call_with(interface_caller(interface, name), vec![receiver], args, false, &expr.ty)
                }
                Callee::Method { owner, this, whole } => {
                    let full = format!("{owner}.{name}");
                    if self.async_methods.contains(&full) {
                        let site = self.site(c_string(name), expr.span);
                        let receiver = self.method_receiver(recv, owner, *this, *whole)?;
                        self.site = Some(expr.span);
                        return self.call_with(format!("a_start_{}", cname(&full)), vec![site, receiver], args, false, &expr.ty);
                    }
                    let receiver = self.method_receiver(recv, owner, *this, *whole)?;
                    self.door(&full, method_cname(owner, name));
                    self.call_at(expr.span, method_cname(owner, name), Some(receiver), args, false, &expr.ty)
                }
                // A call through a function value kept in a field.
                Callee::FieldValue(_) => {
                    let mut place = self.look(recv)?;
                    let mut ty = recv.ty.strip_borrow();
                    while let Some(inner) = pointee(ty) {
                        place = format!("(*{place})");
                        ty = inner;
                    }
                    let Ty::Struct(owner) = ty else { return Err(not_yet(expr.span, "this call")) };
                    let decl: &'a StructDecl = self.structs[owner.as_str()];
                    let field = decl.fields.iter().find(|field| field.name == *name).expect("the checker found the field");
                    let Ty::Func(params, _) = self.written(&field.ty)? else { return Err(not_yet(expr.span, "this call")) };
                    let callee = format!("{place}.m_{name}");
                    self.sigs.insert(callee.clone(), params);
                    self.call(callee, None, args, false, &expr.ty)
                }
                Callee::CFieldValue(_, params) => {
                    let mut place = self.look(recv)?;
                    let mut ty = recv.ty.strip_borrow();
                    while let Some(inner) = pointee(ty) {
                        place = format!("(*{place})");
                        ty = inner;
                    }
                    let callee = self.live_c_func(&format!("{place}.m_{name}"), name, expr.span);
                    self.sigs.insert(callee.clone(), params.clone());
                    self.call(callee, None, args, false, &expr.ty)
                }
                // `slot.take()` leaves `null`; `slot.replace(v)` leaves `v`. Both give what was there.
                Callee::Take => {
                    let (place, ty) = self.slot(recv)?;
                    self.ctype(&ty, recv.span)?;
                    Ok(self.move_of(&ty, &place))
                }
                // `.clone()` of a `shared` value is one more owner, not a copy; before the methods
                // of what it holds, so that a `shared List<T>` does not take it for `List.clone`.
                Callee::Plain if name == "clone" && matches!(recv.ty.strip_borrow(), Ty::Shared(..)) => {
                    let (pointer, _) = self.counted(recv)?;
                    let target = self.ctype(&expr.ty, expr.span)?;
                    Ok(format!("(({target})sg_rc_share({pointer}))"))
                }
                // `x.makeUnique()`: the pointer `x` holds, when it is the only owner and nothing
                // looks at the value (`sg_rc_alone`); otherwise a copy made a `shared` value of its
                // own, put in `x` in place of the one it let go of.
                Callee::Plain if name == "makeUnique" => {
                    let (place, ty) = self.slot(recv)?;
                    let Ty::Shared(inner, _) = &ty else { unreachable!("the checker lets `makeUnique` be called on a `shared` value only") };
                    let ctype = self.ctype(&ty, recv.span)?;
                    self.made.insert("rc_alone".to_string());
                    let copy = self.copy_at(inner, "p", expr.span)?;
                    let made = if self.checked { self.loc(expr.span) } else { "NULL".to_string() };
                    let shared_name = mangle(&ty).expect("a `shared` value has a C name");
                    let drop = self.drop_of(&ty, "p");
                    let temp = self.temp();
                    Ok(format!(
                        "({{ {ctype}* {temp} = &{place}; if (!sg_rc_alone(*{temp})) {{ {ctype} p = *{temp}; *{temp} = sg_new_{shared_name}({copy}, {made}); {drop} }} *{temp}; }})"
                    ))
                }
                Callee::Replace => {
                    let (place, ty) = self.slot(recv)?;
                    let new = self.value_as(&args[0], &ty)?;
                    let (ctype, temp) = (self.ctype(&ty, recv.span)?, self.temp());
                    Ok(format!("({{ {ctype} {temp}n = {new}; {ctype} {temp} = {place}; {place} = {temp}n; {temp}; }})"))
                }
                Callee::Join => {
                    if self.made.insert("sg_join_list".to_string()) {
                        let list = self.ctype(&Ty::List(Box::new(Ty::Str)), expr.span)?;
                        let _ = writeln!(self.glue, "static sg_string sg_join_list(sg_str separator, const {list}* v) {{ return sg_join(separator, v->ptr, v->len); }}");
                        let text = Ty::Read(Box::new(Ty::Str));
                        self.sigs.insert("sg_join_list".to_string(), vec![text, Ty::Read(Box::new(Ty::List(Box::new(Ty::Str))))]);
                    }
                    self.call("sg_join_list".to_string(), None, args, false, &expr.ty)
                }
                Callee::Plain if table_behind(&recv.ty).is_some() => {
                    let (table, _) = table_behind(&recv.ty).expect("just tested");
                    let base = mangle(table).ok_or_else(|| not_yet(expr.span, &format!("the type `{table}`")))?;
                    self.ctype(table, expr.span)?;
                    let before = self.mark();
                    let address = self.list_address(recv)?;
                    let receiver = self.part(recv, &Ty::Read(Box::new(table.clone())), address, before);
                    // A table in a `shared checked` value that the method changes: lent to read
                    // while the arguments are computed, then to change (`reserved`).
                    let reserved = self.reserving.take();
                    let is_map = matches!(table, Ty::Map(..));
                    // The table, then the arguments, in order (see `in_order`): the key and the
                    // value are computed before the table is touched.
                    let mut parts = vec![receiver];
                    match (name.as_str(), &table) {
                        ("length" | "clear", _) => {}
                        ("add", Ty::Map(key, value)) | ("getOrAdd", Ty::Map(key, value)) => {
                            let first = match name.as_str() {
                                "add" => {
                                    let before = self.mark();
                                    let written = self.value_as(&args[0], key)?;
                                    self.part(&args[0], key, written, before)
                                }
                                _ => self.key_part(table, &args[0])?,
                            };
                            parts.push(first);
                            let before = self.mark();
                            let written = self.value_as(&args[1], value)?;
                            parts.push(self.part(&args[1], value, written, before));
                        }
                        ("add", Ty::Set(key)) => {
                            let before = self.mark();
                            let written = self.value_as(&args[0], key)?;
                            parts.push(self.part(&args[0], key, written, before));
                        }
                        _ => parts.push(self.key_part(table, &args[0])?),
                    }
                    let (mut values, names) = self.in_order(parts)?;
                    let address = values.remove(0);
                    let called = match (name.as_str(), is_map) {
                        ("length", _) => return Ok(format!("{address}->len")),
                        ("clear", _) => return Ok(format!("sg_clear_{base}({address})")),
                        ("contains", _) => format!("sg_contains_{base}({address}, {})", values[0]),
                        ("add", true) => {
                            let loc = self.loc(expr.span);
                            self.reserved(reserved, &format!("sg_add_{base}"), vec![address, values[0].clone(), values[1].clone(), loc])
                        }
                        ("add", false) => self.reserved(reserved, &format!("sg_add_{base}"), vec![address, values[0].clone()]),
                        ("remove", false) => self.reserved(reserved, &format!("sg_remove_{base}"), vec![address, values[0].clone()]),
                        ("remove", true) => {
                            let helper = self.table_helper(table, "remove", expr.span)?;
                            self.reserved(reserved, &helper, vec![address, values[0].clone()])
                        }
                        // A look at a value that may not be there; see `get` of a list.
                        ("get", true) => {
                            let Ty::Map(_, value) = &table else { unreachable!("it is a map") };
                            let helper = self.table_helper(table, "get", expr.span)?;
                            let called = sequence(&names, format!("{helper}({address}, {})", values[0]));
                            if is_option(&Ty::Nullable(value.clone())) {
                                return Ok(called);
                            }
                            let (ctype, temp) = (self.ctype(&Ty::Nullable(value.clone()), expr.span)?, self.temp());
                            self.pre.push(format!("{ctype} {temp} = {called};"));
                            return Ok(format!("(&{temp})"));
                        }
                        ("getOrAdd", true) => {
                            let helper = self.table_helper(table, "getOrAdd", expr.span)?;
                            self.reserved(reserved, &helper, vec![address, values[0].clone(), values[1].clone()])
                        }
                        _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                    };
                    Ok(sequence(&names, called))
                }
                // The items of a window copied over those of a list, an array or a window.
                Callee::Plain if name == "copyFrom" && (list_behind(&recv.ty).is_some() || items_behind(&recv.ty).is_some()) => {
                    let item = match list_behind(&recv.ty) {
                        Some((Ty::List(item), _)) => item.clone(),
                        _ => match items_behind(&recv.ty) {
                            Some(Ty::Array(item, _) | Ty::Slice(item)) => item.clone(),
                            _ => unreachable!("just tested"),
                        },
                    };
                    let slice = Ty::Slice(item);
                    self.ctype(&slice, expr.span)?;
                    let helper = self.window_helper(&slice, "copyFrom", expr.span)?;
                    let loc = self.loc(expr.span);
                    let at = Part { ctype: "const char*".to_string(), value: loc, effect: Effect::Reads, settled: true, pre: (self.pre.len(), self.pre.len()), leaves: false, span: expr.span, owns: None };
                    let before = self.mark();
                    let window = self.window(recv)?;
                    let receiver = self.part(recv, &Ty::Ref(Box::new(slice.clone())), window, before);
                    self.call_with(helper, vec![at, receiver], args, false, &Ty::Void)
                }
                // The order of a named function (2438-2440), on a list, an array or a window,
                // each through the window of its items.
                Callee::Plain if matches!(name.as_str(), "sortBy" | "binarySearchBy" | "lowerBoundBy" | "upperBoundBy") && (list_behind(&recv.ty).is_some() || items_behind(&recv.ty).is_some()) => {
                    let item = match list_behind(&recv.ty) {
                        Some((Ty::List(item), _)) => item.clone(),
                        _ => match items_behind(&recv.ty) {
                            Some(Ty::Array(item, _) | Ty::Slice(item)) => item.clone(),
                            _ => unreachable!("just tested"),
                        },
                    };
                    let slice = Ty::Slice(item);
                    self.ctype(&slice, expr.span)?;
                    let func = &args[args.len() - 1];
                    let func_ty = func.ty.strip_borrow().clone();
                    let before = self.mark();
                    let window = self.window(recv)?;
                    if name == "sortBy" {
                        let named = match &func.kind {
                            ExprKind::FuncRef(named) => Some(named.as_str()),
                            _ => None,
                        };
                        let helper = self.sort_by_helper(&slice, &func_ty, named, expr.span)?;
                        let receiver = self.part(recv, &Ty::Ref(Box::new(slice.clone())), window, before);
                        let given: &'a [Expr] = if named.is_some() { &[] } else { args };
                        return self.call(helper, Some(receiver), given, false, &Ty::Void);
                    }
                    let helper = self.bound_by_helper(&slice, &func_ty, name, expr.span)?;
                    let receiver = self.part(recv, &Ty::Read(Box::new(slice.clone())), window, before);
                    let called = self.call(helper, Some(receiver), args, false, &Ty::Int(IntTy::Nint))?;
                    match name.as_str() {
                        "binarySearchBy" => {
                            let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                            Ok(format!("({{ int64_t {temp} = {called}; (({ctype}){{ {temp} >= 0, {temp} }}); }})"))
                        }
                        _ => Ok(called),
                    }
                }
                // The searches in items that are in order, on a list, an array or a window,
                // each through the window of its items.
                Callee::Plain if matches!(name.as_str(), "binarySearch" | "lowerBound" | "upperBound") && (list_behind(&recv.ty).is_some() || items_behind(&recv.ty).is_some()) => {
                    let item = match list_behind(&recv.ty) {
                        Some((Ty::List(item), _)) => item.clone(),
                        _ => match items_behind(&recv.ty) {
                            Some(Ty::Array(item, _) | Ty::Slice(item)) => item.clone(),
                            _ => unreachable!("just tested"),
                        },
                    };
                    let slice = Ty::Slice(item.clone());
                    self.ctype(&slice, expr.span)?;
                    let helper = self.window_helper(&slice, name, expr.span)?;
                    let before = self.mark();
                    let window = self.window(recv)?;
                    let receiver = self.part(recv, &Ty::Read(Box::new(slice.clone())), window, before);
                    let called = if matches!(*item, Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Str | Ty::Read(_)) {
                        self.call(helper, Some(receiver), args, false, &Ty::Int(IntTy::Nint))?
                    } else {
                        self.by_pointer(&helper, receiver, &args[0], &item)?
                    };
                    match name.as_str() {
                        "binarySearch" => {
                            let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                            Ok(format!("({{ int64_t {temp} = {called}; (({ctype}){{ {temp} >= 0, {temp} }}); }})"))
                        }
                        _ => Ok(called),
                    }
                }
                Callee::Plain if list_behind(&recv.ty).is_some() && name == "indexOf" && is_byte_run(&args[0].ty) => self.find_run(recv, args, expr),
                Callee::Plain if list_behind(&recv.ty).is_some() => {
                    let (list, _) = list_behind(&recv.ty).expect("just tested");
                    let base = mangle(list).ok_or_else(|| not_yet(expr.span, &format!("the type `{list}`")))?;
                    self.ctype(list, expr.span)?;
                    let helper = match name.as_str() {
                        "length" => return Ok(format!("{}->len", self.list_address(recv)?)),
                        "add" | "reverse" | "clear" => format!("sg_{name}_{base}"),
                        "get" => self.list_helper(list, "get", expr.span)?,
                        "removeLast" => self.list_helper(list, "pop", expr.span)?,
                        "indexOf" | "contains" => self.list_helper(list, "index", expr.span)?,
                        "sort" => self.list_helper(list, "sort", expr.span)?,
                        "addAll" => self.list_helper(list, "addAll", expr.span)?,
                        _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                    };
                    let before = self.mark();
                    let address = self.list_address(recv)?;
                    let Ty::List(item) = &list else { unreachable!("it is a list") };
                    let by_pointer = matches!(name.as_str(), "indexOf" | "contains") && !matches!(**item, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str | Ty::Read(_));
                    let receiver = self.part(recv, &Ty::Read(Box::new(list.clone())), address, before);
                    let called = if by_pointer {
                        self.by_pointer(&helper, receiver, &args[0], item)?
                    } else {
                        self.call(helper, Some(receiver), args, false, &expr.ty)?
                    };
                    match name.as_str() {
                        // A look at an item that may not be there: it is kept beside the
                        // statement, and what is given is a pointer to it. The list still
                        // owns the item, so this copy of it is never dropped.
                        "get" => {
                            let Ty::List(item) = &list else { unreachable!("it is a list") };
                            if is_option(&Ty::Nullable(item.clone())) {
                                return Ok(called);
                            }
                            let (ctype, temp) = (self.ctype(&Ty::Nullable(item.clone()), expr.span)?, self.temp());
                            self.pre.push(format!("{ctype} {temp} = {called};"));
                            Ok(format!("(&{temp})"))
                        }
                        "indexOf" => {
                            let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                            Ok(format!("({{ int64_t {temp} = {called}; (({ctype}){{ {temp} >= 0, {temp} }}); }})"))
                        }
                        "contains" => Ok(format!("({called} >= 0)")),
                        _ => Ok(called),
                    }
                }
                // An array and a window have the methods of a list that only look.
                Callee::Plain if items_behind(&recv.ty).is_some() && name == "indexOf" && is_byte_run(&args[0].ty) => self.find_run(recv, args, expr),
                Callee::Plain if items_behind(&recv.ty).is_some() => {
                    let items = items_behind(&recv.ty).expect("just tested").clone();
                    let (Ty::Array(item, _) | Ty::Slice(item)) = &items else { unreachable!("it is an array or a slice") };
                    let slice = Ty::Slice(item.clone());
                    self.ctype(&slice, expr.span)?;
                    let helper = match (name.as_str(), &items) {
                        // The length of an array is part of its type. The array is named all the
                        // same, so that a variable read only for its length is not unused in C.
                        ("length", Ty::Array(_, length)) if self.effect(recv) == Effect::Reads => {
                            let seen = self.value(recv)?;
                            return Ok(format!("((void)({seen}), (int64_t){length})"));
                        }
                        ("length", _) => return Ok(format!("{}.len", self.window(recv)?)),
                        ("get", _) => self.window_helper(&slice, "get", expr.span)?,
                        ("indexOf" | "contains", _) => self.window_helper(&slice, "index", expr.span)?,
                        ("sort" | "reverse", _) => self.window_helper(&slice, name, expr.span)?,
                        _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                    };
                    let before = self.mark();
                    let window = self.window(recv)?;
                    let by_pointer = matches!(name.as_str(), "indexOf" | "contains") && !matches!(**item, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str | Ty::Read(_));
                    let receiver = self.part(recv, &Ty::Read(Box::new(slice.clone())), window, before);
                    let called = if by_pointer {
                        self.by_pointer(&helper, receiver, &args[0], item)?
                    } else {
                        self.call(helper, Some(receiver), args, false, &expr.ty)?
                    };
                    match name.as_str() {
                        // See `get` of a list.
                        "get" if is_option(&Ty::Nullable(item.clone())) => Ok(called),
                        "get" => {
                            let (ctype, temp) = (self.ctype(&Ty::Nullable(item.clone()), expr.span)?, self.temp());
                            self.pre.push(format!("{ctype} {temp} = {called};"));
                            Ok(format!("(&{temp})"))
                        }
                        "indexOf" => {
                            let (ctype, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                            Ok(format!("({{ int64_t {temp} = {called}; (({ctype}){{ {temp} >= 0, {temp} }}); }})"))
                        }
                        "contains" => Ok(format!("({called} >= 0)")),
                        _ => Ok(called),
                    }
                }
                // `List<T>.repeat(item, n)`: one block of `n` items; zeroed by `calloc` when the
                // item's bytes are all zero, which gives fresh pages without writing them (1648).
                Callee::ListRepeat => {
                    let Ty::List(item) = &expr.ty else { unreachable!("the checker makes it a list") };
                    let name = mangle(&expr.ty).ok_or_else(|| not_yet(expr.span, &format!("`{}.repeat`", expr.ty)))?;
                    let helper = format!("sg_repeat_{name}");
                    let (list_c, held) = (self.ctype(&expr.ty, expr.span)?, self.ctype(item, expr.span)?);
                    if self.made.insert(helper.clone()) {
                        let _ = writeln!(
                            self.glue,
                            "static {list_c} {helper}({held} item, int64_t count, const char* loc) {{ {list_c} v = {{ 0 }}; \
                             if (__builtin_expect(count < 0, 0)) sg_panic_line(loc, \"a list cannot have %lld items\", (long long)count); \
                             if (count == 0) return v; \
                             if ((uint64_t)count > PTRDIFF_MAX / sizeof({held})) sg_panic_line(loc, \"there is no memory for a list of %lld items\", (long long)count); \
                             static const {held} zero; \
                             if (_Alignof({held}) <= 16 && memcmp(&item, &zero, sizeof item) == 0) v.ptr = calloc((size_t)count, sizeof({held})); \
                             else {{ v.ptr = sg_alloc((size_t)count * sizeof({held}), _Alignof({held})); if (v.ptr) for (int64_t i = 0; i < count; i++) v.ptr[i] = item; }} \
                             if (!v.ptr) sg_panic_line(loc, \"there is no memory for a list of %lld items\", (long long)count); \
                             v.len = count; v.cap = count; return v; }}"
                        );
                    }
                    let given = self.value_as(&args[0], item)?;
                    let count = self.value_as(&args[1], &Ty::Int(IntTy::Nint))?;
                    let loc = self.loc(expr.span);
                    Ok(format!("{helper}({given}, {count}, {loc})"))
                }
                // `List<T>.withCapacity(n)`: an empty list whose block holds `n` items (1652).
                Callee::ListWithCapacity => {
                    let Ty::List(item) = &expr.ty else { unreachable!("the checker makes it a list") };
                    let name = mangle(&expr.ty).ok_or_else(|| not_yet(expr.span, &format!("`{}.withCapacity`", expr.ty)))?;
                    let helper = format!("sg_capacity_{name}");
                    let (list_c, held) = (self.ctype(&expr.ty, expr.span)?, self.ctype(item, expr.span)?);
                    if self.made.insert(helper.clone()) {
                        let _ = writeln!(
                            self.glue,
                            "static {list_c} {helper}(int64_t count, const char* loc) {{ {list_c} v = {{ 0 }}; \
                             if (__builtin_expect(count < 0, 0)) sg_panic_line(loc, \"the capacity of a list cannot be negative: %lld\", (long long)count); \
                             if (count == 0) return v; \
                             if ((uint64_t)count > PTRDIFF_MAX / sizeof({held})) sg_panic_line(loc, \"there is no memory for a list of %lld items\", (long long)count); \
                             v.ptr = sg_alloc((size_t)count * sizeof({held}), _Alignof({held})); \
                             if (!v.ptr) sg_panic_line(loc, \"there is no memory for a list of %lld items\", (long long)count); \
                             v.cap = count; return v; }}"
                        );
                    }
                    let count = self.value_as(&args[0], &Ty::Int(IntTy::Nint))?;
                    let loc = self.loc(expr.span);
                    Ok(format!("{helper}({count}, {loc})"))
                }
                // `string.withCapacity(n)`: a block of `n` bytes, or a panic that says why not.
                Callee::WithCapacity => {
                    let room = self.value_as(&args[0], &Ty::Int(IntTy::Nint))?;
                    let loc = self.loc(expr.span);
                    Ok(format!("sg_with_capacity({room}, {loc})"))
                }
                // `string.fromUtf8(bytes)`: the bytes are looked at as text where they are, if
                // they are text; otherwise the error says where the first bad byte lies.
                Callee::FromUtf8 => {
                    let bytes = Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
                    let (given, gives) = (self.ctype(&bytes, expr.span)?, self.ctype(&expr.ty, expr.span)?);
                    if self.made.insert("sg_from_utf8".to_string()) {
                        let _ = writeln!(
                            self.glue,
                            "static {gives} sg_from_utf8({given} bytes) {{ int64_t bad = sg_utf8_bad(bytes.ptr, bytes.len); \
                             if (bad < 0) return ({gives}){{ .tag = 0, .u.v0 = {{ (sg_str){{ bytes.ptr, bytes.len }} }} }}; \
                             return ({gives}){{ .tag = 1, .u.v1 = {{ (S_3std_TextError){{ .m_position = bad }} }} }}; }}"
                        );
                        self.sigs.insert("sg_from_utf8".to_string(), vec![bytes]);
                    }
                    self.call("sg_from_utf8".to_string(), None, args, head, &expr.ty)
                }
                // `CString.from(text)`: the bytes and a zero byte, from `malloc`; a zero byte in
                // the text is the error, at its position.
                Callee::ToCString => {
                    let text = Ty::Read(Box::new(Ty::Str));
                    let (given, gives) = (self.ctype(&text, expr.span)?, self.ctype(&expr.ty, expr.span)?);
                    if self.made.insert("sg_to_cstring".to_string()) {
                        let _ = writeln!(
                            self.glue,
                            "static {gives} sg_to_cstring({given} text) {{ const uint8_t* zero = text.len ? memchr(text.ptr, 0, (size_t)text.len) : NULL; \
                             if (zero) return ({gives}){{ .tag = 1, .u.v1 = {{ (S_3std_TextError){{ .m_position = zero - text.ptr }} }} }}; \
                             uint8_t* bytes = malloc((size_t)text.len + 1); if (!bytes) abort(); \
                             if (text.len) memcpy(bytes, text.ptr, (size_t)text.len); bytes[text.len] = 0; \
                             return ({gives}){{ .tag = 0, .u.v0 = {{ bytes }} }}; }}"
                        );
                        self.sigs.insert("sg_to_cstring".to_string(), vec![text]);
                    }
                    self.call("sg_to_cstring".to_string(), None, args, head, &expr.ty)
                }
                // `string.fromCString(p)`: the bytes up to the zero byte, checked and copied.
                Callee::FromCString => {
                    let gives = self.ctype(&expr.ty, expr.span)?;
                    if self.made.insert("sg_from_cstring".to_string()) {
                        let _ = writeln!(
                            self.glue,
                            "static {gives} sg_from_cstring(const void* p) {{ int64_t n = (int64_t)strlen((const char*)p); int64_t bad = sg_utf8_bad((const uint8_t*)p, n); \
                             if (bad >= 0) return ({gives}){{ .tag = 1, .u.v1 = {{ (S_3std_TextError){{ .m_position = bad }} }} }}; \
                             return ({gives}){{ .tag = 0, .u.v0 = {{ sg_clone((sg_str){{ (const uint8_t*)p, n }}) }} }}; }}"
                        );
                    }
                    let pointer = self.first(&args[0], head)?;
                    // A lent `CString` is the address of one, which holds the bytes.
                    match args[0].ty.strip_borrow() {
                        Ty::CString => Ok(format!("sg_from_cstring(*{pointer})")),
                        _ => Ok(format!("sg_from_cstring({pointer})")),
                    }
                }
                // `buffer.pointer()`, an argument of a C function: where the items are.
                Callee::Pointer => {
                    let mut place = self.value(recv)?;
                    let mut ty = &recv.ty;
                    while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) = ty {
                        if matches!(**inner, Ty::Slice(_)) {
                            ty = inner;
                            break;
                        }
                        place = format!("(*{place})");
                        ty = inner;
                    }
                    let Ty::Raw(item) = &expr.ty else { unreachable!("`pointer()` gives a raw pointer") };
                    let ctype = self.ctype(item, expr.span)?;
                    Ok(match ty {
                        Ty::Array(..) => format!("(({ctype}*){place}.items)"),
                        _ => format!("(({ctype}*){place}.ptr)"),
                    })
                }
                Callee::Extern | Callee::Variadic(_) => unreachable!("a function of C is called by its name"),
                Callee::Io(call) => self.io(*call, args, head, expr),
                Callee::System(call) => self.system(*call, args, head, expr),
                // `Memory.free(p)` is C's `free`; `Memory.copy` is `memmove` behind a test of the count.
                // A block aligned beyond 16 bytes is given back as it was made (`sg_alloc`).
                Callee::Memory(MemoryCall::Free) => {
                    let pointer = self.first(&args[0], head)?;
                    match args[0].ty.strip_borrow() {
                        Ty::Raw(item) if **item != Ty::Void => {
                            let ctype = self.ctype(item, expr.span)?;
                            Ok(format!("(_Alignof({ctype}) > 16 ? sg_raw_aligned_free({pointer}) : sg_libc_free({pointer}))"))
                        }
                        _ => Ok(format!("sg_libc_free({pointer})")),
                    }
                }
                Callee::Atomic { op, order, failure } => self.atomic(*op, *order, *failure, recv, args, head, expr),
                // `Memory.readVolatile(p[i].status)`: the place, read through a `volatile`
                // pointer, so that C reads it once, where it is written.
                Callee::Memory(MemoryCall::ReadVolatile) => {
                    let ctype = self.ctype(&args[0].ty, expr.span)?;
                    self.head = head;
                    let place = self.lvalue(&args[0]);
                    self.head = false;
                    Ok(format!("(*(volatile {ctype}*)&{})", place?))
                }
                Callee::Memory(MemoryCall::WriteVolatile) => {
                    let ctype = self.ctype(&args[0].ty, expr.span)?;
                    // The value first, then the place, as for any write.
                    let before = self.mark();
                    let value = self.first_as(&args[1], &args[0].ty, head)?;
                    let part = self.part(&args[1], &args[0].ty, value, before);
                    let (values, names) = self.in_order(vec![part])?;
                    let place = self.lvalue(&args[0])?;
                    Ok(sequence(&names, format!("(void)(*(volatile {ctype}*)&{place} = {})", values[0])))
                }
                // `Memory.readUnaligned(p)` and `Memory.writeUnaligned(p, value)`: the bytes, copied.
                Callee::Memory(call @ (MemoryCall::ReadUnaligned | MemoryCall::WriteUnaligned)) => {
                    let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives a raw pointer") };
                    let ctype = self.ctype(item, expr.span)?;
                    let mut parts = Vec::new();
                    let mut head = head;
                    for arg in args {
                        let before = self.mark();
                        let value = self.first(arg, head)?;
                        head = false;
                        parts.push(self.part(arg, &arg.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    let temp = self.temp();
                    Ok(sequence(&names, match call {
                        MemoryCall::ReadUnaligned => format!("({{ {ctype} {temp}; memcpy(&{temp}, (const unsigned char*)({}), sizeof {temp}); {temp}; }})", values[0]),
                        _ => format!("({{ {ctype} {temp} = {}; memcpy((unsigned char*)({}), &{temp}, sizeof {temp}); }})", values[1], values[0]),
                    }))
                }
                // `errno` as C has it: nothing of the runtime runs between a call of C and the
                // statements after it that changes it.
                // On Linux and macOS the system's last error is `errno` too.
                Callee::Memory(MemoryCall::Errno) => Ok("((int32_t)errno)".to_string()),
                Callee::Memory(MemoryCall::LastError) => Ok("SG_LAST_ERROR()".to_string()),
                // The address of the value where it lies.
                Callee::Memory(MemoryCall::AddressOf) => Ok(format!("((void*)({}))", self.value(&args[0])?)),
                Callee::Memory(MemoryCall::SetErrno) => Ok(format!("(void)(errno = (int)({}))", self.first(&args[0], head)?)),
                Callee::Memory(MemoryCall::SetLastError) => Ok(format!("SG_SET_LAST_ERROR({})", self.first(&args[0], head)?)),
                // A number of `errno` is the system's code on Linux and macOS.
                Callee::Memory(MemoryCall::IoErrorOf | MemoryCall::IoErrorOfErrno) => {
                    self.io_error(expr.span)?;
                    if self.made.insert("sg_io_from_code".to_string()) {
                        let error_c = self.ctype(&Ty::Enum("std.IoError".to_string()), expr.span)?;
                        // The runtime's own codes are below 0; a number there is kept as it is.
                        let _ = writeln!(self.glue, "static {error_c} sg_io_from_code(int32_t code) {{ return code < 0 ? ({error_c}){{ .tag = 5, .u.v5 = {{ code }} }} : sg_io_error(code); }}");
                    }
                    Ok(format!("sg_io_from_code({})", self.first(&args[0], head)?))
                }
                // Known when the program is built; without an operating system, none of them.
                Callee::Os(os) => Ok(self.runs_on(*os).to_string()),
                Callee::ProcessorCount => {
                    self.made.insert("processors".to_string());
                    Ok("sg_processor_count()".to_string())
                }
                Callee::Clock(ClockCall::OffsetAt) => {
                    self.made.insert("clock".to_string());
                    Ok(format!("sg_local_offset({})", self.first(&args[0], head)?))
                }
                Callee::Clock(call) => {
                    self.made.insert("clock".to_string());
                    Ok(match call {
                        ClockCall::Wall => "sg_clock(CLOCK_REALTIME)",
                        ClockCall::WallSeconds => "sg_wall_seconds()",
                        _ => "sg_monotonic()",
                    }
                    .to_string())
                }
                // `Entropy.fill(ref bytes)`: the system's random bytes into the slice.
                Callee::Entropy => {
                    let want = Ty::Ref(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
                    let before = self.mark();
                    let value = self.first_as(&args[0], &want, head)?;
                    let part = self.part(&args[0], &want, value, before);
                    let (values, names) = self.in_order(vec![part])?;
                    let loc = self.loc(expr.span);
                    let temp = self.temp();
                    Ok(sequence(&names, format!("({{ __auto_type {temp} = {}; sg_entropy({temp}.ptr, {temp}.len, {loc}); }})", values[0])))
                }
                // `Memory.zeroSecurely(ref key)`: zeros over the window, kept by the C compiler.
                Callee::Memory(MemoryCall::ZeroSecurely) => {
                    let Ty::Ref(slice) = &args[0].ty else { unreachable!("the checker gives `zeroSecurely` a `ref T[]`") };
                    let Ty::Slice(item) = &**slice else { unreachable!("the checker gives `zeroSecurely` a `ref T[]`") };
                    let ctype = self.ctype(item, expr.span)?;
                    let want = args[0].ty.clone();
                    let before = self.mark();
                    let value = self.first_as(&args[0], &want, head)?;
                    let part = self.part(&args[0], &want, value, before);
                    let (values, names) = self.in_order(vec![part])?;
                    let temp = self.temp();
                    Ok(sequence(&names, format!("({{ __auto_type {temp} = {}; sg_zero_secure({temp}.ptr, (size_t){temp}.len * sizeof({ctype})); }})", values[0])))
                }
                Callee::Memory(MemoryCall::Copy) => {
                    let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.copy` raw pointers") };
                    let ctype = self.ctype(item, expr.span)?;
                    let mut parts = Vec::new();
                    let mut head = head;
                    for arg in args {
                        let before = self.mark();
                        let value = self.first(arg, head)?;
                        head = false;
                        parts.push(self.part(arg, &arg.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    self.made.insert("raw".to_string());
                    let loc = self.loc(expr.span);
                    let align = if self.checked { format!("_Alignof({ctype})") } else { "1".to_string() };
                    let name = c_string(&item.to_string());
                    Ok(sequence(&names, format!("sg_raw_copy({}, {}, {}, sizeof({ctype}), {align}, {name}, {loc})", values[0], values[1], values[2])))
                }
                // `Memory.reallocate(p, old, new)`: C's `realloc` behind the tests `Memory.allocate`
                // makes, and the new items zeroed (`sg_raw_realloc`).
                Callee::Memory(MemoryCall::Reallocate) => {
                    let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.reallocate` a raw pointer") };
                    let ctype = self.ctype(item, expr.span)?;
                    let mut parts = Vec::new();
                    let mut head = head;
                    for arg in args {
                        let before = self.mark();
                        let value = self.first(arg, head)?;
                        head = false;
                        parts.push(self.part(arg, &arg.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    self.made.insert("raw".to_string());
                    let loc = self.loc(expr.span);
                    let name = c_string(&item.to_string());
                    Ok(sequence(&names, format!("(({ctype}*)sg_raw_realloc({}, {}, {}, sizeof({ctype}), _Alignof({ctype}), {name}, {loc}))", values[0], values[1], values[2])))
                }
                // `Memory.view(p, n)`: the pointer and the count, after the count is checked.
                Callee::Memory(call @ (MemoryCall::View | MemoryCall::ViewRef)) => {
                    let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.view` a raw pointer") };
                    let named = if *call == MemoryCall::View { "\"Memory.view\"" } else { "\"Memory.viewRef\"" };
                    let ctype = self.ctype(item, expr.span)?;
                    let window = self.ctype(&expr.ty, expr.span)?;
                    let mut parts = Vec::new();
                    let mut head = head;
                    for arg in args {
                        let before = self.mark();
                        let value = self.first(arg, head)?;
                        head = false;
                        parts.push(self.part(arg, &arg.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    self.made.insert("raw".to_string());
                    let loc = self.loc(expr.span);
                    let temp = self.temp();
                    let align = if self.checked { format!("_Alignof({ctype})") } else { "1".to_string() };
                    let name = c_string(&item.to_string());
                    Ok(sequence(&names, format!("({{ {ctype}* {temp} = {}; int64_t {temp}n = sg_raw_view({temp}, {}, {align}, {named}, {name}, {loc}); ({window}){{ {temp}, {temp}n }}; }})", values[0], values[1])))
                }
                Callee::Stream(call) => self.stream(*call, recv, args, head, expr),
                Callee::Net(call) => self.net(*call, recv, args, head, expr),
                // `ulong.fromLittleEndian(bytes)`: the count is checked, then the bytes are one
                // load. Where the window was cut with a constant width just before, the C
                // compiler sees that the check never fails.
                // `Header.fromBytes(bytes)`: the count is checked, then the bytes are copied.
                // `Block.fromValue(n)`: one test of the ends when the numbers follow each other,
                // a `switch` when they do not.
                Callee::FromValue(owner) => {
                    let decl = self.enums[owner.as_str()];
                    let (numbers, _) = decl.numbers.expect("the checker gives `fromValue` only to an enum with numbers");
                    let fname = format!("sg_from_value_{}", cname(owner));
                    let option = self.ctype(&Ty::Nullable(Box::new(Ty::Enum(owner.clone()))), expr.span)?;
                    if self.made.insert(fname.clone()) {
                        let mut sorted = crate::check::variant_numbers(decl, self.consts);
                        sorted.sort();
                        let (low, high) = (sorted[0], sorted[sorted.len() - 1]);
                        let found = "{ r.has = true; r.value.tag = v; }";
                        let test = match sorted.windows(2).all(|pair| pair[1] == pair[0] + 1) {
                            // A set of flags: every bit of the number is a flag, or there is none.
                            _ if decl.flags.is_some() => {
                                let all = crate::check::flag_bits(decl, self.consts);
                                format!("if ((v & ({})~{}) == 0) {found}", int_ctype(numbers), int_literal(all, numbers))
                            }
                            true => {
                                let mut ends = Vec::new();
                                if low > numbers.min() {
                                    ends.push(format!("v >= {}", int_literal(low, numbers)));
                                }
                                if high < numbers.max() {
                                    ends.push(format!("v <= {}", int_literal(high, numbers)));
                                }
                                match ends.is_empty() {
                                    true => found.to_string(),
                                    false => format!("if ({}) {found}", ends.join(" && ")),
                                }
                            }
                            false => {
                                let cases: String = sorted.iter().map(|number| format!("case {}: ", int_literal(*number, numbers))).collect();
                                format!("switch (v) {{ {cases}{found} break; default: break; }}")
                            }
                        };
                        let _ = writeln!(self.glue, "static inline {option} {fname}({} v) {{ {option} r = {{ 0 }}; {test} return r; }}", int_ctype(numbers));
                    }
                    let value = self.value_as(&args[0], &Ty::Int(numbers))?;
                    Ok(format!("{fname}({value})"))
                }
                Callee::StructFromBytes(owner) => {
                    let ty = Ty::Struct(owner.clone());
                    let fname = format!("sg_from_bytes_{}", cname(owner));
                    let bytes = Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
                    let (given, held) = (self.ctype(&bytes, expr.span)?, self.ctype(&ty, expr.span)?);
                    if self.made.insert(fname.clone()) {
                        let what = c_string(&format!("{}.fromBytes", short_name(owner)));
                        let _ = writeln!(
                            self.glue,
                            "static inline {held} {fname}({given} bytes, const char* loc) {{ \
                             if (__builtin_expect(bytes.len != (int64_t)sizeof({held}), 0)) sg_bytes_fail({what}, (int64_t)sizeof({held}), bytes.len, loc); \
                             {held} v; memcpy(&v, bytes.ptr, sizeof v); return v; }}"
                        );
                    }
                    let value = self.value_as(&args[0], &bytes)?;
                    let loc = self.loc(expr.span);
                    Ok(format!("{fname}({value}, {loc})"))
                }
                // `double.fromBits(bits)`: the bits moved over, which the C compiler does in a register.
                Callee::FloatFromBits(ty) => {
                    let (fname, float, int) = match ty {
                        FloatTy::Float => ("sg_float_from_bits", "float", "uint32_t"),
                        FloatTy::Double => ("sg_double_from_bits", "double", "uint64_t"),
                    };
                    if self.made.insert(fname.to_string()) {
                        let _ = writeln!(self.glue, "static inline {float} {fname}({int} bits) {{ {float} v; memcpy(&v, &bits, sizeof v); return v; }}");
                    }
                    let value = self.value(&args[0])?;
                    Ok(format!("{fname}({value})"))
                }
                Callee::FromBytes { ty, big } => {
                    let (bits, size) = (ty.bits(), ty.bits() / 8);
                    let fname = format!("sg_from_{}_{}", if *big { "be" } else { "le" }, int_name(*ty));
                    let bytes = Ty::Read(Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::Byte)))));
                    let (given, int) = (self.ctype(&bytes, expr.span)?, int_ctype(*ty));
                    if self.made.insert(fname.clone()) {
                        let order = if *big { "BE" } else { "LE" };
                        let what = c_string(&format!("{}.{name}", ty.name()));
                        let _ = writeln!(
                            self.glue,
                            "static inline {int} {fname}({given} bytes, const char* loc) {{ \
                             if (__builtin_expect(bytes.len != {size}, 0)) sg_bytes_fail({what}, {size}, bytes.len, loc); \
                             uint{bits}_t v; memcpy(&v, bytes.ptr, {size}); return ({int})SG_{order}{bits}(v); }}"
                        );
                    }
                    let value = self.value_as(&args[0], &bytes)?;
                    let loc = self.loc(expr.span);
                    Ok(format!("{fname}({value}, {loc})"))
                }
                // `int.parse(text)`: one function for each type, made where it is first used.
                Callee::Parse(radix) => {
                    let Ty::Result(ty, _) = &expr.ty else { return Err(not_yet(expr.span, "`parse`")) };
                    let (fname, read) = match &**ty {
                        Ty::Int(ty) => (
                            format!("sg_parse{}_{}", if *radix == 16 { "_hex" } else { "" }, int_name(*ty)),
                            format!(
                                "__int128 v = 0; int64_t at = sg_read_whole(text.ptr, text.len, {radix}, (__int128){}, (__int128){}, &v);",
                                int_literal(ty.min(), if ty.signed() { IntTy::Long } else { IntTy::Ulong }),
                                int_literal(ty.max(), if ty.signed() { IntTy::Long } else { IntTy::Ulong }),
                            ),
                        ),
                        Ty::Float(ty) => (
                            format!("sg_parse_{}", float_ctype(*ty)),
                            format!("double v = 0; int64_t at = sg_read_fraction(text.ptr, text.len, {}, &v);", *ty == FloatTy::Float),
                        ),
                        _ => return Err(not_yet(expr.span, "`parse`")),
                    };
                    let given = Ty::Read(Box::new(Ty::Str));
                    let (text_c, gives) = (self.ctype(&given, expr.span)?, self.ctype(&expr.ty, expr.span)?);
                    let value_c = self.ctype(ty, expr.span)?;
                    let error_c = self.ctype(&Ty::Enum("std.NumberError".to_string()), expr.span)?;
                    if self.made.insert(fname.clone()) {
                        let _ = writeln!(
                            self.glue,
                            "static {gives} {fname}({text_c} text) {{ {read} \
                             if (at == -1) return ({gives}){{ .tag = 0, .u.v0 = {{ ({value_c})v }} }}; \
                             if (at == -2) return ({gives}){{ .tag = 1, .u.v1 = {{ ({error_c}){{ .tag = 1 }} }} }}; \
                             return ({gives}){{ .tag = 1, .u.v1 = {{ ({error_c}){{ .tag = 0, .u.v0 = {{ at }} }} }} }}; }}"
                        );
                        self.sigs.insert(fname.clone(), vec![given]);
                    }
                    self.call(fname, None, args, head, &expr.ty)
                }
                // The next part of the text, or `null`.
                Callee::Plain if matches!(recv.ty.strip_borrow(), Ty::TextIter(_)) => {
                    let Ty::TextIter(kind) = recv.ty.strip_borrow() else { unreachable!("tested above") };
                    let (step, temp) = (next_of(*kind), self.temp());
                    if *kind == TextIter::ReadLines {
                        self.read_lines_glue(expr.span)?;
                    }
                    let iter_c = self.ctype(recv.ty.strip_borrow(), recv.span)?;
                    let (start, at) = match recv.is_place() {
                        true => (String::new(), format!("&{}", self.lvalue(recv)?)),
                        false => (format!("{iter_c} {temp}i = {}; ", self.value(recv)?), format!("&{temp}i")),
                    };
                    Ok(match kind {
                        TextIter::Chars | TextIter::ReadLines => {
                            let option = self.ctype(&expr.ty, expr.span)?;
                            format!("({{ {start}{option} {temp}; {temp}.has = {step}({at}, &{temp}.value); {temp}; }})")
                        }
                        _ => format!("({{ {start}sg_str {temp}; if (!{step}({at}, &{temp})) {temp} = SG_NO_STR; {temp}; }})"),
                    })
                }
                // `text.write(x)` adds at the end of the text, as `f.write` does; `clear` keeps
                // the block for what is written next.
                Callee::Plain if matches!(name.as_str(), "write" | "clear") && (is_text(&recv.ty) || is_text_behind_pointer(&recv.ty)) => {
                    let out = self.list_address(recv)?;
                    let after = self.pre.len();
                    match name.as_str() {
                        "clear" => Ok(format!("(({out})->len = 0)")),
                        _ => {
                            let temp = self.temp();
                            let written = self.write_into(&temp, &args[0])?;
                            let out = self.receiver_first("sg_string*", out, after);
                            Ok(format!("({{ sg_string* {temp} = {out}; {written}; }})"))
                        }
                    }
                }
                Callee::Plain if is_text(&recv.ty) || is_text_behind_pointer(&recv.ty) => match name.as_str() {
                    // The bytes of the text, looked at where they are.
                    "asBytes" => {
                        let window = self.ctype(&expr.ty, expr.span)?;
                        if self.made.insert("sg_bytes".to_string()) {
                            let _ = writeln!(self.glue, "static inline {window} sg_bytes(sg_str s) {{ return ({window}){{ (uint8_t*)s.ptr, s.len }}; }}");
                        }
                        Ok(format!("sg_bytes({})", self.view(recv)?))
                    }
                    // Where the character, the text or the byte first (or last) lies, or `null`.
                    "indexOf" | "lastIndexOf" | "contains" | "startsWith" | "endsWith" | "split" => {
                        let temp = self.temp();
                        let text = self.view(recv)?;
                        let after = self.pre.len();
                        // A separator that is one character is kept inside the iterator.
                        if name == "split" && *args[0].ty.strip_borrow() == Ty::Char {
                            let separator = self.value(&args[0])?;
                            let text = self.receiver_first("sg_str", text, after);
                            return Ok(format!("({{ sg_str {temp}h = {text}; sg_split_char({temp}h, {separator}); }})"));
                        }
                        let (setup, needle) = self.needle(&args[0], &temp)?;
                        let text = self.receiver_first("sg_str", text, after);
                        let start = format!("sg_str {temp}h = {text}; {setup}");
                        Ok(match name.as_str() {
                            "indexOf" | "lastIndexOf" => {
                                let ctype = self.ctype(&expr.ty, expr.span)?;
                                let find = if name == "indexOf" { "sg_find" } else { "sg_find_last" };
                                format!("({{ {start} int64_t {temp}at = {find}({temp}h, {needle}); (({ctype}){{ {temp}at >= 0, {temp}at >= 0 ? {temp}at : 0 }}); }})")
                            }
                            "contains" => format!("({{ {start} sg_find({temp}h, {needle}) >= 0; }})"),
                            "startsWith" => format!("({{ {start} sg_starts({temp}h, {needle}); }})"),
                            "endsWith" => format!("({{ {start} sg_ends({temp}h, {needle}); }})"),
                            _ => {
                                let loc = self.loc(expr.span);
                                format!("({{ {start} sg_split_str({temp}h, {needle}, {loc}); }})")
                            }
                        })
                    }
                    "replaceAll" => {
                        let (temp, other) = (self.temp(), self.temp());
                        let text = self.view(recv)?;
                        let after = self.pre.len();
                        let (mut find, old) = self.needle(&args[0], &temp)?;
                        let between = self.pre.len();
                        let (put, new) = self.needle(&args[1], &other)?;
                        // What is searched for is computed before what replaces it.
                        if self.pre.len() > between {
                            self.pre.insert(between, std::mem::take(&mut find));
                        }
                        let text = self.receiver_first("sg_str", text, after);
                        let loc = self.loc(expr.span);
                        Ok(format!("({{ sg_str {temp}h = {text}; {find} {put} sg_replace_all({temp}h, {old}, {new}, {loc}); }})"))
                    }
                    "repeat" => {
                        let temp = self.temp();
                        let text = self.view(recv)?;
                        let after = self.pre.len();
                        let times = self.value_as(&args[0], &Ty::Int(IntTy::Nint))?;
                        let text = self.receiver_first("sg_str", text, after);
                        let loc = self.loc(expr.span);
                        Ok(format!("({{ sg_str {temp}h = {text}; sg_repeat({temp}h, {times}, {loc}); }})"))
                    }
                    "trim" | "trimStart" | "trimEnd" => Ok(format!("sg_{}({})", if name == "trim" { "trim" } else if name == "trimStart" { "trim_start" } else { "trim_end" }, self.view(recv)?)),
                    // A new text in the other case, or folded (see `crate::unicode`).
                    "toUpper" | "toLower" | "foldCase" => {
                        self.made.insert("unicode".to_string());
                        let which = match name.as_str() {
                            "toUpper" => 0,
                            "toLower" => 1,
                            _ => 2,
                        };
                        Ok(format!("sg_uni_text({}, {which})", self.view(recv)?))
                    }
                    "equalsIgnoreCase" => {
                        self.made.insert("unicode".to_string());
                        let temp = self.temp();
                        let (text, other) = self.text_and_argument(recv, &args[0])?;
                        Ok(format!("({{ sg_str {temp}a = {text}; sg_str {temp}b = {other}; sg_eq_case({temp}a, {temp}b); }})"))
                    }
                    "equalsIgnoreAsciiCase" => {
                        let temp = self.temp();
                        let (text, other) = self.text_and_argument(recv, &args[0])?;
                        Ok(format!("({{ sg_str {temp}a = {text}; sg_str {temp}b = {other}; sg_eq_ascii_case({temp}a, {temp}b); }})"))
                    }
                    "chars" | "splitWhitespace" | "lines" => Ok(format!("sg_iter_of({})", self.view(recv)?)),
                    "length" => Ok(format!("{}.len", self.view(recv)?)),
                    "equals" => {
                        let temp = self.temp();
                        let (text, other) = self.text_and_argument(recv, &args[0])?;
                        Ok(format!("({{ sg_str {temp}a = {text}; sg_eq({temp}a, {other}); }})"))
                    }
                    // Less than zero, zero or more than zero, as -1, 0 and 1.
                    "compare" => {
                        let temp = self.temp();
                        let (text, other) = self.text_and_argument(recv, &args[0])?;
                        Ok(format!("({{ sg_str {temp}a = {text}; int {temp} = sg_cmp({temp}a, {other}); (int32_t)(({temp} > 0) - ({temp} < 0)); }})"))
                    }
                    // A copy is the one place where text is allocated.
                    "clone" => Ok(format!("sg_clone({})", self.view(recv)?)),
                    _ => Err(not_yet(expr.span, &format!("the method `{name}`"))),
                },
                // `.clone()` made by the language: a copy of the value, through a `T*` of the `T`.
                // Where the value itself is a `T*` that is copied whole (a value of a type
                // parameter, in a copy of a generic function), nothing is looked through.
                Callee::Clone(ty) => {
                    if *ty == Ty::Str {
                        return Ok(format!("sg_clone({})", self.view(recv)?));
                    }
                    let mut place = self.pointer(recv)?;
                    let mut at = recv.ty.strip_borrow();
                    while let (Ty::Ptr(inner), true) = (at, at != ty) {
                        place = format!("(*{place})");
                        at = inner;
                    }
                    let helper = self.cloner(ty, expr.span)?;
                    Ok(format!("{helper}({place})"))
                }
                // `f.write(...)` adds to the text a `format` method is writing.
                Callee::Plain if *recv.ty.strip_borrow() == Ty::Formatter => {
                    let out = self.value(recv)?;
                    self.write_into(&out, &args[0])
                }
                Callee::Plain if matches!(name.as_str(), "equals" | "compare") && matches!(recv.ty.strip_borrow(), Ty::Int(_) | Ty::Bool) => {
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let (ctype, temp) = (self.ctype(recv.ty.strip_borrow(), recv.span)?, self.temp());
                    Ok(sequence(&names, match name.as_str() {
                        "equals" => format!("({} == {})", values[0], values[1]),
                        _ => format!("({{ {ctype} {temp}a = {}, {temp}b = {}; (int32_t)(({temp}a > {temp}b) - ({temp}a < {temp}b)); }})", values[0], values[1]),
                    }))
                }
                Callee::Plain if matches!(name.as_str(), "equals" | "compare") && matches!(recv.ty.strip_borrow(), Ty::Float(_)) => {
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let helper = if name == "equals" { "sg_feq" } else { "sg_fcmp" };
                    Ok(sequence(&names, format!("{helper}({}, {})", values[0], values[1])))
                }
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && matches!(name.as_str(), "abs" | "sqrt" | "floor" | "ceil" | "round" | "truncate" | "isNaN" | "isInfinite") => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let value = self.first(recv, head)?;
                    Ok(match name.as_str() {
                        "isNaN" => format!("(isnan({value}) != 0)"),
                        "isInfinite" => format!("(isinf({value}) != 0)"),
                        _ => format!("{}({value})", float_fn(name, ty)),
                    })
                }
                Callee::Plain
                    if matches!(recv.ty, Ty::Float(_))
                        && (matches!(name.as_str(), "exp" | "log" | "log2" | "log10" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan")
                            || crate::check::FLOAT_ONE.contains(&name.as_str())) =>
                {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let value = self.first(recv, head)?;
                    Ok(format!("{}({value})", float_fn(name, ty)))
                }
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && matches!(name.as_str(), "isFinite" | "isSignNegative") => {
                    let value = self.first(recv, head)?;
                    let test = if name == "isFinite" { "isfinite" } else { "signbit" };
                    Ok(format!("({test}({value}) != 0)"))
                }
                // `x.toBits()`: the bits moved over, which the C compiler does in a register (1891).
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && name == "toBits" => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let (fname, float, int) = match ty {
                        FloatTy::Float => ("sg_float_to_bits", "float", "uint32_t"),
                        FloatTy::Double => ("sg_double_to_bits", "double", "uint64_t"),
                    };
                    if self.made.insert(fname.to_string()) {
                        let _ = writeln!(self.glue, "static inline {int} {fname}({float} v) {{ {int} bits; memcpy(&bits, &v, sizeof bits); return bits; }}");
                    }
                    let value = self.first(recv, head)?;
                    Ok(format!("{fname}({value})"))
                }
                // `x.exponent()`: an `int?`, empty for 0, `NaN` and the infinities.
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && name == "exponent" => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let (option, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                    let value = self.first(recv, head)?;
                    let helper = if ty == FloatTy::Float { "sg_exponentf" } else { "sg_exponent" };
                    Ok(format!("({{ {option} {temp}; {temp}.has = {helper}({value}, &{temp}.value); {temp}; }})"))
                }
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && name == "scaleByPowerOfTwo" => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let (values, names) = self.two(recv, &args[0], head)?;
                    Ok(sequence(&names, format!("{}({}, (int)({}))", float_fn(name, ty), values[0], values[1])))
                }
                // `x.clamp(low, high)`: the three in the order written, the ends checked.
                Callee::Plain if matches!(recv.ty, Ty::Float(_) | Ty::Int(_)) && name == "clamp" => {
                    let mut parts = Vec::new();
                    for side in [&**recv, &args[0], &args[1]] {
                        let before = self.mark();
                        let value = self.first(side, head)?;
                        parts.push(self.part(side, &side.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    let loc = self.loc(expr.span);
                    Ok(sequence(&names, match recv.ty {
                        Ty::Float(ty) => {
                            let single = ty == FloatTy::Float;
                            format!("(({})sg_fclamp({}, {}, {}, {single}, {loc}))", float_ctype(ty), values[0], values[1], values[2])
                        }
                        Ty::Int(ty) => {
                            let (int, temp) = (int_ctype(ty), self.temp());
                            format!(
                                "({{ {int} {temp}v = {}, {temp}lo = {}, {temp}hi = {}; if (__builtin_expect({temp}lo > {temp}hi, 0)) sg_clamp_fail({temp}lo, {temp}hi, {loc}); \
                                 {temp}v < {temp}lo ? {temp}lo : {temp}v > {temp}hi ? {temp}hi : {temp}v; }})",
                                values[0], values[1], values[2]
                            )
                        }
                        _ => unreachable!("tested above"),
                    }))
                }
                // The absolute value, and `-x` that gives `null` or wraps.
                Callee::Plain if matches!(recv.ty, Ty::Int(_)) && matches!(name.as_str(), "abs" | "tryAbs" | "wrappingAbs" | "unsignedAbs" | "tryNegate" | "wrappingNegate") => {
                    let Ty::Int(ty) = recv.ty else { unreachable!("tested above") };
                    let (int, n, temp) = (int_ctype(ty), int_name(ty), self.temp());
                    let value = self.first(recv, head)?;
                    Ok(match name.as_str() {
                        "abs" if self.checked => format!("sg_abs_{n}({value}, \"{}\", {})", ty.unsigned().name(), self.loc(expr.span)),
                        "abs" | "wrappingAbs" => format!("sg_wabs_{n}({value})"),
                        "unsignedAbs" => {
                            let unsigned = int_ctype(ty.unsigned());
                            format!("({{ {int} {temp} = {value}; ({unsigned})((int64_t){temp} < 0 ? 0 - (uint64_t){temp} : (uint64_t){temp}); }})")
                        }
                        "wrappingNegate" => format!("(({int})(0 - (uint64_t)({value})))"),
                        "tryNegate" => {
                            let option = self.ctype(&expr.ty, expr.span)?;
                            format!("({{ {option} {temp}; {temp}.has = !__builtin_sub_overflow(({int})0, ({int})({value}), &{temp}.value); {temp}; }})")
                        }
                        _ => {
                            let option = self.ctype(&expr.ty, expr.span)?;
                            format!(
                                "({{ {int} {temp}a = {value}; {option} {temp}; {temp}.value = {temp}a; \
                                 {temp}.has = !((int64_t){temp}a < 0 && __builtin_sub_overflow(({int})0, {temp}a, &{temp}.value)); {temp}; }})"
                            )
                        }
                    })
                }
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && matches!(name.as_str(), "pow" | "atan2" | "min" | "max" | "hypot" | "copySign" | "ieeeRemainder") => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let made = match name.as_str() {
                        "min" | "max" => format!("(({})sg_f{name}({}, {}))", float_ctype(ty), values[0], values[1]),
                        _ => format!("{}({}, {})", float_fn(name, ty), values[0], values[1]),
                    };
                    Ok(sequence(&names, made))
                }
                Callee::Plain if matches!(recv.ty, Ty::Float(_)) && name == "fusedMultiplyAdd" => {
                    let Ty::Float(ty) = recv.ty else { unreachable!("tested above") };
                    let mut parts = Vec::new();
                    for side in [&**recv, &args[0], &args[1]] {
                        let before = self.mark();
                        let value = self.first(side, head)?;
                        parts.push(self.part(side, &side.ty, value, before));
                    }
                    let (values, names) = self.in_order(parts)?;
                    Ok(sequence(&names, format!("{}({}, {}, {})", float_fn(name, ty), values[0], values[1], values[2])))
                }
                // `e.path()`: the first path the error names, or none (2444).
                Callee::Plain if name == "path" && matches!(recv.ty.strip_borrow(), Ty::Enum(owner) if owner == crate::check::IO_ERROR) => {
                    let value = self.first(recv, head)?;
                    let (at, _) = behind(&value, &recv.ty);
                    Ok(format!("sg_io_path_of(({at}).path)"))
                }
                // `(byte)block`: the number of the variant is its tag.
                Callee::Plain if name == crate::check::NUMBER_OF => {
                    let value = self.first(recv, head)?;
                    let (at, _) = behind(&value, &recv.ty);
                    Ok(format!("({at}).tag"))
                }
                // The bits of an integer: a helper of the prelude for each (see `SG_INT`).
                Callee::Plain if matches!(recv.ty, Ty::Int(_)) && crate::check::BIT_METHODS.contains(&name.as_str()) => {
                    let Ty::Int(ty) = recv.ty else { unreachable!("tested above") };
                    let int = int_name(ty);
                    if let "rotateLeft" | "rotateRight" = name.as_str() {
                        let (values, names) = self.two(recv, &args[0], head)?;
                        let helper = if name == "rotateLeft" { "rotl" } else { "rotr" };
                        return Ok(sequence(&names, format!("sg_{helper}_{int}({}, (unsigned)({}))", values[0], values[1])));
                    }
                    let value = self.first(recv, head)?;
                    Ok(match name.as_str() {
                        "log2" => format!("sg_log2_{int}({value}, {})", self.loc(expr.span)),
                        "nextPowerOfTwo" if self.checked => format!("sg_npow_{int}({value}, {})", self.loc(expr.span)),
                        "nextPowerOfTwo" => format!("sg_wnpow_{int}({value})"),
                        _ => {
                            let helper = match name.as_str() {
                                "countOnes" => "ones",
                                "countZeros" => "zeros",
                                "leadingZeros" => "lz",
                                "trailingZeros" => "tz",
                                "leadingOnes" => "lo",
                                "trailingOnes" => "to",
                                "reverseBytes" => "rbytes",
                                "reverseBits" => "rbits",
                                _ => "pow2",
                            };
                            format!("sg_{helper}_{int}({value})")
                        }
                    })
                }
                Callee::Plain if matches!(recv.ty, Ty::Int(_)) && matches!(name.as_str(), "min" | "max") => {
                    let Ty::Int(ty) = recv.ty else { unreachable!("tested above") };
                    let (int, temp) = (int_ctype(ty), self.temp());
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let op = if name == "min" { "<" } else { ">" };
                    Ok(sequence(&names, format!("({{ {int} {temp}a = {}, {temp}b = {}; {temp}a {op} {temp}b ? {temp}a : {temp}b; }})", values[0], values[1])))
                }
                // The ASCII tests and changes of a `char` or a `byte`, and what a `char` knows of itself.
                Callee::Plain if matches!(recv.ty, Ty::Char | Ty::Int(_)) && is_char_method(name) => {
                    let ctype = self.ctype(&recv.ty, recv.span)?;
                    let value = self.first(recv, head)?;
                    Ok(match name.as_str() {
                        "isAscii" => format!("((uint32_t)({value}) < 0x80u)"),
                        "isAsciiDigit" => format!("sg_ascii_digit({value})"),
                        "isAsciiLetter" => format!("sg_ascii_letter({value})"),
                        "isAsciiAlphanumeric" => format!("sg_ascii_alnum({value})"),
                        "isAsciiUpper" => format!("sg_ascii_upper_is({value})"),
                        "isAsciiLower" => format!("sg_ascii_lower_is({value})"),
                        "isAsciiWhitespace" => format!("sg_ascii_space({value})"),
                        "toAsciiUpper" => format!("(({ctype})sg_ascii_upper({value}))"),
                        "toAsciiLower" => format!("(({ctype})sg_ascii_lower({value}))"),
                        "isWhitespace" => format!("sg_is_space({value})"),
                        "isLetter" | "isNumeric" | "isAlphanumeric" | "isUpper" | "isLower" | "isControl" => {
                            self.made.insert("unicode".to_string());
                            let bits = match name.as_str() {
                                "isLetter" => "SG_UNI_LETTER",
                                "isNumeric" => "SG_UNI_NUMERIC",
                                "isAlphanumeric" => "(SG_UNI_LETTER | SG_UNI_NUMERIC)",
                                "isUpper" => "SG_UNI_UPPER",
                                "isLower" => "SG_UNI_LOWER",
                                _ => "SG_UNI_CONTROL",
                            };
                            format!("sg_uni_is({value}, {bits})")
                        }
                        "toUpper" | "toLower" | "foldCase" => {
                            self.made.insert("unicode".to_string());
                            format!("sg_uni_{}1({value})", match name.as_str() { "toUpper" => "upper", "toLower" => "lower", _ => "fold" })
                        }
                        "utf8Length" => {
                            let temp = self.temp();
                            format!("({{ uint32_t {temp} = {value}; (int64_t)({temp} < 0x80u ? 1 : {temp} < 0x800u ? 2 : {temp} < 0x10000u ? 3 : 4); }})")
                        }
                        _ => {
                            let (option, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                            format!("({{ __int128 {temp}v = (__int128)({value}); {option} {temp}; {temp}.has = sg_is_char({temp}v); {temp}.value = (uint32_t){temp}v; {temp}; }})")
                        }
                    })
                }
                Callee::Plain if matches!(name.as_str(), "equals" | "compare") && matches!(recv.ty.strip_borrow(), Ty::Char) => {
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let temp = self.temp();
                    Ok(sequence(&names, match name.as_str() {
                        "equals" => format!("({} == {})", values[0], values[1]),
                        _ => format!("({{ uint32_t {temp}a = {}, {temp}b = {}; (int32_t)(({temp}a > {temp}b) - ({temp}a < {temp}b)); }})", values[0], values[1]),
                    }))
                }
                // `big.tryToInt()`: the value if it fits, `null` if not; `wrappingToInt()` keeps
                // the bits that fit. A fractional number goes toward zero first, as in a cast.
                Callee::Plain if crate::check::is_conversion(name) => {
                    let to = match &expr.ty {
                        Ty::Int(to) => *to,
                        Ty::Nullable(inner) => match **inner {
                            Ty::Int(to) => to,
                            _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                        },
                        _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                    };
                    let (int, temp) = (int_ctype(to), self.temp());
                    let value = self.first(recv, head)?;
                    if name.starts_with("wrappingTo") {
                        return Ok(format!("(({int})({value}))"));
                    }
                    // The nearest end of the type; a fractional number goes toward zero first,
                    // and `NaN` gives 0.
                    if name.starts_with("saturatingTo") {
                        return Ok(match recv.ty {
                            Ty::Float(_) => format!("sg_sat_{}({value})", int_name(to)),
                            _ => format!(
                                "({{ __int128 {temp} = (__int128)({value}); __int128 {temp}lo = ({int})-1 < 0 ? -(__int128)SG_MAX({int}) - 1 : 0, {temp}hi = (__int128)SG_MAX({int}); \
                                 ({int})({temp} < {temp}lo ? {temp}lo : {temp} > {temp}hi ? {temp}hi : {temp}); }})"
                            ),
                        });
                    }
                    let option = self.ctype(&expr.ty, expr.span)?;
                    Ok(match recv.ty {
                        Ty::Float(_) => format!(
                            "({{ double {temp}t = {value}; {option} {temp} = {{ false, 0 }}; \
                             if (SG_FITS({int}, {temp}t)) {{ {temp}.has = true; {temp}.value = ({int}){temp}t; }} {temp}; }})"
                        ),
                        _ => format!(
                            "({{ __int128 {temp}v = (__int128)({value}); {option} {temp}; {temp}.value = ({int}){temp}v; \
                             {temp}.has = (__int128){temp}.value == {temp}v; {temp}; }})"
                        ),
                    })
                }
                // `n.toLittleEndian()`: the number is stored into the array as one store.
                Callee::Plain if matches!(name.as_str(), "toLittleEndian" | "toBigEndian") => {
                    let Ty::Int(ty) = recv.ty.strip_borrow() else { return Err(not_yet(expr.span, &format!("the method `{name}`"))) };
                    let (bits, size, order) = (ty.bits(), ty.bits() / 8, if name == "toBigEndian" { "BE" } else { "LE" });
                    let (array, temp) = (self.ctype(&expr.ty, expr.span)?, self.temp());
                    let value = self.first(recv, head)?;
                    Ok(format!(
                        "({{ {array} {temp}; uint{bits}_t {temp}v = SG_{order}{bits}((uint{bits}_t)({value})); memcpy({temp}.items, &{temp}v, {size}); {temp}; }})"
                    ))
                }
                Callee::Plain if name == "toString" => {
                    let (format, values) = self.format_values(recv)?;
                    if let Some(parts) = concatenated(&format, &values) {
                        return Ok(format!("sg_concat({}, (sg_str[]){{ {} }})", parts.len(), parts.join(", ")));
                    }
                    Ok(format!("sg_format({}{})", c_string(&format), values.iter().map(|value| format!(", {value}")).collect::<String>()))
                }
                // `null` where the plain operator would panic: overflow, and division by zero.
                Callee::Plain if matches!(name.as_str(), "tryAdd" | "trySubtract" | "tryMultiply" | "tryDivide") => {
                    let Ty::Nullable(inner) = &expr.ty else { return Err(not_yet(expr.span, &format!("the method `{name}`"))) };
                    let Ty::Int(ty) = &**inner else { return Err(not_yet(expr.span, &format!("the method `{name}`"))) };
                    let (option, int, temp) = (self.ctype(&expr.ty, expr.span)?, int_ctype(*ty), self.temp());
                    let (values, names) = self.two(recv, &args[0], head)?;
                    let (left, right) = (&values[0], &values[1]);
                    let builtin = match name.as_str() {
                        "tryAdd" => "add",
                        "trySubtract" => "sub",
                        "tryMultiply" => "mul",
                        _ => {
                            return Ok(sequence(&names, format!(
                                "({{ {int} {temp}a = {left}, {temp}b = {right}; {option} {temp} = {{ false, 0 }}; \
                                 if ({temp}b != 0 && !(({int})-1 < 0 && {temp}b == ({int})-1 && __builtin_sub_overflow(({int})0, {temp}a, &{temp}.value))) \
                                 {{ {temp}.has = true; {temp}.value = {temp}a / {temp}b; }} {temp}; }})"
                            )));
                        }
                    };
                    Ok(sequence(&names, format!("({{ {option} {temp}; {temp}.has = !__builtin_{builtin}_overflow({left}, {right}, &{temp}.value); {temp}; }})")))
                }
                Callee::Plain => {
                    let wrapping = match name.as_str() {
                        "wrappingAdd" => "wadd",
                        "wrappingSubtract" => "wsub",
                        "wrappingMultiply" => "wmul",
                        "saturatingAdd" => "sadd",
                        "saturatingSubtract" => "ssub",
                        "saturatingMultiply" => "smul",
                        _ => return Err(not_yet(expr.span, &format!("the method `{name}`"))),
                    };
                    let Ty::Int(ty) = &expr.ty else { return Err(not_yet(expr.span, &format!("the method `{name}`"))) };
                    let (values, names) = self.two(recv, &args[0], head)?;
                    Ok(sequence(&names, format!("sg_{wrapping}_{}({}, {})", int_name(*ty), values[0], values[1])))
                }
                _ => Err(not_yet(expr.span, &format!("`{name}`"))),
            },
            _ => Err(not_yet(expr.span, "this expression")),
        }
    }
}

/// `+`, `-`, `*`, `/` and `%` on fractional numbers, as the hardware does them: nothing to
/// check, a division by zero gives an infinity or `NaN`. `%` is C's `fmod`.
fn fractional(op: BinOp, ty: FloatTy, left: &str, right: &str) -> String {
    match op {
        BinOp::Rem => format!("{}({left}, {right})", float_fn("fmod", ty)),
        _ => format!("({left} {} {right})", op.symbol()),
    }
}

/// A C expression that first runs the declarations `names` (the earlier parts, kept in
/// variables) and then gives `value`.
/// An expression without the `Within` the checker put around it: where a statement ends with
/// the expression, what it lent is let go with the statement anyway.
fn bare(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Within(inner) => bare(inner),
        _ => expr,
    }
}

fn sequence(names: &str, value: String) -> String {
    if names.is_empty() { value } else { format!("({{ {names}{value}; }})") }
}

/// Whether the block ends with a statement that leaves it: what follows would never run.
fn ends_by_leaving(block: &Block) -> bool {
    matches!(block.last().map(|stmt| &stmt.kind), Some(StmtKind::Return(_) | StmtKind::Break(_) | StmtKind::Continue(_)))
}

/// The names of a pattern, each with the C line that declares it.
type Names = Vec<(Local, String)>;

/// Whether the type is the struct of C made of a tuple (see `tuples`).
fn is_tuple_struct(ty: &Ty) -> bool {
    matches!(ty, Ty::Struct(owner) if owner.starts_with(crate::tuples::PREFIX))
}

/// What is at `place`, of type `ty`, past the borrows, the boxes and the `shared` it is
/// reached through: where it is, its type, how names taken from it hold it (`read` anywhere
/// makes them `read`), and the boxes looked into, outermost first.
fn layers<'t>(place: &str, ty: &'t Ty, mode: Option<Mode>) -> (String, &'t Ty, Option<Mode>, Vec<String>) {
    let mut inner_mode = mode;
    let mut layer = flat(ty);
    let mut boxes = Vec::new();
    let mut at = place.to_string();
    loop {
        layer = match layer {
            Ty::Read(inner) => {
                inner_mode = Some(Mode::Read);
                flat(inner)
            }
            Ty::Ref(inner) => {
                inner_mode = inner_mode.or(Some(Mode::Ref));
                flat(inner)
            }
            Ty::Ptr(inner) => {
                boxes.push(at.clone());
                flat(inner)
            }
            // What a `shared` value holds is never taken out: the names look.
            Ty::Shared(inner, _) => {
                inner_mode = inner_mode.or(Some(Mode::Read));
                flat(inner)
            }
            _ => break,
        };
        at = format!("(*{at})");
    }
    (at, layer, inner_mode, boxes)
}

/// The ways a pattern can match, each without `or`: `Add(Number(a) or Negate(a), _)` gives
/// `Add(Number(a), _)` and `Add(Negate(a), _)`.
fn alternatives(pattern: &Pattern) -> Vec<Pattern> {
    match &pattern.kind {
        PatternKind::Or(each) => each.iter().flat_map(alternatives).collect(),
        PatternKind::Variant { name, args: Some(args), index } => ways_of(args)
            .into_iter()
            .map(|args| Pattern { kind: PatternKind::Variant { name: name.clone(), args: Some(args), index: *index }, span: pattern.span })
            .collect(),
        PatternKind::Tuple(items) => ways_of(items).into_iter().map(|items| Pattern { kind: PatternKind::Tuple(items), span: pattern.span }).collect(),
        _ => vec![pattern.clone()],
    }
}

/// The ways the patterns of a variant's values or of a tuple's items can match together.
fn ways_of(args: &[Pattern]) -> Vec<Vec<Pattern>> {
    let mut ways: Vec<Vec<Pattern>> = vec![Vec::new()];
    for arg in args {
        let inner = alternatives(arg);
        ways = ways.into_iter().flat_map(|way| inner.iter().map(move |one| way.iter().cloned().chain(std::iter::once(one.clone())).collect())).collect();
    }
    ways
}

/// Whether an `or` is written anywhere in the pattern.
fn has_choice(pattern: &Pattern) -> bool {
    match &pattern.kind {
        PatternKind::Or(_) => true,
        PatternKind::Variant { args: Some(args), .. } | PatternKind::Tuple(args) => args.iter().any(has_choice),
        _ => false,
    }
}

/// Whether the pattern takes `null` itself, alone or in an `or`.
fn takes_null(pattern: &Pattern) -> bool {
    match &pattern.kind {
        PatternKind::Null => true,
        PatternKind::Or(each) => each.iter().any(takes_null),
        _ => false,
    }
}

/// The parts of a chain of `&&`, left to right.
fn links(expr: &Expr, op: BinOp) -> Vec<&Expr> {
    match &expr.kind {
        ExprKind::Binary(inner, left, right) if *inner == op => {
            let mut parts = links(left, op);
            parts.extend(links(right, op));
            parts
        }
        _ => vec![expr],
    }
}

/// A `match` or a `?:`: written as statements, giving its value to a place.
fn branches(expr: &Expr) -> bool {
    matches!(expr.kind, ExprKind::Match { .. } | ExprKind::Cond { .. } | ExprKind::Select { .. })
}

/// How a message names a `match` or a `?:`, and how a line with one starts.
fn branch_words(expr: &Expr) -> (&'static str, &'static str) {
    match expr.kind {
        ExprKind::Cond { .. } => ("a `?:`", "c ? a : b"),
        ExprKind::Select { .. } => ("a `select`", "select ..."),
        _ => ("a `match`", "match ..."),
    }
}

/// A chain of `&&` or `||` in which an `is` names values.
fn names_in_chain(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Binary(op @ (BinOp::And | BinOp::Or), ..) => links(expr, *op).into_iter().any(names_tested),
        _ => false,
    }
}

/// An `is` test with names, also under `!`.
fn names_tested(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::IsVariant { pattern, .. } => !pattern.names().is_empty(),
        ExprKind::Unary(UnOp::Not, inner) => matches!(&inner.kind, ExprKind::IsVariant { pattern, .. } if !pattern.names().is_empty()),
        _ => false,
    }
}

/// `T v_x_3 = init;` made into `T v_x_3;`.
fn declaration(line: &str, cname: &str) -> String {
    let marker = format!(" {cname} = ");
    let at = line.find(&marker).expect("a name is declared with its value");
    format!("{} {cname};", &line[..at])
}

/// `T v_x_5 = init;` made into `v_x_3 = init;`, setting the name declared first.
fn assignment(line: &str, cname: &str, first: &str) -> String {
    let marker = format!(" {cname} = ");
    let at = line.find(&marker).expect("a name is declared with its value");
    format!("{first} = {}", &line[at + marker.len()..])
}

/// A variable that the body of an async function declared, moved into its frame.
struct Field {
    ty: String,
    name: String,
    /// `[4]` for an array, otherwise empty.
    array: String,
}

/// The body of an async function as it runs from its frame: the text, what was moved into the
/// frame, and how many places to come back to it has.
struct Hoisted {
    text: String,
    fields: Vec<Field>,
    resumes: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum CTok {
    Ident,
    Number,
    Quoted,
    Punct(u8),
}

/// The tokens of the C the back end writes, each with where it starts and ends.
fn c_tokens(text: &str) -> Vec<(CTok, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let (c, start) = (bytes[at], at);
        if c.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        if c == b'/' && bytes.get(at + 1) == Some(&b'*') {
            at = text[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
            continue;
        }
        // A line of the preprocessor (the `#line` of a statement, choice 1944) is no token of
        // C: it is passed over with the lines it goes on to.
        let before = text[..at].trim_end_matches([' ', '\t']);
        if c == b'#' && (before.is_empty() || before.ends_with('\n')) {
            while at < bytes.len() && !(bytes[at] == b'\n' && bytes[at - 1] != b'\\') {
                at += 1;
            }
            continue;
        }
        let kind = if c == b'_' || c.is_ascii_alphabetic() {
            while at < bytes.len() && (bytes[at] == b'_' || bytes[at].is_ascii_alphanumeric()) {
                at += 1;
            }
            CTok::Ident
        } else if c.is_ascii_digit() {
            while at < bytes.len() && (bytes[at] == b'_' || bytes[at] == b'.' || bytes[at].is_ascii_alphanumeric()) {
                at += 1;
            }
            CTok::Number
        } else if c == b'"' || c == b'\'' {
            at += 1;
            while at < bytes.len() && bytes[at] != c {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at += 1;
            CTok::Quoted
        } else {
            at += 1;
            CTok::Punct(c)
        };
        out.push((kind, start, at.min(bytes.len())));
    }
    out
}

/// The room of the frame of an async function where its calls of the network wait (`sg_net_op`,
/// 330 bytes): one for all of them, since one waits at a time, as the frame's fields of the same
/// name and type are one field (`hoisted`).
const NET_OP: &str = "sg_netop";

/// Words that start a statement that declares nothing.
const NOT_TYPES: &[&str] = &["return", "if", "else", "while", "for", "do", "switch", "case", "default", "goto", "break", "continue", "sizeof"];

/// The body of an async function, made to run from its frame. A variable declared on a
/// statement of its own becomes a field of the frame, and its declaration an assignment; one
/// declared inside an expression (`({ ... })`) stays where it is, since nothing waits there.
/// Each `SG_RESUME(n)` mark becomes the next numbered place to come back to: it has to stand
/// where a statement can, and not inside an expression, since C cannot jump into one; the
/// error is the `n` of the first that does not (`usize::MAX`: a declaration that cannot be moved).
fn hoisted(body: &str) -> Result<Hoisted, usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum Ctx {
        Block,
        Expr,
        Paren,
    }
    let toks = c_tokens(body);
    let word = |index: usize| toks.get(index).map_or("", |tok| &body[tok.1..tok.2]);
    let kind = |index: usize| toks.get(index).map(|tok| tok.0);
    let mut stack: Vec<Ctx> = Vec::new();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut fields: Vec<Field> = Vec::new();
    let mut resumes = 0;
    let mut at_start = true;
    let mut i = 0;
    while i < toks.len() {
        let (tok, start, end) = toks[i];
        let statement = at_start && stack.iter().all(|ctx| *ctx == Ctx::Block);
        at_start = false;
        match tok {
            CTok::Punct(b'{') => {
                stack.push(if i > 0 && kind(i - 1) == Some(CTok::Punct(b'(')) { Ctx::Expr } else { Ctx::Block });
                at_start = true;
            }
            CTok::Punct(b'}') => {
                stack.pop();
                at_start = true;
            }
            CTok::Punct(b'(' | b'[') => stack.push(Ctx::Paren),
            CTok::Punct(b')' | b']') => {
                stack.pop();
            }
            CTok::Punct(b';') => at_start = true,
            // After a label or a `case`, a statement starts.
            CTok::Punct(b':') => at_start = stack.iter().all(|ctx| *ctx == Ctx::Block),
            CTok::Ident if word(i) == "SG_RESUME" => {
                let mark: usize = word(i + 2).parse().expect("a mark has its number");
                if !statement {
                    return Err(mark);
                }
                resumes += 1;
                edits.push((start, toks[i + 3].2, format!("sg_f->sg_state = {resumes}; sg_r{resumes}:")));
                i += 4;
                continue;
            }
            CTok::Ident if word(i) == "else" => at_start = true,
            // A label: a statement starts after it.
            CTok::Ident if statement && kind(i + 1) == Some(CTok::Punct(b':')) => {
                at_start = true;
                i += 2;
                continue;
            }
            CTok::Ident if statement => {
                // A type of one word or more, stars, and the name, followed by `=`, `;` or `[`.
                let mut j = i;
                let mut words = 0;
                while let Some(next) = kind(j) {
                    match next {
                        CTok::Ident if !NOT_TYPES.contains(&word(j)) => words += 1,
                        CTok::Punct(b'*') => {}
                        _ => break,
                    }
                    j += 1;
                }
                let assigns = kind(j) == Some(CTok::Punct(b'=')) && kind(j + 1) != Some(CTok::Punct(b'='));
                let declares = words >= 2 && kind(j - 1) == Some(CTok::Ident) && (assigns || matches!(kind(j), Some(CTok::Punct(b';' | b'[' | b','))));
                if declares {
                    let name = word(j - 1).to_string();
                    let ty = body[start..toks[j - 1].1].trim().to_string();
                    if ty.starts_with("__auto_type") || kind(j) == Some(CTok::Punct(b',')) {
                        return Err(usize::MAX);
                    }
                    let mut array = String::new();
                    let mut after = j;
                    if kind(j) == Some(CTok::Punct(b'[')) {
                        while kind(after) != Some(CTok::Punct(b']')) {
                            after += 1;
                        }
                        array = body[toks[j].1..toks[after].2].to_string();
                        after += 1;
                        if kind(after) != Some(CTok::Punct(b';')) {
                            return Err(usize::MAX);
                        }
                    }
                    match fields.iter().find(|field| field.name == name) {
                        Some(field) if field.ty != ty || field.array != array => return Err(usize::MAX),
                        Some(_) => {}
                        None => fields.push(Field { ty: ty.clone(), name, array }),
                    }
                    if assigns {
                        // `T x = v;` becomes `x = v;`, and `T x = { ... };` becomes `x = (T){ ... };`.
                        edits.push((start, toks[j - 1].1, String::new()));
                        if kind(j + 1) == Some(CTok::Punct(b'{')) {
                            edits.push((toks[j + 1].1, toks[j + 1].1, format!("({ty})")));
                        }
                        i = j;
                    } else {
                        // `T x;` goes away.
                        edits.push((start, toks[after].2, String::new()));
                        i = after + 1;
                        at_start = true;
                    }
                    continue;
                }
            }
            _ => {}
        }
        let _ = end;
        i += 1;
    }
    let mut text = String::with_capacity(body.len());
    let mut from = 0;
    for (start, end, put) in edits {
        text.push_str(&body[from..start]);
        text.push_str(&put);
        from = end;
    }
    text.push_str(&body[from..]);
    Ok(Hoisted { text, fields, resumes })
}

/// The type of the end of a channel a method is called on, behind any pointers to it, which
/// `list_address` follows too (`new jobs.sender()` is a `Sender<int>*`, choice 1377).
fn chan_end(ty: &Ty) -> Ty {
    let mut behind = ty.strip_borrow();
    while let Some(inner) = pointee(behind) {
        behind = inner;
    }
    behind.clone()
}

/// The bytes of a `vector T[N]`: N numbers of T.
fn vector_bytes(item: &Ty, length: usize) -> usize {
    let one = match item {
        Ty::Int(int) => (int.bits() / 8) as usize,
        Ty::Float(FloatTy::Float) => 4,
        _ => 8,
    };
    one * length
}

/// The two adapters of a function of C, and what each does first: `sg_x_` gives the block of
/// the output to C's `stdout`, `sg_xq_` is called where the block holds nothing of this thread
/// (choice 2406).
const ADAPTERS: [(&str, &str); 2] = [("sg_x_", "sg_out_give(); "), ("sg_xq_", "")];

/// Whether a value of this type, given to or by a function of C, is an address of a struct or
/// a vector, behind one pointer or more (`read Pair`, `ref Pair`, `raw Pair`, `raw raw Pair`).
fn points_to_struct(ty: &Ty) -> bool {
    match ty {
        // A vector of the file is of its own type too, as `uint8x16_t` is (2416).
        Ty::Read(inner) | Ty::Ref(inner) | Ty::Raw(inner) => matches!(**inner, Ty::Struct(_) | Ty::Vector(..)) || points_to_struct(inner),
        _ => false,
    }
}

/// Whether a field of this type holds many values (a collection or an array): the leak report
/// names a field that holds one first (see `sg_kind`).
pub(crate) fn holds_many(ty: &Ty) -> bool {
    match ty {
        Ty::Nullable(inner) => holds_many(inner),
        _ => matches!(ty, Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Array(..)),
    }
}

/// The lines that go after a statement, as one: what it made ends newest first, as names
/// do (choice 2351), since what was made later may borrow from what was made before it.
fn newest_first(lines: &[String]) -> String {
    lines.iter().rev().map(String::as_str).collect::<Vec<_>>().join(" ")
}

/// Whether a line of `post` lets go of a borrow of a `shared checked` value (`new_guard`).
fn lets_go_of_borrow(line: &str) -> bool {
    line.starts_with("sg_unlend(&sg_g")
}

#[cfg(test)]
mod tests {
    use super::{far_output, nodebug_temps, FAR_OUTPUT};

    /// Choice 2576: the mark goes after the declaration of each temporary, and nowhere it is
    /// not sure to be one.
    #[test]
    fn temporaries_are_marked_where_they_are_declared() {
        let marked = |code: &str| nodebug_temps(code);
        // A declaration, a pointer, a qualified type, two on a line, an array, one in a `for`.
        assert_eq!(marked("    { long long sg_t6 = 1; f(sg_t6); }"), "    { long long sg_t6 SG_NODEBUG = 1; f(sg_t6); }");
        assert_eq!(marked("const sg_L_int* sg_t2 = v; int64_t sg_t3 = 0;"), "const sg_L_int* sg_t2 SG_NODEBUG = v; int64_t sg_t3 SG_NODEBUG = 0;");
        assert_eq!(marked("uint8_t sg_t4[16]; sg_t4[0] = 1;"), "uint8_t sg_t4[16] SG_NODEBUG; sg_t4[0] = 1;");
        assert_eq!(marked("for (int64_t sg_t1 = 0; sg_t1 < n; sg_t1++) {}"), "for (int64_t sg_t1 SG_NODEBUG = 0; sg_t1 < n; sg_t1++) {}");
        assert_eq!(marked("S_P sg_t9;\n    sg_t9 = x;"), "S_P sg_t9 SG_NODEBUG;\n    sg_t9 = x;");
        // The names made from a temporary's.
        assert_eq!(marked("char sg_t3[4]; int64_t sg_t3n = f(sg_t3); sg_str sg_t3at = g(sg_t3n);"), "char sg_t3[4] SG_NODEBUG; int64_t sg_t3n SG_NODEBUG = f(sg_t3); sg_str sg_t3at SG_NODEBUG = g(sg_t3n);");
        // Only the first place: a second `T sg_t5` (it cannot be, but if it were) is left.
        assert_eq!(marked("int sg_t5 = 1; int sg_t5 = 2;"), "int sg_t5 SG_NODEBUG = 1; int sg_t5 = 2;");
        // Not a declaration, or not sure to be one: left as they are.
        for code in [
            "return sg_t5;",
            "else sg_t5 = 1;",
            "x = (T)sg_t5;",
            "sg_f->sg_u.sg_t1 = 3;",
            "f(0) sg_t2;",
            "int sg_t7 == 3;",
            "int sg_t8 + 1;",
            "int sg_tx = 1; int sg_t = 2; int xsg_t3 = 3; int sg_t3N = 4; int sg_t3_a = 5; int sg_tens5 = 6;",
            "goto sg_t5;",
            "__typeof__(a) sg_t3 = a;",
            "sizeof sg_t3;",
        ] {
            assert_eq!(marked(code), code, "{code}");
        }
        // Text in quotes and comments is passed over, and the declaration after it found.
        assert_eq!(
            marked("print(\"int sg_t1 = 1;\"); /* int sg_t1; */ // int sg_t1;\n'\\''; int sg_t1 = 2;"),
            "print(\"int sg_t1 = 1;\"); /* int sg_t1; */ // int sg_t1;\n'\\''; int sg_t1 SG_NODEBUG = 2;"
        );
        assert_eq!(marked("\"\\\"int sg_t2 = 1;\""), "\"\\\"int sg_t2 = 1;\"");
    }

    /// Choice 2595: a function whose lines of `print` call more than `FAR_OUTPUT` pieces calls
    /// their twins that are not put in place; one with fewer is left as it is; the name of a
    /// piece in a text or a comment is no call, and a name that only starts as one is not one.
    #[test]
    fn many_pieces_of_print_call_the_twins() {
        let line = r#"    { long long sg_t1 = n; sg_out_begin(); sg_out_put("a ", 2); sg_out_int(sg_t1, 1); sg_out_said(); }
"#;
        let few = line.repeat(FAR_OUTPUT / 4);
        assert_eq!(far_output(&few), None);
        let many = line.repeat(FAR_OUTPUT / 4 + 1);
        let far = far_output(&many).expect("more than FAR_OUTPUT calls");
        assert_eq!(far, many.replace("sg_out_begin(", "sg_out_begin_far(").replace("sg_out_put(", "sg_out_put_far(").replace("sg_out_int(", "sg_out_int_far(").replace("sg_out_said(", "sg_out_said_far("));
        let kept = r#"sg_out_put("sg_out_put(", 11); /* sg_out_str( */ // sg_out_int(
sg_out_give(); sg_out_putx(1); sg_out_uint (1, 1); sg_out_str(t);
"#;
        let far = far_output(&(kept.to_string() + &many)).expect("more than FAR_OUTPUT calls");
        assert!(far.starts_with(r#"sg_out_put_far("sg_out_put(", 11); /* sg_out_str( */ // sg_out_int(
sg_out_give(); sg_out_putx(1); sg_out_uint (1, 1); sg_out_str_far(t);
"#), "{}", &far[..200]);
    }
}
