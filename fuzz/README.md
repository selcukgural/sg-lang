# Fuzzing the front end of `sg`

The lexer, the parser, the checker, the consts it finds and the C written from a program must end
with a result or a message on any text, never with a panic, a hang, a stack run out or memory run
out (choices [1323](../design/decisions/2026-11-18.md#slice-115) and [1349-1355](../design/decisions/2026-11-19.md#slice-118)). This crate holds the targets that
try them with libFuzzer. It is a crate of its own, so that `sg` keeps no dependencies, and it is
not part of `cargo test`.

| Target  | What it runs on each input                                                                       |
|---------|--------------------------------------------------------------------------------------------------|
| `parse` | the lexer and the parser (`sg::parser::parse`), which read a file to its end whatever is wrong in it, and the message of an error |
| `check` | all `sg build` does before the C compiler runs (`sg::emit_c_sources`), and the message of an error |
| `examine` | what the language server does with a file being written (`sg::examine`, choices 2516-2520): the parser reads it to its end whatever is wrong in it, the checker reads the tree of what could be read, and the index of the names is built; the message of each mistake |
| `regex` | `Regex` of the language's own module (choice 1468): the input up to its first line break is a pattern compiled when the program runs, the rest a text it is matched against every way (`isMatch`, `find`, `findAll`, `captures`, `replaceAll`, `split`), in the interpreter |
| `inflate` | the decompressors of the language's own module (choice 1492): the first byte chooses DEFLATE, zlib or gzip, the rest is opened with a limit of a megabyte; an input of up to 2 KB is also compressed at the level its second byte chooses and must open into itself, in the interpreter |
| `zip` | the reader of zip archives of the language's own module (choice 1512): the input is written to a file and opened by `ZipReader`, each entry read with a limit of a megabyte; an input of up to 2 KB is also written by `ZipWriter` as an entry stored and one deflated, and must read back as itself, in the interpreter |
| `lsp` | the language server (`sg::lsp::serve`, choice 2678) on what an editor could send: the headers of each message, its `Content-Length`, the JSON of its body and the request it makes; an input whose first byte is odd is a message a line, each given its `Content-Length`. It ends with 0 or 1, never a panic on any of its threads |
| `project` | `sg.project` and `sg.lock` (`sg::project::parse`, `sg::fetch::parse_lock`, choice 2678): a lock read is written again as `sg lock` writes it, and must read back as the same lines |
| `fmt` | `sg fmt` (`sg::fmt::format`, choice 2678): the input up to its first NUL byte is an `sg.format`, the rest the file; what is laid out keeps its tokens and lays out again as itself, and the names against the naming rule are found |

An input that is not UTF-8 is passed over: `sg` does not read such a file. An input of even
length is built as a debug build, one of odd length as a release build. A program is given a path
in a folder that is not there, so `embed` and `extern "./x.c"` find nothing and each input gives
the same on every run.

What counts as a finding: a panic of Rust (the targets are built with debug assertions, so an
overflow that a release build of `sg` would wrap is one), a stack run out, more than 2 GB of
memory, or an input that takes more than 10 seconds. A message of `sg` about the program is the
answer expected. For `fmt` a file laid out that changes when laid out again, or a message that `sg fmt` made a mistake, is a finding too, and for `project` a lock that does not read back as it was. For `regex` a panic of the SG program is a finding as well: a pattern and a text
end with a match or a `RegexError`; for `inflate` too: any bytes end with what they open into or a
`CompressError`; and for `zip`: any bytes end with the entries or a `ZipError`. While the targets are built (`cfg(fuzzing)`), the check of a pattern of `Regex` when
the program is compiled, the one place the compiler runs code (the `std` module's own, choice 1607), may
take 1 000 000 steps instead of 100 000 000 (choice 1352); `sg` itself is built as before.

## Running

It runs in a Linux container with Rust nightly and cargo-fuzz, as a user of its own, not as root.
The image is built once, with the network, and again when `Cargo.lock` changes:

    podman build -t sg-fuzz -f fuzz/Containerfile fuzz

Then, from the folder of the repository, without the network:

    fuzz/run.sh check 10800      # the target and how many seconds; JOBS=6 by default

A volume made when the fuzzing ran as root is given to that user once, as `run.sh` says at its top.
The corpus and what is found are kept in the podman volume `sg-fuzz-data`, not in the repository:
`/data/corpus/<target>` and `/data/artifacts/<target>`. The first run starts the corpus from the
programs of `interpreter/tests/cases` and `interpreter/examples` (for `inflate`, the small programs of
`tests/cases` compressed by gzip; for `zip`, the archives of `packages/compression/tests/zip-suite`; for `lsp`, those programs each opened in a session of an editor, written by `lsp-seeds.pl`; for `project`, the `sg.project` files of the repository and a lock; for `fmt`, the cases of `interpreter/tests/fmt` after their `sg.format` and a NUL byte, and the programs); `sg.dict` gives the fuzzer the
words and marks of the language.

An input that fails is made smaller with `cargo fuzz tmin` and becomes a test in
`interpreter/tests/cases` before it is fixed (choice 1321).

Every target, those of `compiled.sh` below too, runs in turn at night, started by hand (choice 2682):

    fuzz/night.sh 28800              # the seconds for all of them, shared out evenly
    fuzz/night.sh 3600 fmt json      # only the targets named

Each run is stopped, with a line that says so, half an hour past its share, and the end says how many
inputs that fail each target holds and how many are new. It is not a scheduled workflow of GitHub:
the repository is public, and so would be the inputs that crash, before they are fixed. libFuzzer's
`slow-unit-` files are not counted: a machine that stalls a while writes them for inputs that are not
slow.

## Fuzzing the packages compiled

`compiled/` holds, for each official package fuzzed so (choice 2679), a program `harness.sg` that
`export`s `sgFuzz(length)`, with the `sg.project` that takes the package from `packages/`, and a
`seeds.sh` that writes its first corpus. `sg` builds it as a library (`sg build --library`), a debug
build, whose overflow is a panic, with libFuzzer's counters and the address and undefined-behaviour
sanitizers added to its C flags; `driver.c` is libFuzzer's way into it and gives it the input, which
the program takes with a function of an `extern` block given `bytes.pointer()`. What guides the
fuzzer is the branches of the package's own C, and an input takes microseconds, where the targets
above check the program again in the interpreter for each input.

| Package | What it runs on each input |
|---------|----------------------------|
| `json` | `Json.parse` with the default depth and a depth of 4, and a `JsonReader` to the end or its first error; a value read is written by `toJson`, on one line and indented, and each reads back as the same value |
| `encoding` | the bytes written in hex, Base64 (both alphabets) and percent, each read back as the same bytes; as a text, each decoder, what it reads written and read again, and a `decodeInto` that fails leaving the list as it was |
| `unicode` | each of the four normal forms: what is written is in that form and is written again as itself, a text in a form is written as itself, NFC of NFD is NFC and NFKC of NFKD is NFKC |
| `commandline` | a command line, a word a line, read by a declaration with a flag, an option, a word in its place, the words left and `--version`, and the help |
| `http` | through a real connection (choice 2680): a server listens on 127.0.0.1, a client sends it the input after its first byte, closes its sending and reads to the end, while the server reads each request, looks at its method, target, host, version and headers, reads its body and answers it, until the connection ends; the first byte chooses the default limits or limits small enough to be reached. `compiled.sh` gives the container's own network the ports of the connections that ended at once (`tcp_tw_reuse`) and more of them |

What counts as a finding: a panic of the program (the packages give a `Result`, never a panic, for
what they are given), a report of a sanitizer, a leak, more than 2 GB or more than 10 seconds.

    fuzz/compiled.sh json 3600      # json, encoding, unicode, commandline or http, and how many seconds; JOBS=6 by default

It runs in the image of `Containerfile`, which has Clang with libFuzzer, builds `sg` in the volume
(`/data/target-sg`), and keeps the corpus and what is found in `/data/corpus/compiled-<package>`
and `/data/artifacts/compiled-<package>`. The program is linked with the built-ins of compiler-rt,
which the check of a product of two `long`s calls, and `lsan.supp` keeps LeakSanitizer from telling
of what the process that hands out the jobs keeps to its end, in libstdc++, which no program of SG
uses.

## Fuzzing for differences

`difference/` is a crate of its own, with no dependencies, on stable Rust (choices 1324 and
1361-1368). Its generator makes, from a seed, a program of SG that the checker takes, that ends and
whose only output is `print`; the same seed gives the same program on every machine. Each program
is run by the interpreter (the `sg` program, in a process of its own) and compiled as a debug build
under the address and undefined-behaviour sanitizers, and the two must print the same, a panic's
message and its code included; when it does not panic, its release build (`-O2`, under the
undefined-behaviour sanitizer) must print what the debug build printed.

    cargo run --release -- gen 42           # the program of a seed
    cargo run --release -- once 42          # runs it both ways and says what it found
    cargo run --release -- run out 600 4    # seeds one after another, 4 at once, for 600 seconds
    cargo run --release -- reduce 42 small.sg

`SG` names the `sg` program and `CC` the C compiler. In the container, without the network:

    fuzz/difference/run.sh 7200 6

builds `sg` and the generator in the image of the tests and keeps what it finds, with its seed, in
the volume `sg-fuzz-data` (`/data/difference/<date>/found`). A program the checker refuses is kept
in `rejected` and read: the generator wrote what it should not, or the checker is stricter than it
should be. Before it starts, the run builds a small C program with the sanitizers, so that a C
compiler without them stops it at once instead of making every program a finding.

What it writes (stages 1 and 2 of choice 1365): the integer types, `bool`, arithmetic, the bit
operators, conversions, comparisons, `if`, `?:`, `match`, `for` and `while`, functions, recursion, arrays,
consts (made of operators and casts, masked so that none overflows, since a const calls no function),
`print` with a format, `ICopyable` structs, enums and `match` on them, `T?` (with `??` and with `x is not null ? x : n`), lists, text,
functions that give a `Result`, and `select` (choice 1987), written so that what is printed does not hang on which of the arms ready
together runs, which is random in compiled code: two channels summed until both have ended, a value from the one arm that can go on,
an arm that sends, and a token cancelled while nothing can go on, the arms in any order; and waits nothing could end (a
receive, a send into a full channel, a `select`), whose panic of a deadlock must be the same in both, rarely since it ends the
program, and the same waits ended by the clock of a token (choice 2009).

With `--borrow` first (`BORROW=1` for `run.sh`), the programs borrow (stage 3, choice 1593,
`src/borrow.rs`): `read` and `ref` borrows of texts and lists kept in variables, in struct fields, in
lists and arrays of structs and in `IDisposable` values; given to functions as they are and lent again,
and a range of a list lent as `ref` beside a range that may be of the same list (1610), with ends that
are numbers or found when the program runs, in one call or in two variables (2011-2015);
taken out of what a call returns and beside a call that changes what they borrow in the parts of one
value; and the texts and lists they borrow from changed, replaced and moved, in `if`, `match`, `for`
over a range, a list or a `shared` list, and `while` whose condition changes a list, with `break` and
`continue`. These programs are not written to be right: while the checker refuses one, the statement
its first error names is taken away, so what is run keeps the borrows and changes nearest the rules.
Every text is long enough for the heap and every change frees what it replaced, so a borrow the
checker let live past a change reads freed memory, and the address sanitizer says so.

    cargo run --release -- --borrow once 42      # fitted, then run both ways
    cargo run --release -- --borrow gen 42       # the program as fitted (with SG), or as written

The first refusal of a program for anything but borrowing or a value never read is the generator's
mistake, kept in `rejected`. Moves of other values than lists, and tasks, come later.
