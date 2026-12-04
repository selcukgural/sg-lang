# Decisions, slice by slice

SG is built in slices: each adds one piece of the language, its library or its tools, in the checker, the
interpreter and compiled code, with tests. Before a slice, the questions it raises are put to the author with
a recommended answer; what is approved is written here, in the words it was approved in, with what was found
while the slice was built and how it was tested. This folder is that record, one file per day.

- The decisions that shape the language itself (its rules, its types, its library as designed) are in
  [the decisions by topic](../rules/README.md); the files here hold the smaller
  choices made while building it, and the reasons.
- From the sixteenth slice on, every choice has a number that runs across all slices (`choice 886`, `1340`); the
  code, the tests and the other documents cite them by it. The first fifteen slices number their rules from 1
  each. A few numbers are not here: choices about the design itself (703-718, for one) went straight into 04.
- To find a choice by its number, look for it in the column *Choices* below, or search this folder for `886.`;
  a choice approved in one slice is sometimes written in a later one, so the ranges of two slices can overlap.
- What is not built yet is in the interpreter's [Not here yet](../../interpreter/docs/not-here-yet.md).

## By day

| Day | Slices | What |
|---|---|---|
| [12 November 2026](2026-11-12.md) | 1–23 | The first slices of the interpreter (the grammar, structs, enums, `Result`, collections, the borrow check), and the C back end begins. |
| [13 November 2026](2026-11-13.md) | 24–39 | Collections, printing and modules compiled; arrays and slices; the number types; text; files and the command line. |
| [14 November 2026](2026-11-14.md) | 40–57 | Patterns and narrowing, bytes, the overflow checks of a checked build, `shared` and `weak`, tasks and `locked`. |
| [15 November 2026](2026-11-15.md) | 58–76 | Tasks compiled, async, the network, raw memory, calling C, the clock, random numbers, paths. |
| [16 November 2026](2026-11-16.md) | 77–91 | Other programs, the Unicode tables, datagrams, the async pool, and the slices that reach what C reaches: C files, callbacks, SQLite, libcurl, signals, the layout of C, atomics, libraries for C. |
| [17 November 2026](2026-11-17.md) | 92–105 | Building without an operating system and a kernel in QEMU, Windows, consts and statics. |
| [18 November 2026](2026-11-18.md) | 106–117 | Named loops, numbered enums, `with` and `?.`, files, `<math.h>`, channels, dates, and the first review of safety. |
| [19 November 2026](2026-11-19.md) | 118–129 | Fuzzing and mutants, editors, the web site, and the library: hex, Base64, CRC-32, SHA-256, the command line, JSON, a log. |
| [20 November 2026](2026-11-20.md) | 130–144 | Regular expressions, compression, zip, real programs, packages, and the fixes of the second review of safety. |
| [21 November 2026](2026-11-21.md) | 145–152 | A const without calls, `copyFrom`, the normal forms of Unicode, default values of parameters, and `std` measured against Rust and Zig. |
| [22 November 2026](2026-11-22.md) | 153–158 | Time, random numbers and the log measured against Rust and Zig; the network; an exit with an error lets its tasks go; servers measured against Rust, Zig and C; a loop of the network on each thread; a group of tasks, limits and a graceful end for a server. |
| [23 November 2026](2026-11-23.md) | 159, 160, 161, 162, 163, 164, 165 | A list of borrows, a reader that lends slices and a send of several pieces for a server; what the servers stand, and where they break; a slice that may be missing and a linked source; `std/http`, the server's side of HTTP/1.1; the command line, the environment and paths measured; a search in any case and the DFA's reads; a search from the inner text. |
| [24 November 2026](2026-11-24.md) | 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177 | A `jq` of JSON in SG, Rust and Zig, held to jq 1.8.2; a reader of JSON's tokens, `Clonable` and `makeUnique`, `try` in an argument of compiled code, `(?x)`, and a stack of 1 GB that says when it overflows; what the interpreter and the JSON of `std` walk, walked with a loop; JSON read and written by a recursion until the stack runs low; the walks of the interpreter measured, and a sort that was quadratic; a large frame touched only near the bottom of the stack; the numbers of `jq` read and written one way in its three versions; its three versions held to jq 1.8.2 by both suites; `Regex` held to Rust's `regex` and PCRE2, and lines and patterns of bytes that may not be UTF-8; a search in any case by its two rarest bytes; a store of keys and values with a log, a file put on the disk and a list as a key; a pool of workers that hashes files; a file server under load, the calls of the file system as tasks and what HTTP needs to send a file. |
| [25 November 2026](2026-11-25.md) | 178, 179, 180, 181 | What each request costs a server: a file opened only when it is a regular one, and the info of an open file; a GIF tool held to gifsicle; the lookup of a `HashMap` as hashbrown's; an interpreter of Lox held to clox, with the bits of a `double`, `%e` and `%g`, and a hash of a key of a fixed size. |
| [26 November 2026](2026-11-26.md) | 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197 | A static program with musl linked in, measured against glibc and set aside; the descriptors a started program must not get, also with musl and an older glibc; flags of C on every build; a compiled program in the debugger, on the lines of SG; names of the system that are not text; sockets of the machine, the options of a connection, one side closed, pieces written to a file; links, permissions, the lock of a file and a file in memory; `select`, waiting on several channels at once; the panic of a program whose every task waits, compiled too; two `ref` windows of one list at once; four places the borrow check let through, closed; the streams of a program, programs joined by pipes, a look without waiting, a program let go of, programs by their numbers; groups, sessions, the signals of job control and a job in front at the terminal. |
| [27 November 2026](2026-11-27.md) | 198, 199, 200 | A program at a terminal made for it, the raw mode of a terminal, and its size; issues 10 and 7: a pipe of another program read and written at once in the interpreter, and the writers of the standard streams into a pipe no one reads; watching a folder; a folder as the root of paths from outside, one file read and written through one opening, and a file with no name |
| [28 November 2026](2026-11-28.md) | fixes of issues, 201, 202, 203 | The open `bug` issues fixed, with their tests, documents and pages: messages that name the way out, and the rules they found (#15–#51); JSON, regular expressions, compression and HTTP leave `std` as official packages, then hex and Base64, the command line and the normal forms of Unicode (202); small functions written `static inline` in C (203) |
| [29 November 2026](2026-11-29.md) | 204, 205, checks left, not taken, datagrams, `swap` | What nothing calls is left out of the C: smaller C, and no threads for a program without tasks; the ownership rules from four core rules, `from this` by default, `share x` only, `File.open` and `File.create`; a tool that lists the bounds checks left after the C compiler, by line of SG; `: Clonable` and `readonly` kept, values sized by their variant not taken; the rest of the datagrams; `swap`; what `sg build` refused, compiled; when a value with no name ends; `Memory.reallocate`; `Memory.offsetOf`; `packed(N)` and an alignment on a field; a place in raw memory lent; waiting on an atomic value and a time limit on `lock ... when`; speed measured against Zig built ReleaseFast; arrays of arrays; a stack of 1 GB less 1 MB; SIMD through a door |
| [30 November 2026](2026-11-30.md) | fixes, the needs of the preview | XML left to the community; on macOS a change made after a `Lost` is told; the tests that failed now and then on a busy machine, made to hold; what the preview needs; a borrow does not leave an arm whose values have ended; `sortBy` and the searches by a function; the path in `IoError`; 2436 withdrawn; `sg fmt`; the naming rule; the small leftovers; several mistakes told at once; what the requests of the language server stand on; the type under the cursor and where a name is declared; the outline of a file, the comment over a declaration and the members of the language; the places a name is used, and renaming it; a file that does not read; the values of a compiled program in gdb and lldb; the icon of `.sg` files, and of the extension in a store; a tree-sitter grammar held to the compiler; the titles of the site's pages; an extension for Zed in `editors/zed` (proposed) |
| [1 December 2026](2026-12-01.md) | the language server, the tagline and the front page | A declaration that is wrong is left out and the program checked again without it, for what the editor shows of the names; the nearest name to one that is not known offered as a guess; the hints of the lexer and the parser that are certain made into fixes, and the checker's most met, then those whose code goes in the definition or the signature; what may be written at the cursor offered, from the text checked again with a made-up name there; the parameters of the call the cursor is in shown; what the language does or makes for a type, and its functions, shown with the rows of the library; the names coloured by what they mean, and the parts of a file that fold found by its tokens; the type of a `var` shown after the word, and the names of every program checked found by their letters; going to the declaration of a name as to its definition; lenses that run the program and each test, `sg test --only` that runs the tests of one name, and the places of each declaration counted above it; the calls into a function and out of it, and going from an interface of the language to the types that say it and their methods; the tagline "A small, memory-safe systems programming language.", the front page with the logo in the middle and Install and The SG Book under it, the menu in the middle, the names of the reference in groups that fold, and the text of the front page naming no other language. |
| [2 December 2026](2026-12-02.md) | the editors, the runtime's C | A program and one test debugged from the editor with no configuration written: a lens "Debug" and a type of debugging `sg` in VS Code, a locator in Zed, the formatters found by the extension; `sg build --test --only "name"`; nothing of an editor in `sg`; the runtime's C of compiled programs in files of its own, the C written the same byte for byte; what a program carries of the runtime named, told in the book and held by a test; a function of a thousand lines of `print` compiled in 2 s, not 14; the compiler's Rust 388 lines shorter, nothing it does changed; `Type.func(...)` in a `lock` block held to the rule; `sg fmt --settings-used` reads `sg.format` as `sg fmt` does; `HttpOptions.bodyTimeout` bounds the whole of a body; a line feed alone refused where it could be read otherwise; borrows a part gave up and four faults of `http`, found by a security review; a panic in a task of a `TaskGroup` ends that task alone; the calls the language makes (`==` calling `equals`) held to the rule of a `lock` block; CRC-32, Adler-32, SHA-256 and HMAC stay in `std`, the reason written; a project's files read as given by anyone; a file under a root on Windows taken only when it is the one the walk found; a long file, many statics, arms or mistakes costing each the same, and at most 1,000 mistakes told; `makeUnique` asked in one step beside tasks, a buffer of 2 GiB moved in parts, a receive of a datagram into no room, and only its streams to a program started beside tasks. |
| [3 December 2026](2026-12-03.md) | the interpreter, the editor, the library | On macOS a program started by the interpreter under a limit of a million open files took a tenth of a second, the child marking every number up to the limit; it asks the system what is open and takes three thousandths. What an editor is offered in a file among thousands of others read them all for a hint it never shows, 74 ms a question; it reads none and takes one. Three programs of the tests were run by the interpreter alone, the back end giving no C for `Directory.createAllAsync`, and nothing said so: a program given no C is written in the test, or the test fails; `<` on two `shared` values is compiled. `Directory.watchAll` read the folders under the watched one by their paths, so one that became a link meanwhile was read through it: each is opened by its name in the folder that holds it, and one that cannot be opened or watched is a `Lost`. A tag of folders with nothing in them kept git listing for ever: git lists folders too, runs no longer than it is given and ends with `sg`; one run fetches within limits, and the cache is the user's own. A line under a mistake, the name of a file, the message of a panic and the path of an error went to the terminal as they came: what `sg` and the run time write of a text from outside has what is not seen, or drives the terminal, by its code, and a line of a message after the first stands four spaces in. A text inside a list or a struct is printed by one rule in both back ends, where compiled code let C1 and the marks of direction through. The name of a test has no character that is not seen, so two names that read the same are one, and the characters a package's text may not hold are that same list. A source file has no character that turns the direction of the text as itself, in a comment or a text: it is written by its code. A struct of structs is asked about once and not once for every way to reach a part, a static known when the program is compiled lies in it up to 64 MB and is found at its first use above, an array of one value is that value and how many, and zeros are not written into the program. A value takes at most 2^60 - 1 bytes, what Clang takes for a struct, where a type of up to 2^61 - 1 was taken by the checker and refused by C. The lock of a large `static locked` array of zeros is set up where the static is first used, so the zeros are not in the file of the program. How the interpreter is to keep lists, arrays and slices of numbers as their bytes is chosen, and the first step is in: one type behind the three, and a list let go with no more memory than it took, 1.4 GB for sixteen million bytes where it took 2.2. A `DirectoryRoot` keeps paths and symbolic links inside its folder, and a hard link is written down as the file itself; a C file of the program is trusted as any C that is built is. A pull request runs the tests of Linux and Windows, without a merge waiting for them, a run of `main` that has started goes to its end, vcpkg is the pinned one, and the images of the tests are pinned by digest and run as a user of their own. Within the hour a pull request runs no test, a change no test reads runs none on `main` either, and Dependabot gathers its updates; a push to `main` is compared with the last run that passed, so what a run GitHub stopped while it waited would have tested is tested by the next. What a program at a terminal made for it wrote is kept until it is read on macOS too, where it was lost when the program ended first. On a busy macOS changes of different names are not told in the order they were made, and a test of the watcher that counted on it waits for what it needs. What an editor sends the language server, `sg.project`, `sg.lock`, `sg fmt` and five official packages are fuzzed, the packages compiled under the sanitizers; the first thing found, that `sg fmt` refused a file without a line end at its end, is fixed |
| [4 December 2026](2026-12-04.md) | the interpreter | A value a `match` took, nested eight million deep, overflowed the interpreter's stack of 1 GB when the arm ended: it is let go with the interpreter's own list, as every other value is. Compiled code added zero to the address of a text that holds no memory, which C leaves undefined; it adds nothing there. A folder of a fetch that git stopped, still written in by what git started, is taken away again for up to two seconds. CodeQL reads a push to `main` and the repository once a week, not each pull request. A test of a standard error no one reads runs a case that went on again, three times in all. The interpreter lends C the items of a list kept as their bytes as a copy of those bytes, where it made them cells for good. A round of a loop in the interpreter keeps the cell of its name from round to round, and two integers go straight to the arithmetic: 76 ns a round where it took 129. A test of the servers of the server lane that failed left its server running; it ends it first. Compiled code drops a value nested deeper than 256 calls of its drops from a list on the heap, in the same order, so no value overflows a stack, and a link whose next link is its first field drops its fields in their order. `use std.time` is told as `use std` is, and a line `import time` that a module is named with `use` and that `std` needs no line. The order of the operators is written in one table, with no choice made. The pages of packages say which version is in use and what holds it to its files, and a `local` line alone stays an error. `from x import y` and `import "x"` are told as `import x` is. The C sg writes turns off the C compiler's warning of a value compared with itself. `using System` and `#include <stdio.h>` are told that a module is named with `use`. `distinct UserId = long` makes a number type under a name of its own, which mixes with no other number without a cast |

## Every slice

### 12 November

| Slice | What it decided | Choices |
|---|---|---|
| [1](2026-11-12.md#slice-1) | The grammar without semicolons | its own 1–4 |
| [2](2026-11-12.md#slice-2) | Struct literals in conditions, `ref` variables, looking without taking | its own 1–3 |
| [3](2026-11-12.md#slice-3) | Methods, names and `take` | its own 1–6 |
| [4](2026-11-12.md#slice-4) | `is` and `match` | its own 1–6 |
| [5](2026-11-12.md#slice-5) | `Result`, `Ok` and `Error` | its own 1–7 |
| [6](2026-11-12.md#slice-6) | Bytes, characters, text indexes and ranges | its own 1–8 |
| [7](2026-11-12.md#slice-7) | `Copyable` and `Formattable` | its own 1–7 |
| [8](2026-11-12.md#slice-8) | `List` and `HashMap` | its own 1, 3–11 |
| [9](2026-11-12.md#slice-9) | `HashSet`, and a collection is not changed inside its own `for` | its own 1–2 |
| [10](2026-11-12.md#slice-10) | `Equatable`, `Hashable` and `Comparable` | its own 1–9 |
| [11](2026-11-12.md#slice-11) | `test` blocks | its own 1–6 |
| [12](2026-11-12.md#slice-12) | Function values | its own 1–4 |
| [13](2026-11-12.md#slice-13) | The borrow check, first part: borrows that do not go together | its own 1–6 |
| [14](2026-11-12.md#slice-14) | The borrow check, second part: a borrow does not outlive its owner | its own 1–6 |
| [15](2026-11-12.md#slice-15) | The borrow check, third part: types that carry a borrow | its own 1–7 |
| [16](2026-11-12.md#slice-16) | The C back end | 1–6 |
| [17](2026-11-12.md#slice-17) | Compiled: text and owned values | 7–11 |
| [18](2026-11-12.md#slice-18) | Compiled: the heap and missing values | 12–17 |
| [19](2026-11-12.md#slice-19) | Compiled: enums and `match` | 18–26 |
| [20](2026-11-12.md#slice-20) | Compiled: `Result` and `try` | 27–32 |
| [21](2026-11-12.md#slice-21) | Compiled: `List<T>` | 33–38 |
| [22](2026-11-12.md#slice-22) | Compiled: writing and comparing | 39–43 |
| [23](2026-11-12.md#slice-23) | Compiled: types that carry a borrow, function values | 44–47 |

### 13 November

| Slice | What it decided | Choices |
|---|---|---|
| [24](2026-11-13.md#slice-24) | Compiled: `HashMap` and `HashSet` | 48–53 |
| [25](2026-11-13.md#slice-25) | Printing without an allocation, values that have no name | 54–59 |
| [26](2026-11-13.md#slice-26) | Modules: `use`, `public`, `readonly` | 60–72 |
| [27](2026-11-13.md#slice-27) | Modules in compiled code, a `read T?` that a function gives back | 73–77 |
| [28](2026-11-13.md#slice-28) | A `match` inside an expression | 78–82 |
| [29](2026-11-13.md#slice-29) | The test command on compiled code | 83–89 |
| [30](2026-11-13.md#slice-30) | Slices and fixed-size arrays | 90–103 |
| [31](2026-11-13.md#slice-31) | Arrays and slices in compiled code | 104–112 |
| [32](2026-11-13.md#slice-32) | The bit operators, numbers in hex and binary | 113–124 |
| [33](2026-11-13.md#slice-33) | The other integer types | 125–137 |
| [34](2026-11-13.md#slice-34) | `float` and `double` | 138–152 |
| [35](2026-11-13.md#slice-35) | The tools for numbers | 153–166 |
| [36](2026-11-13.md#slice-36) | Text: `char`, going over a text, trimming and searching | 167–181 |
| [37](2026-11-13.md#slice-37) | Building a text piece by piece | 182–191 |
| [38](2026-11-13.md#slice-38) | Files, the input and the command line | 192–204 |
| [39](2026-11-13.md#slice-39) | Files read and written piece by piece | 205–215 |

### 14 November

| Slice | What it decided | Choices |
|---|---|---|
| [40](2026-11-14.md#slice-40) | Appending, and bytes read and written piece by piece | 216–222 |
| [41](2026-11-14.md#slice-41) | Writing a number: a width and a letter, `parseHex` | 223–233 |
| [42](2026-11-14.md#slice-42) | `list.addAll(slice)`, `sort` and `reverse` on arrays | 234–241 |
| [43](2026-11-14.md#slice-43) | Patterns inside patterns, `match` on text, methods on enums | 242–253 |
| [44](2026-11-14.md#slice-44) | `or`, ranges, `null`, `true` and `false` in patterns | 254–262 |
| [45](2026-11-14.md#slice-45) | The names of `is`, narrowing along `&&` and `||` | 263–269 |
| [46](2026-11-14.md#slice-46) | The order of an assignment | 270–274 |
| [47](2026-11-14.md#slice-47) | `replaceAll` and `repeat` | 275–281 |
| [48](2026-11-14.md#slice-48) | The value of a built-in method that is not used | 282–286 |
| [49](2026-11-14.md#slice-49) | Narrowing under `!` and after a `while` | 287–292 |
| [50](2026-11-14.md#slice-50) | The names of `is not`, the names seen after an `if` or a `while` | 293–300 |
| [51](2026-11-14.md#slice-51) | Numbers read out of bytes and written into them | 301–308 |
| [52](2026-11-14.md#slice-52) | The overflow test of an index written `a + c` | 309–314 |
| [53](2026-11-14.md#slice-53) | The overflow tests of a sum kept in a loop | 315–321 |
| [54](2026-11-14.md#slice-54) | `shared`, `weak` and type aliases | 322–333 |
| [55](2026-11-14.md#slice-55) | `shared checked`, the `as` blocks and the leak report | 334–346 |
| [56](2026-11-14.md#slice-56) | `shared`, `weak` and `shared checked` in compiled code | 347–355 |
| [57](2026-11-14.md#slice-57) | Tasks, `locked` and `lock` | 356–370 |

### 15 November

| Slice | What it decided | Choices |
|---|---|---|
| [58](2026-11-15.md#slice-58) | Tasks, `locked` and `lock` in compiled code | 371–383 |
| [59](2026-11-15.md#slice-59) | Async, first part: async functions, `await`, `Task.delay` | 384–402 |
| [60](2026-11-15.md#slice-60) | Async, second part: cancellation, async input and output | 403–416 |
| [61](2026-11-15.md#slice-61) | Async, third part: async functions, delays and cancellation compiled | 417–431 |
| [62](2026-11-15.md#slice-62) | Async, fourth part: async input and output compiled | 432–440 |
| [63](2026-11-15.md#slice-63) | Async, fifth part: `Task.whenAll` and `Task.whenAny` | 441–452 |
| [64](2026-11-15.md#slice-64) | Async, sixth part: streams the async way | 453–465 |
| [65](2026-11-15.md#slice-65) | The network: `TcpListener`, `TcpStream`, a cancel that ends a wait | 466–479 |
| [66](2026-11-15.md#slice-66) | Lines over a connection | 480–490 |
| [67](2026-11-15.md#slice-67) | Checking UTF-8 a block at a time | 491–495 |
| [68](2026-11-15.md#slice-68) | Printing a fractional number with Dragonbox | 496–500 |
| [69](2026-11-15.md#slice-69) | Raw memory: `raw T`, `unsafe`, `Memory` | 501–516 |
| [70](2026-11-15.md#slice-70) | Calling C: `extern` blocks, `CString`, `buffer.pointer()` | 517–530 |
| [71](2026-11-15.md#slice-71) | `Disposable` and `Closable`, opaque C types, C structs by value | 531–544 |
| [72](2026-11-15.md#slice-72) | The clock | 545–555 |
| [73](2026-11-15.md#slice-73) | Random numbers | 556–566 |
| [74](2026-11-15.md#slice-74) | Folders, paths and the environment | 567–580 |
| [75](2026-11-15.md#slice-75) | Three leftovers, and compiled C without warnings | 581–587 |
| [76](2026-11-15.md#slice-76) | A variable nothing reads is a compile error | 588–596 |

### 16 November

| Slice | What it decided | Choices |
|---|---|---|
| [77](2026-11-16.md#slice-77) | Running another program and waiting for it | 597–616 |
| [78](2026-11-16.md#slice-78) | A program talked to while it runs, the async way | 617–634 |
| [79](2026-11-16.md#slice-79) | The Unicode tables: what a character is, case, comparing without case | 635–647 |
| [80](2026-11-16.md#slice-80) | Datagrams: `UdpSocket`, `SocketAddress` | 648–666 |
| [81](2026-11-16.md#slice-81) | The pool of async tasks waits on the loop of the network | 667–677 |
| [82](2026-11-16.md#slice-82) | A socket goes on the loop of the network once | 678–689 |
| [83](2026-11-16.md#slice-83) | A queue for each thread of the pool, and stealing | 690–702 |
| [84](2026-11-16.md#slice-84) | A C file beside the program, the variables of C, `errno` | 719–730 |
| [85](2026-11-16.md#slice-85) | Functions of SG that C calls, pointers to functions of C | 731–749 |
| [86](2026-11-16.md#slice-86) | Functions of C with a varying count of arguments, SQLite | 750–760 |
| [87](2026-11-16.md#slice-87) | libcurl behind a safe module | 761–778 |
| [88](2026-11-16.md#slice-88) | Signals | 779–799 |
| [89](2026-11-16.md#slice-89) | The layout of C | 800–829 |
| [90](2026-11-16.md#slice-90) | Atomics and `volatile` | 830–859 |
| [91](2026-11-16.md#slice-91) | A library built from SG for C to call | 860–885 |

### 17 November

| Slice | What it decided | Choices |
|---|---|---|
| [92](2026-11-17.md#slice-92) | A name that hides another | 886–894 |
| [93](2026-11-17.md#slice-93) | Building without an operating system | 895–913 |
| [94](2026-11-17.md#slice-94) | A kernel in QEMU | 914–927 |
| [95](2026-11-17.md#slice-95) | What Windows needs of the language | 943–962 |
| [96](2026-11-17.md#slice-96) | Where libraries lie, tests without `fork` | 963–979 |
| [97](2026-11-17.md#slice-97) | The base of Windows | 980–998 |
| [98](2026-11-17.md#slice-98) | Threads, tasks, locks, atomics and async on Windows | 999–1014 |
| [99](2026-11-17.md#slice-99) | The network and async input and output on Windows | 1015–1031 |
| [100](2026-11-17.md#slice-100) | Other programs and signals on Windows | 1032–1049 |
| [101](2026-11-17.md#slice-101) | C on Windows | 1050–1067 |
| [102](2026-11-17.md#slice-102) | Everything tested on Windows, measured against C | 1068–1079, 1120–1123 |
| [103](2026-11-17.md#slice-103) | Consts | 1109–1119 |
| [104](2026-11-17.md#slice-104) | Calls in a const | 1124–1134 |
| [105](2026-11-17.md#slice-105) | Statics | 1135–1147 |

### 18 November

| Slice | What it decided | Choices |
|---|---|---|
| [106](2026-11-18.md#slice-106) | Loops with a name, counting down, raw text, `const assert` | 1157–1166 |
| [107](2026-11-18.md#slice-107) | An enum with numbers, the bits of an integer | 1184–1192 |
| [108](2026-11-18.md#slice-108) | The default value of a field, `with`, `?.` | 1202–1210 |
| [109](2026-11-18.md#slice-109) | Seeking in a file, `File.openWrite`, `File.createTemp` | 1215–1223 |
| [110](2026-11-18.md#slice-110) | The rest of `<math.h>`, `abs`, `clamp`, saturating operations | 1241–1248 |
| [111](2026-11-18.md#slice-111) | `binarySearch`, `lowerBound`, `upperBound` | 1255–1258 |
| [112](2026-11-18.md#slice-112) | `lock ... when` | 1266–1275 |
| [113](2026-11-18.md#slice-113) | Channels | 1276–1299 |
| [114](2026-11-18.md#slice-114) | The local time zone, writing and reading dates | 1300–1317 |
| [115](2026-11-18.md#slice-115) | Making it sturdier: a safety review, fuzzing, mutants, tests of `sg` | 1318–1331 |
| [116](2026-11-18.md#slice-116) | Fixing what the first safety review found | 1332–1339, 1341–1346 |
| [117](2026-11-18.md#slice-117) | The rules of borrowing, first part | 1340, 1347–1348 |

### 19 November

| Slice | What it decided | Choices |
|---|---|---|
| [118](2026-11-19.md#slice-118) | Fuzzing the front end, mutants of the rules of safety | 1349–1360, 1377–1382, 1391 |
| [119](2026-11-19.md#slice-119) | Fuzzing for differences | 1361–1368 |
| [120](2026-11-19.md#slice-120) | Support for editors | 1369–1376 |
| [121](2026-11-19.md#slice-121) | The web site | 1383–1390, 1392 |
| [122](2026-11-19.md#slice-122) | What the web site teaches | 1393–1397 |
| [123](2026-11-19.md#slice-123) | What writing the site found in `sg` | 1398–1405 |
| [124](2026-11-19.md#slice-124) | The library: hex and Base64 | 1406–1407 |
| [125](2026-11-19.md#slice-125) | The library: CRC-32 | 1408, 1414–1415 |
| [126](2026-11-19.md#slice-126) | The library: SHA-256 and HMAC | 1409, 1418–1422 |
| [127](2026-11-19.md#slice-127) | The library: the command line | 1410, 1423–1433 |
| [128](2026-11-19.md#slice-128) | The library: JSON | 1411, 1434–1446 |
| [129](2026-11-19.md#slice-129) | The library: a log | 1412, 1416–1417, 1447–1456 |

### 20 November

| Slice | What it decided | Choices |
|---|---|---|
| [130](2026-11-20.md#slice-130) | The library: regular expressions | 1457–1481 |
| [131](2026-11-20.md#slice-131) | The library: compression | 1482–1500 |
| [132](2026-11-20.md#slice-132) | The library: zip archives | 1501–1524 |
| [133](2026-11-20.md#slice-133) | Real programs: `grep` and `wc` | 1525–1542 |
| [134](2026-11-20.md#slice-134) | What the trials found, first: printing | 1543–1546 |
| [135](2026-11-20.md#slice-135) | A `print` that cannot write | 1547–1548 |
| [136](2026-11-20.md#slice-136) | What the trials found, second: reading lines, searching for a plain text | 1549–1554 |
| [137](2026-11-20.md#slice-137) | Packages, first: the project file, packages from folders, `internal` | 1555–1570 |
| [138](2026-11-20.md#slice-138) | Packages, second: fetching, the lock, the cache and the commands | 1571–1588 |
| [139](2026-11-20.md#slice-139) | The second safety review, first: packages | 1590–1591 |
| [140](2026-11-20.md#slice-140) | The second safety review, second: the rules of borrowing | 1592 |
| [141](2026-11-20.md#slice-141) | The second safety review, third: a generator of programs that borrow | 1593 |
| [142](2026-11-20.md#slice-142) | The second safety review, fourth: modules of `std` that read what others write | 1594 |
| [143](2026-11-20.md#slice-143) | The second safety review, fifth: compiled code and its runtime | 1595, 1601–1603 |
| [144](2026-11-20.md#slice-144) | The second safety review, sixth: the tool itself | 1596, 1604 |

### 21 November

| Slice | What it decided | Choices |
|---|---|---|
| [145](2026-11-21.md#slice-145) | A const calls no function | 1606–1608 |
| [146](2026-11-21.md#slice-146) | A `ref` range counted in a call, `copyFrom`, the Pike machine | 1597–1598, 1609–1610 |
| [147](2026-11-21.md#slice-147) | The normal forms of Unicode | 1599, 1611–1615 |
| [148](2026-11-21.md#slice-148) | The default values of parameters, the depth of written JSON | 1600, 1617–1628 |
| [149](2026-11-21.md#slice-149) | `std` measured against Rust and Zig, first: JSON | 1629–1640 |
| [150](2026-11-21.md#slice-150) | Compression and zip measured against Rust and Zig | 1642–1652 |
| [151](2026-11-21.md#slice-151) | SHA-256, HMAC, CRC-32 and Adler-32 measured against Rust and Zig | 1653–1658 |
| [152](2026-11-21.md#slice-152) | Hex, Base64 and Unicode measured against Rust and Zig | 1659–1666 |
| [153](2026-11-22.md#slice-153) | Time, random numbers and the log measured against Rust and Zig | 1667–1677 |
| [154](2026-11-22.md#slice-154) | The network measured against Rust and Zig | 1678–1690 |
| [155](2026-11-22.md#slice-155) | An exit with an error lets its tasks go | 1691–1696 |
| [—](2026-11-22.md#golden-tests-several-at-a-time) | The golden tests built and run several at a time | 1697 |
| [156](2026-11-22.md#slice-156) | The server lane: servers measured against Rust, Zig and C | 1698–1707 |
| [157](2026-11-22.md#slice-157) | The scheduler of the server lane: a loop of the network on each thread | 1708–1714 |
| [158](2026-11-22.md#slice-158) | What a server needs of the library, first: a group of tasks, limits and a graceful end | 1715–1730 |
| [159](2026-11-23.md#slice-159) | What a server needs of the library, second: a list of borrows, a reader that lends slices, `writev` | 1731–1749 |
| [160](2026-11-23.md#slice-160) | What the servers stand, and where they break | 1750–1764 |
| [161](2026-11-23.md#slice-161) | A slice that may be missing, and a linked source | 1774–1775 |
| [162](2026-11-23.md#slice-162) | `std/http`: the server's side of HTTP/1.1 | 1765–1773, 1776–1794 |
| [163](2026-11-23.md#slice-163) | The command line, the environment and paths, measured; `Path.push` | 1795–1802 |
| [164](2026-11-23.md#slice-164) | A regular expression that reads every byte: a search in any case, and the DFA's reads | 1803 |
| [165](2026-11-23.md#slice-165) | A search from the inner text, as Rust's | none |
| [166](2026-11-24.md#slice-166) | A `jq` of JSON; a reader of JSON's tokens; `Clonable` and `makeUnique`; `try` in an argument; `(?x)`; a stack of 1 GB that says when it overflows | 1804–1826 |
| [167](2026-11-24.md#slice-167) | What the interpreter and the JSON of `std` walk, walked with a loop | 1827–1831 |
| [168](2026-11-24.md#slice-168) | The JSON of `std` read and written by a recursion, with a list where the stack runs low | 1832–1834 |
| [169](2026-11-24.md#slice-169) | The walks of the interpreter measured: they stay on their list, made at once where a value has no deeper parts | 1835 |
| [170](2026-11-24.md#slice-170) | A large frame touched only where it may reach the bottom of the stack | 1836 |
| [171](2026-11-24.md#slice-171) | A number's `double` worked out when wanted, a whole number written as an integer, in the three versions of `jq` | 1824, 1825, 1837 |
| [172](2026-11-24.md#slice-172) | The three versions of `jq` pass each other's suites, kept in `trials/jq/tests` | 1839 |
| [173](2026-11-24.md#slice-173) | `Regex` held to Rust's `regex` and PCRE2; lines and patterns of bytes that may not be UTF-8 | 1840–1843 |
| [174](2026-11-24.md#slice-174) | A search in any case by its two rarest bytes; a text that starts every match | none |
| [175](2026-11-24.md#slice-175) | A store of keys and values with a log; `syncData`, `sync`, `setLength` and `Directory.sync`; a `List` as the key of a map | 1844–1853 |
| [176](2026-11-24.md#slice-176) | A pool of workers that hashes files, as GNU's `sha256sum` writes them; `Task.processorCount()` | 1854–1860 |
| [177](2026-11-24.md#slice-177) | A file server under load; the calls of the file system as tasks; `Percent`, the dates of HTTP, an answer of a known length; the disk asked where the kernel will not wait | 1861–1872 |
| [178](2026-11-25.md#slice-178) | What each request costs a server; `File.openRegular` and `reader.info()` | 1873 |
| [179](2026-11-25.md#slice-179) | A GIF tool in SG, Rust and Zig, held to gifsicle | 1874–1881 |
| [180](2026-11-25.md#slice-180) | The lookup of a `HashMap` and a `HashSet` as hashbrown's; a key of four bytes hashed in one block | 1882 |
| [181](2026-11-25.md#slice-181) | An interpreter of Lox held to clox; `toBits` and `fromBits`, `%e` and `%g` in `$"..."`, a hash of a key of a fixed size as foldhash | 1883–1894 |
| [Showcase](2026-11-25.md#the-showcase) | gifsicle written in SG, in a repository of its own | 1895–1900 |
| [182](2026-11-25.md#slice-182) | Whether a stream is a terminal: `isTerminal()` | 1901 |
| [183](2026-11-25.md#slice-183) | The conditional operator `?:` | 1910–1916 |
| [184](2026-11-25.md#slice-184) | A type alias written `alias`, not `using` | 1918–1920 |
| [185](2026-11-25.md#slice-185) | An index counted from the end, `xs[^1]` | 1921–1926 |
| [186](2026-11-26.md#slice-186) | A static program with musl, measured and set aside; a started program gets no other descriptor where the C library cannot close them | 1927–1934, 1940, 1942 (1932 built) |
| [187](2026-11-26.md#slice-187) | Flags of C on every build, with a warning where they change a promise | 1935–1941 |
| [188](2026-11-26.md#slice-188) | A compiled program in the debugger, on the lines of SG | 1943–1949 |
| [189](2026-11-26.md#slice-189) | Names of the system that are not text, carried without a loss | 1950–1959 |
| [190](2026-11-26.md#slice-190) | Sockets of the machine, the options of a connection, one side closed, pieces written to a file | 1960–1972 |
| [191](2026-11-26.md#slice-191) | Links, permissions, the lock of a file and a file in memory | 1973–1986 |
| [192](2026-11-26.md#slice-192) | `select`: waiting on several channels at once | 1987–2001 |
| [193](2026-11-26.md#slice-193) | When every task waits, compiled too | 2002–2010 |
| [194](2026-11-26.md#slice-194) | Two `ref` windows of one list at once, held apart | 2011–2015 |
| [195](2026-11-26.md#slice-195) | Four places the borrow check let through, closed | none: the rules as they were |
| [196](2026-11-26.md#slice-196) | The streams of a program, `Pipeline`, `tryWait`, `detach`, programs by their numbers; the plan of 197 and 198 | 2016–2029 |
| [197](2026-11-26.md#slice-197) | Groups, sessions, the signals of job control, and a job in front at the terminal | 2023–2026, 2030–2041 |
| [198](2026-11-27.md#slice-198) | A program at a terminal of its own, a terminal made raw, and its size | 2027–2028, 2042–2054 |
| [Issue 7](2026-11-27.md#issue-7) | The writers of the standard streams into a pipe no one reads | 2055 |
| [199](2026-11-27.md#slice-199) | Watching a folder | 2056–2065 |
| [200](2026-11-27.md#slice-200) | A folder as a root, a file read and written through one opening, a file with no name | 2066–2077 |
| [The rule of speed](2026-11-27.md#the-rule-of-speed) | SG is held to safe Rust doing the same work; C is the yardstick (replaced by 2389) | 2078 |
| [The sentence and the tagline](2026-11-27.md#the-sentence-and-the-tagline) | Small like C, readable like C#, fast and memory safe like Rust; "Plain to read. Fast to run. Memory safe by design." (replaced by 2080) | 2079 |
| [The tagline, again](2026-11-27.md#the-tagline-again) | "Small enough to know by heart. Safe and fast by construction."; no other language named (replaced by 2564) | 2080 |
| [The plain site](2026-11-27.md#the-plain-site) | Plain pages made by one script, a page for each word, manual pages, the wildcat logo; Docusaurus kept (taken out by 2263) | 2081 |
| [Help in the terminal](2026-11-27.md#help-in-the-terminal) | `sg help <name>` prints the page of a word from `sg` itself, with no network; the packages of the preview install the manual pages | 2082-2083 |
| [The README and the shared card](2026-11-27.md#the-readme-and-the-shared-card) | The README: a paragraph, one program, the steps to build; the wildcat in the README and in the card a shared link shows | 2084 |
| [`return` as an arm of a `match`](2026-11-27.md#return-as-an-arm-of-a-match) | `return` inside an expression: on the right of `??`, and as an arm of a `match` that gives a value too | 2085 |
| [A sign by its marks in `sg help`](2026-11-27.md#a-sign-by-its-marks-in-sg-help) | `sg help ??` finds `x ?? y`: a sign by its name without letters, digits and spaces | 2086 |
| [The pages of the commands](2026-11-27.md#the-pages-of-the-commands) | A page for each command, `sg-build(1)` in section 1 of the manual; `sg build --help` prints it | 2087-2088 |
| [A build never writes over a source](2026-11-27.md#a-build-never-writes-over-a-source) | `sg build x.sg -o x.sg` is refused: an output never replaces a file of SG or C, or a header of one's own | 2089 |

### 28 November

| Slice | What it decided | Choices |
|---|---|---|
| [`bool`, conditions, `$"..."`, `a..b` and `xs[^1]` (issues 30 and 47)](2026-11-28.md#bool-conditions--ab-and-xs1-issues-30-and-47) | A `$"..."` kept in a variable borrows what it names; messages around `bool`, ranges and `^` | 2110–2112 |
| [Shared values, `lock` and `readonly`](2026-11-28.md#shared-values-lock-and-readonly) | A `shared atomic` in `when` refused, items of a list of checked values lent, `readonly` through a shared field | 2150–2151 |
| [Numbers, characters and bytes (issues 29, 31, 42, 46)](2026-11-28.md#numbers-characters-and-bytes-issues-29-31-42-46) | Messages about numbers name the way out; a known overflow is a compile error; float NaN bits | 2090–2096 |
| [Pointers, raw memory and the edge with C](2026-11-28.md#pointers-raw-memory-and-the-edge-with-c) | `==` through `T*`, raw memory reached through a number checked, `embed` in about its size | 2170–2177 |
| [Patterns, aliases, `with`, interfaces and the loader of modules](2026-11-28.md#patterns-aliases-with-interfaces-and-the-loader-of-modules) | `when` and `not` as names, an alias of a built-in type, a derived `equals`, the loader of modules | 2210–2215 |
| [Statements, names and the messages around them](2026-11-28.md#statements-names-and-the-messages-around-them) | A line that never runs, the types of `std` named again, `try` in a new list, `assert` lined up | 2190–2194 |
| [`T?`, `null` and `?:`](2026-11-28.md#t-null-and-) | `==` on `T?`, narrowing kept by an assignment and below `Go(null)`, `?:` | 2130–2133 |
| [The commands](2026-11-28.md#the-commands) | A failed build says whose mistake it is, a shared library is linked by its own name, `sg build .` names the program after the folder, the program of tests refuses what it cannot read | 2230–2242 |
| [The names of the language a program may take, and `private`](2026-11-28.md#the-names-of-the-language-a-program-may-take-and-private) | Only the words, `Result`, `Task` and `Func` keep their names; `std.X` reaches the language's; no `private` | 2250–2254 |
| [Hints for likely mistakes, rows that fell behind, and an integer division](2026-11-28.md#hints-for-likely-mistakes-rows-that-fell-behind-and-an-integer-division) | Seven likely mistakes hinted, an unused `use` dimmed, `await` on the right of `??` compiled, an integer division into a `double` refused | 2255–2262 |
| [Docusaurus taken out](2026-11-28.md#docusaurus-taken-out) | The Docusaurus site that no longer published anything leaves the repository; the plain site runs every check | 2263 |
| [A const changed by a method, and `+=` on a narrowed `T?`](2026-11-28.md#a-const-changed-by-a-method-and--on-a-narrowed-t) | `Name.clear()` on a const text refused; `count += 1` on a narrowed `int?` works and keeps the narrowing | 2264–2265 |
| [The official packages (slice 201)](2026-11-28.md#slice-201) | JSON, regular expressions, compression with zip, and HTTP leave `std` as packages taken with `require`; what they needed of `std` made public or gone | 2266–2286 |
| [More of the library leaves `std` (slice 202)](2026-11-28.md#slice-202) | Hex, Base64 and percent, the command line, and the normal forms of Unicode become official packages; the log stays | 2287–2296 |
| [Small functions offered to the C compiler (slice 203)](2026-11-28.md#slice-203) | A function of at most four statements and no loop is written `static inline`; measured before and after; `unicode` still decodes in place | 2297–2299 |

### 29 November

| Slice | What it decided | Choices |
|---|---|---|
| [What nothing calls is left out of the C (slice 204)](2026-11-29.md#slice-204) | Only the functions reached from `main`, `export` functions, tests and the runtime's hooks are written; the C of a package user shrinks to less than half, and a program without tasks loses its threads | 2300–2301 |
| [The ownership rules said with fewer words, and one way to write a few things (slice 205)](2026-11-29.md#slice-205) | Four core rules open the ownership page and twelve implementation rows move to their own page; a method that borrows `this` returns from `this` by default; `.clone()` of a single `shared` value is an error with the hint `share x`; `File.open`, `File.create` and `File.createTempPath` | 2302–2306 |
| [The bounds checks left after the C compiler, by line of SG](2026-11-29.md#checks-left) | `interpreter/bench/checks_left.py` lists the checks left in a release build by line of SG, from the debug information; a tool beside the benchmarks, not a flag of `sg` (#78) | 2308 |
| [Three proposals of the review not taken](2026-11-29.md#not-taken) | `: Clonable` stays written (#67), `readonly` stays as it is (#72), values stored at the size of their own variant are not for SG, and no packed list for now (#82) | 2309–2311 |
| [Proposals from Goose not taken](2026-11-29.md#not-taken-goose) | No list whose items never move (#80), no package of position-independent images for now (#81) | 2312–2313 |
| [How a package is judged without a registry](2026-11-29.md#package-judged) | `sg` sends no count or telemetry; an index, when there is one, shows dependents and signs of quality, not downloads (#84) | 2314 |
| [A change to the documents runs no CI](2026-11-29.md#ci-paths) | The jobs of Linux and Windows skip a push that changes only the site, design notes, measurements or brand | 2315 |
| [The site holds what a developer needs](2026-11-29.md#site-for-developers) | Choice numbers, history and the reasons of the design leave sg-lang.org for the repository; copied documents are filtered by `sync-docs.mjs` | 2316 |
| [The rest of the datagrams: a small core, a door and a package](2026-11-29.md#datagrams-rest) | The zone of a v6 address and `peek` in `std`; `handle()` and `unsafe UdpSocket.fromHandle`; broadcast, time to live, buffers, a shared port and multicast in the package `sg-lang.org/netoptions` | 2317–2329 |
| [`swap`, a function of the language](2026-11-29.md#swap) | `swap(ref a, ref b)` on every type; the same item of a list twice changes nothing; a function, a static or a const cannot be named `swap` | 2330–2338 |
| [What `sg build` refused, compiled; chains of `shared` freed in a loop](2026-11-29.md#compiled-refusals) | `try` and `?? return` anywhere in a statement; `$"..."` inside another or kept in a variable written lazily, as `format_args!`; `is` names after `&&` on an owned value; a `shared` chain freed in a loop | 2339–2347 |
| [When a value with no name ends](2026-11-29.md#temporaries-end) | At the end of its statement, in the interpreter too; sooner after the test of an `if` or a `while`, in a part that runs only sometimes and before the first round of a `for`; newest first; `a?.b` left as it is | 2348–2352 |
| [`Memory.reallocate`](2026-11-29.md#reallocate) | `Memory.reallocate(p, oldCount, newCount)` inside `unsafe`: C's `realloc` told the old count, the new items zero, a type aligned beyond 16 bytes moved, `null` a block of no items; the interpreter stops a pointer from before and a wrong old count | 2353–2362 |
| [`Memory.offsetOf`](2026-11-29.md#offset-of) | `Memory.offsetOf<Header>(length)`: the byte a field of plain data starts at, a `nint`, a path through fields (`header.length`) too; no bit field, no item of an array, no field another module cannot see; in a function and in a `const assert`, not in a const | 2363–2370 |
| [`packed(N)` and an alignment on a field](2026-11-29.md#packing) | `packed(2) struct`: each field aligned to at most N (2, 4, 8, 16), copied out as in `packed`; `align(16) float[4] lanes` on a field, never below its type's alignment, not on a bit field or in a packed struct; C's `#pragma pack` and `_Alignas` | 2371–2376 |
| [A place in raw memory lent](2026-11-29.md#raw-borrow) | `unsafe f(ref p[i])`, `unsafe p[i].grow(4)`, `var node = unsafe ref p[i]`; the borrow borrows the pointer's variable as `read`, several items at once; the block living is the program's promise; a window of one item in the interpreter, the address compiled | 2377–2381 |
| [Waiting on an atomic value, its larger and smaller, and a time limit on `lock ... when`](2026-11-29.md#atomic-wait) | `fetchMax` and `fetchMin` on integers; `x.wait(old)`, `notifyOne()` and `notifyAll()`, a thread asleep in one of 256 places by address; `lock (read token) ... when ... { } cancelled { }`, the condition looked at first | 2382–2388 |
| [Measured against Zig built ReleaseFast](2026-11-29.md#rival-zig) | SG is measured against Zig doing the same work with its checks off; a check safety needs is the price of the guarantee, anything else ours to mend; C stays the ceiling; tables taken before are not run again | 2389 |
| [Arrays of arrays, as in C](2026-11-29.md#nested-arrays) | `int[2][3]` is two rows of three, at any depth, one block with C's bytes; rows in braces, every item written and every index checked; `read T[][N]` for rows of one length; measured against Zig and C | 2390–2400 |
| [A stack of 1 GB less 1 MB](2026-11-29.md#stack-size) | `main` and each task have 1 GB less 1 MB of stack, so that on macOS its top is not an odd multiple of 1 GB, across which the M3 reads and writes two arrays up to seven times slower | 2401–2405 |
| [SIMD through a door: a library of C, and SG's own loop](2026-11-29.md#simd-door) | A call of C gives the output of `print` only where it may hold something of this thread, so a loop of SG that calls C for each block of 16 bytes runs at C's speed; a C file's function takes and gives no struct by value, and an address of a struct reaches the file's `const Pair*` through `void*`; `vector byte[16]`, the items of an array of numbers as one vector of C aligned to its size, made and undone by a cast, with no operations, given to C by value; small functions of vectors always inlined was tried and not taken; x86 stays at its first level, a C file names a higher one with a flag; no vector operations, `std::arch` or `std::simd` in the core; GCC's note on vectors of 32 and 64 bytes without AVX is not shown | 2406–2420 |
| [The runtime checks UTF-8 in vectors](2026-11-29.md#runtime-utf8-vectors) | Sixteen bytes at a time in the processor's vectors, as `simdutf` does: NEON on ARM64, SSSE3 on x86-64 asked for once with `cpuid`; up to 128 bytes of ASCII as words with no call; a byte at a time without an operating system or with `-DSG_UTF8_SCALAR`; Chinese 1.0 to 12.4 GB/s, Zig 3.1 | 2421–2426 |
| [XML is left to the community](2026-11-30.md#xml-community) | Not in `std` and not an official package: a package anyone may write and publish, in place of a part of 1551 | 2427 |
| [A change made after a `Lost` is told, on macOS](2026-11-30.md#watch-lost-after-scan) | The watcher learns the folder again before it tells the `Lost`, so a name the program makes after it is not taken for one it knew | 2428 |
| [What the preview needs](2026-11-30.md#preview-needs) | `sortBy` and `binarySearchBy` with a named function; the path in `IoError`; `sg fmt`; the type under the cursor and going to a definition, the extension published; stale documents mended; small leftovers, `embed`, `Memory.offsetOf` and `(a..b).reversed()` out, `weak` kept; after the preview the interpreter refuses watching, terminals, datagrams and groups | 2429–2437 |
| [A borrow does not leave a part whose values have ended](2026-11-30.md#arm-borrows) | The value of an arm of `?:` or `match`, or of the right of `??`, is not lent from a value with no name made there or in what is looked at, nor from an owning name of the arm; a part of a value with no name counts as that value | 2429 |
| [An order given by a function](2026-11-30.md#sort-by) | `sortBy(f)` with a named function that compares two items, `binarySearchBy`, `lowerBoundBy` and `upperBoundBy` of `(key, f)` with one that compares an item and a key; on a list, an array and a slice; stable, as fast as `sort` (2438-2442) |
| [The path in `IoError`](2026-11-30.md#io-error-path) | A call that takes a path puts it in its error, `nope.txt: not found`, two as `a -> b`; `==` and `match` do not see it, `e.path()` gives it; `IoError` and `ProcessError` no longer `Copyable`; no cost where a call succeeds (2443-2451) |
| [`embed`, `Memory.offsetOf` and `(a..b).reversed()` stay](2026-11-30.md#kept-after-all) | 2436 withdrawn |
| [`sg fmt`](2026-11-30.md#sg-fmt) | Lays out the files as an `sg.format` beside them says (indent, spaces, blank lines, comments, `use` order), never splitting or joining a line; `--check` for CI, formatting in the editor; an unused `use` is removed only when asked | 2432, 2452–2469 |
| [The naming rule](2026-11-30.md#naming) | camelCase for what holds or does something, PascalCase for types, variants, consts and statics, `_` only alone; `sg fmt` tells of each name against it with the name it would be, `--check` fails, the editor warns; never renames, cannot be turned off; `extern` names and exported function names are C's | 2470–2475 |
| [The small leftovers](2026-11-30.md#leftovers) | The parser's unreachable arm for words not built yet goes; the notes of the renames of 29 November go; `openText` and `createText` still hint `open` and `create`, as C#'s names | 2435 |
| [Several mistakes at once](2026-11-30.md#several-mistakes) | The first mistake of each body is told, in the editor and on the command line, by file and then by place; what reads the whole program waits until every body is whole; the syntax and the declarations still tell one; no setting turns it off | 2477–2478 |
| [What the requests of the language server stand on](2026-11-30.md#server-base) | The server reads every module of a program's folder and the tests of each file; columns in UTF-16 alone; places in one file (`text.rs`), a picture of each check, a worker with a queue that checks before it answers and refuses what was taken back or has changed; nothing shown in a file of the cache | 2481, 2486 |
| [The type under the cursor, and where a name is declared](2026-11-30.md#server-index) | `hover`, `definition` and `typeDefinition`, from an index built of what the checker notes as it reads; a text that has changed since is answered from the last index at the place a name has now, and not where it touches the change; a test holds every name of 580 programs to it | 2484 |
| [The outline of a file, the comment over a declaration, and what the language declares](2026-11-30.md#server-outline) | `documentSymbol`; the `//` lines right above a declaration shown over it, as text; the files of the language's own module written read only into the cache to go into; over a member of a type of the language, the row of its page of the library (`src/help/members.tsv`, made from the pages); a file of a package opened alone checked with its package | 2476, 2479, 2480, 2511 |
| [The sources of the language's own module in the editor](2026-11-30.md#std-sources) | A file of `interpreter/src/std` opened in the editor is checked with the whole module, in the module `std`, so the calls only it may make are allowed; known by a folder named `std` holding a file of each name of the module | 2512 |
| [The places a name is used, and renaming it](2026-11-30.md#server-rename) | `references` and `documentHighlight` from the index; a rename of a name the program or a `local` package declares, everywhere the program writes it, given only when the program checked again with it finds nothing wrong and every name means what it meant; refused for the language's own module, the cache, a module, a name C knows and the methods the language calls by name; a quick fix renames a name against the naming rule, and one every such name of the file or the program | 2482, 2485 |
| [A file that does not read](2026-11-30.md#read-to-its-end) | A file with a mistake is read to its end: a line that went wrong is passed over with the lines written further right, a bracket or a list not closed is closed by the line under it written no further right, after the first mistake; the first mistake of each declaration and method is told, the first as before; while the syntax is wrong only it is told, the commands build nothing, and the editor checks what could be read for the names; going to the implementation and to the declaration come later | 2516–2522 |
| [The values of a compiled program in the debugger](2026-11-30.md#debugger-values) | Formatters for lldb and gdb in `interpreter/src/debug`, loaded by hand, and a natvis file not yet tried: a text as its text (its length only when cut), a collection as its items, `null`, `Ok(...)`, an enum's variant; 200 bytes and 1000 children; `sg-locals` hides the temporaries; in a debug build the variant of an enum by its name (a C `enum` tag), a `char` and a `shared` value by typedefs, a stop where it panics (`sg_panic_stop`), the frame of an `async` function, and the names of functions in a stack; a release build's C unchanged. Left open: the names of variables (2491) | 2487–2495 |
| [The icon of `.sg` files](2026-11-30.md#file-icon) | The letters `sg` in Outfit's lowercase, in teal `#009999`, one file for light and dark, for file trees and tabs at 16 to 32 pixels; not the logo | 2496 |
| [The icon of the extension in a store](2026-11-30.md#store-icon) | The whole wildcat logo on its own dark ground with round corners, one picture for light and dark pages, for the extension and its publisher; no picture without a ground read well on both | 2501 |
| [A tree-sitter grammar, held to the compiler](2026-11-30.md#tree-sitter) | The grammar lives in `editors/tree-sitter-sg` with its generated sources, since an editor compiles them and does not generate them; every `.sg` file the compiler parses, and every word that is also a name, must parse with it, in CI; a name in PascalCase is coloured as a type wherever it stands | 2498–2500 |
| [The titles of the site's pages](2026-11-30.md#site-titles) | A tab says the page, then the part of the site as a work of SG, `match - SG Reference`; the first page of a part its name alone, `SG Manual`; the front page `SG Programming Language` | 2502 |
| [An extension for Zed](2026-11-30.md#zed-extension) | The extension in `editors/zed`, named `sg`; the grammar taken from this repository at a commit that a check holds to the tree; the queries and the licences copied from where they are kept, and held equal; `sg lsp` from the `PATH`, nothing downloaded; `sg.format` a second language without colours; no icon, since an extension cannot give one; debugging not set up yet. Zed 1.30 loaded it and started `sg lsp`; what it shows in a window is still to be looked at | 2503–2510 |
| [A declaration that is wrong, and the edits of a hint](2026-12-01.md#declaration-wrong) | The editor checks a program again without the part a mistake of its declarations is in (a method, a field, a variant, a name after `:`, a declaration, a `use` line), until they are right, and answers about the names from that check; the first mistake alone is still told; the nearest name is offered as a quick fix that is not preferred; a hint of the lexer or the parser whose code and place are certain is a fix, and of the checker in batches | 2523–2526 |
| [What may be written at the cursor](2026-12-01.md#completion) | The editor's completion: the text checked again with a made-up name at the cursor, the checker noting what it sees there; after a dot the members of what is in front, a name alone the variables seen there first, then the program's names and the language's, after `use` the modules; only the name written in, with what it is; signature help in a later step; members with no row in the pages not offered yet | 2527–2536 |
| [The parameters of the call at the cursor](2026-12-01.md#signature-help) | Signature help: the `(` the cursor is in found from what is written before it and the commas of the call itself counted; what is called found by the check of completion, which now notes what a call being written calls; a member of the language's own with every row of its page | 2532 |
| [What the language does or makes, shown with its row](2026-12-01.md#language-rows) | A call the language's own module does for a type shown as the type written (`File.exists`, `c.category()`), through `shared T` as what it points to, `take`, `replace` and `Ok`/`Error` with rows of their own; the math of the numbers and the async calls of the files made tables; what the language makes for a struct or an enum, `Result`, and `print` and the other functions on a page of their own; the build reads tables of variants; then a page of the network and one of `Memory` and C, and `OperatingSystem` on the page of programs. 300 rows became 537 | 2537-2545 |
| [The colours of the names, and the parts of a file that fold](2026-12-01.md#colours-and-folds) | The editor's colours of the names from the index, of the protocol's own kinds (a variant as a variant, a const as a const), the words, numbers and texts left to the grammar; the parts that fold found by the tokens of the text with no check, so that a file with a mistake folds; the names of parameters at a call not shown, since SG has no named arguments; the type of a `var` shown after the word, where SG writes a type, only when a program may write it; the declarations of every program checked found by their letters in order | 2546-2551 |
| [Going to the declaration](2026-12-01.md#declaration) | Go to Declaration answered as Go to Definition, one place in SG; a function or a type of C at its line of the `extern` block | 2522 |
| [Lenses that run and count](2026-12-01.md#lenses) | Lenses above `main` and each `test` that run them in a terminal of the editor, through `sg test --only "name"`, the tests of one whole name; above each declaration and method the count of the places of its name, from the newest check that found nothing wrong; in Zed a run button that offers the file or its folder | 2552-2557, 2561-2563 |
| [The calls of a function and going to the implementation](2026-12-01.md#calls) | The callers of a function, a method or a function of C, by the function, method or test each call is in, and what each calls, in the program, its packages and the language's own module; from an interface of the language to the types that say it, and from a method it asks for to theirs | 2558-2560 |
| [The tagline and the front page](2026-12-01.md#tagline-and-front-page) | "A small, memory-safe systems programming language."; the logo in the middle with Install and The SG Book under it; one column, each program over what it gives; the menu in the middle; the names of the reference in groups that fold; no list of links at the foot, a moon or a sun for the theme; the text naming no other language | 2564–2570 |
| [Debugging in the editors, and the editors tested](2026-12-01.md#editor-debugging-and-tests) | Breakpoints in files of SG in VS Code and a configuration written by hand in both editors, the rest after the preview with 2491; the extension tested in a real VS Code, debuggers included; Zed's run buttons give the shell each value in single quotes; two stops on one line found | 2571–2574 |
| [A line stopped on once](2026-12-01.md#one-stop) | The temporaries of a debug build declared with `nodebug` under clang, so a line whose C holds one in a block of its own is one place in lldb and stopped on once; the mark put after each function's C is written; drops at a block's end keep its last line | 2575–2577 |
| [Debugging from the editor](2026-12-02.md#debug-from-the-editor) | Nothing of an editor goes into `sg`: a lens "Debug" beside "Run" and "Debug test" beside "Run test" added by the extension for VS Code, a type of debugging `sg` there that runs `sg build` into the extension's folder and starts CodeLLDB, lldb-dap or gdb with the formatters found by a setting or beside the `sg` of a repository; `sg build --test --only "name"`, started with `--only 0`; a locator in Zed for the run buttons of a program and of one test | 2578–2584 |
| [The runtime's C in files of its own](2026-12-02.md#runtime-files) | The C every compiled program that uses it carries moved out of the strings of `emit_c.rs` into `src/runtime/*.c`, one file for each part under the name of its constant, taken in with `include_str!`; the C written the same byte for byte, the comments of the files in a README, only the move | 2589–2593 |
| [What a program carries](2026-12-02.md#program-carries) | *A compiled program carries a small runtime, written in C and compiled into it: only the parts the program uses*: the one name, a section of the book with the sizes on macOS and Linux, the README's sentence, and a test that `print("hello")` carries only the core and is at most 24 KB larger than in C | 2585–2588 |
| [A function of many lines of `print`](2026-12-02.md#many-prints) | Not the buffers but the pieces of `print` put in place, and Clang's GlobalISel at `-O0`: past 256 pieces a function calls twins never put in place, a debug build by Clang is made without GlobalISel; GCC's scheduling on arm64 left | 2594–2597 |
| [The Rust made shorter](2026-12-02.md#rust-shorter) | What nothing calls removed, what was written several times written once, copies made borrows, comments moved over their own functions; the C, the errors, the layout of `sg fmt` and the language server's answers the same byte for byte | 2600 |
| [A static function in a `lock` block](2026-12-02.md#lock-static-call) | A static function called as `Type.func(...)` in a `lock` block is checked as one called as `Type(...)`: one that waits or takes a lock is refused, where before the compiled program could wait for ever on its own lock | 2598 |
| [The settings shown as taken](2026-12-02.md#settings-used) | `sg fmt --settings-used` reads an `sg.format` once, with its limit of 64 KB and its check of UTF-8, and shows the defaults for one `sg fmt` does not take | 2599 |
| [A limit on the whole of a body](2026-12-02.md#body-timeout) | `HttpOptions.bodyTimeout`, 60 s: a body may take that long from when it is first read, counted once, also when the package lets it go before the next request; each wait no longer than `idleTimeout` and what is left of it | 2617 |
| [A line feed alone](2026-12-02.md#bare-line-feed) | A head does not mix `\r\n` with a line feed alone, and the lines of chunks end in `\r\n`: 400 otherwise; a head of line feeds alone still taken | 2618 |
| [What a part that carries a borrow gives](2026-12-02.md#borrow-parts) | A copy, a move, a swap or a replace of a field or an item that carries a borrow carries its owner's borrows; a `ref` chosen by `?:` or `match` lends each place it may be; GHSA-4xjj-r6wq-m6mr | 2601 |
| [The chunks, the head's time and the dates of HTTP](2026-12-02.md#http-chunks-and-dates) | The line of a chunk read only from what has come, a chunk size refused past the body's room before it is added, `headTimeout` counted once, `parseHttpDate` by bytes; GHSA-86m9-hxx4-c4cx | 2603 |
| [A panic under a group](2026-12-02.md#panic-under-a-group) | A panic in a task of a `TaskGroup`, or in a task it started, ends that task alone: told at once, its frames unwound and their values dropped (`dispose` runs), the tasks it left cut and waited for, whoever waits for it panics in turn; the program ends with 1, a test fails; a `lock` block, a static being found, an exhausted stack or memory and a second panic still end the process; only a program with a group is compiled with `-fexceptions`; not on Windows on Arm | 2619, 2621–2635 |
| [Checksums and hashes stay in `std`](2026-12-02.md#checksums-and-hashes-stay) | CRC-32, Adler-32, SHA-256 and HMAC, algorithms over bytes that the rule of the two-hundred-and-second slice would make a package, stay in `std`: a compiled program takes CRC-32 and SHA-256 by the processor's instructions through calls only `std` makes, which a package cannot have; nothing changes in the code | 2638 |
| [The language's own names](2026-12-02.md#std-own-names) | A name written in the files of the language's own module is never a module, a package or a type of the program; a package or a folder of modules cannot be named as `System`, `Clock`, `Entropy` or a name the module declares at the top with a capital; GHSA-rqm3-xc5f-r2c2 | 2604, 2636 |
| [No output through a link](2026-12-02.md#build-links) | `sg build` refuses a link at the name of the program, a library, its header, `x.dSYM` (or in it), `x.pdb` or a DLL's import library; the header and copied DLLs are written new and put in place; a name that is not plain is shown with `_` in the header and quoted in the printed command; GHSA-h7jr-4fj3-x3vj | 2605 |
| [The calls the language makes, under a lock](2026-12-02.md#lock-unwritten-calls) | A `lock` block, its `when`, an async function and the value of a static are held to their rules through the calls the language makes without one written: `equals` at `==`, `compare` at `<` and `sort`, `format` at `print` and in a text, `hash` at a key looked up, `dispose` where a value may end, of the value and of the types in its fields, and any of them at a function of the language given the value; one walk for the rule of locks and for what a static reads; a static comparing structs found as the program runs | 2602, 2637 |
| [A file under a root, the one found](2026-12-02.md#root-marked-point) | On Windows a point that only marks a file kept by a service, met at the end of a path under a `DirectoryRoot`, is opened as the system opens it and taken only when the file opened is the one the walk found, by its volume and its number; a name changed to a link between the two is walked again (2643) |
| [The runtime beside tasks, and at 2 GiB](2026-12-02.md#runtime-beside-tasks-and-at-two-gib) | `makeUnique` asks whether its value has one owner and nothing looking at it in one step, as `Arc::is_unique`; a call of the system is given at most 0x7ffff000 bytes and the rest after; a width counts in 64 bits; a receive of a datagram into no room is `MessageTooLong`; a program started with `fork` beside tasks gets only its streams (2610) |
| [A project's files, read with care](2026-12-02.md#project-files-read-with-care) | `sg.project`, `sg.lock`, `sg.format` and the files of SG are read only when each is a file of the disk, of a size, and, found in a folder, lying in it also where a link leads; a `local` folder is a path with `/`, never of another machine or a device; `embed` takes 64 MB in all, a file named twice read once | 2606, 2639-2642 |
| [A program started under a high limit of open files](2026-12-03.md#start-under-a-high-limit) | On macOS the interpreter's child asks the system what is open with one call, into room made in the parent, and marks those close-on-exec, where it marked every number up to the limit of open files: fifty programs under a limit of 1,048,576 took 4.76 s and take 0.17 | 2644 |
| [What is offered among many files](2026-12-03.md#offered-among-many-files) | The check behind what an editor is offered and behind the parameters of a call tells no hints, so the other files of the folder are not read for it, and a name with a dot is asked for as a folder before the folder above is listed: a question among 2,000 files took 74 ms and takes 1, the test of completion on macOS 241 s and 18 | 2645 |
| [A program given no C is written down](2026-12-03.md#given-no-c-is-written-down) | The test of compiled programs passed over every program no C is made of, so three that call `Directory.createAllAsync`, which the back end did not take, were run by the interpreter alone; a program the checker takes and the back end does not is now in the list `NOT_COMPILED` of `tests/golden.rs`, or the test fails. `createAllAsync` is written so that it is compiled, and `<`, `<=`, `>` and `>=` on two `shared` values are compiled | 2646 |
| [The folders under a watched one are found by name](2026-12-03.md#watched-by-name) | `Directory.watchAll` read each folder by its path, so one that became a link while it was read was read through it: names outside the watched folder were told, and on Linux watched. On Linux and macOS each folder is opened by its name in the folder that holds it, without following a link, at most 32 kept open; Linux watches the folder that is open (through `/proc/self/fd`, so `watchAll` needs `/proc`), macOS asks the name of an event with no link followed. A folder that cannot be opened or watched is a `Lost` of it, and a tree deeper than a path is watched to the bottom | 2647 |
| [Fetching within limits](2026-12-03.md#fetching-within-limits) | A tag whose folders hold nothing kept `git ls-tree` walking for ever, after `sg` was gone too, and nothing bounded a run. git lists folders with the files, so the count of 20,000 stops it; every git has a limit of time (30 minutes a run, 2 minutes to read what was fetched) and ends with the `sg` that started it; a run takes at most 1 GB from git, keeps at most 1 GB of packages, and a resolution reads at most 1,000 versions. On Linux and macOS the cache is made for the user alone, and one others can write in is not read. `con .sg` and an address with `nul` or `ada.` are refused | 2648 |
| [What `sg` writes of a text from outside is plain](2026-12-03.md#written-plain) | A line of a file under a mistake, the name of a file, the message of a panic, the error `main` ends with and the path an `IoError` names were written as they came, so a text from outside could clear the screen or name the window of whoever read them. What is not seen, or drives the terminal (the characters `Log` escapes), is written by its code as a text of the language writes it, `\u{1b}`; the lines of a message stay, each after the first four spaces in, so that a text in a message is no place, no second `panic:` and no line of `Log`. The sides of a failed `assert` are one thing in both back ends, and the scripts of the debuggers read at most 512 bytes of the name of a test | 2649 |
| [A text inside a value is written the same by both back ends](2026-12-03.md#quoted-inside-a-value) | `print` of a list or a struct with a text in it gave other bytes compiled than interpreted: the interpreter escaped what Rust's tables call not printable, compiled code only C0 and DEL, so C1 and the marks of direction went out as they were. Both write a text and a character inside a value by the rule of 2649 (`UnicodeCategory.hides`, `\u{9b}`), the same over every character of Unicode; printing a list of texts takes 0.15 to 0.66 s where it took 0.39 to 0.95 | 2650 |
| [One list of what is not seen](2026-12-03.md#one-list-of-what-is-not-seen) | The name of a test had no control character, and a character of no width or a mark of direction was let through: `test "ad\u{200b}ds"` and `test "adds"` were two tests with one line each of `ok    adds`. A name has none of the characters `sg` writes by their code (`plain::hides`), and the hint is the name without it. The characters a package's file names and `sg.project` may not hold were a list of their own, thirty-three short; it is that list, with the spaces other than the space and the selectors of a character's look | 2651, 2652 |
| [What turns the text is written by its code](2026-12-03.md#what-turns-the-text-is-by-its-code) | A comment or a text with one of the nine characters that turn the direction of the text (U+202A to U+202E, U+2066 to U+2069) is shown with its letters in another order than the one compiled, and was taken with no word said. As itself each is a compile error in a comment, a text, a character and a raw text; a text has it by its code, `\u{202e}`, a raw text as a value, a comment not at all, and the mistake carries the edit. The marks that turn nothing around them stay | 2653 |
| [What stands for much costs what is written](2026-12-03.md#what-stands-for-much) | What is asked of a struct of two structs of two structs (plain data, something to free, a const, the layout of C) was found again for every field, two to the power of the depth: 24 structs took 5.9 s to check and 60 never; each answer is kept once for a type. A static known when the program is compiled lies in the program when its type takes at most 64 MB, the limit of a const, and is found at its first use above. A const or a static given an array of one value, `int[N]()`, is that value and how many, and an array of zeros is not written into C or into the file: sixteen million zeros took 5 GB to check and a program of 64 MB more, and take 46 MB and none. An empty text repeated is the empty text at once in the interpreter too | 2654, 2655 |
| [The largest value is the largest struct of C](2026-12-03.md#the-largest-value) | A value took at most 2^61 - 1 bytes, what Clang lets an array have; an array of SG is a struct of C, and Clang refuses a struct of 2^60 bytes where it is used, so a type between the two was taken by the checker and refused by the C compiler. A value takes at most 2^60 - 1 bytes. What is kept with it is counted: a key beside its value in a map, and the lock and the counts in front of a value that is `shared`, `locked`, the result of a task or an item of a channel. What a pointer points at and a list holds is measured, where `List<byte[N]*>` was taken at any N | 2656 |
| [A lock set up where it is first used](2026-12-03.md#a-lock-set-up-where-it-is-first-used) | A `static locked` value lies behind a lock and counts that are not zeros, so the whole struct was written into the data of the program: sixteen million `long` of zeros behind a lock made a program of 135 MB. An array of zeros of a page or more behind a lock is written with no value, and its lock is set up once where the static is first used; `lock` on it tests the state first. A smaller one keeps its lock in the data. A `static locked` value found later sets its lock up as it is found. The program is 80 KB, and fifty million locks take what they took | 2657 |
| [The items of a list in the interpreter](2026-12-03.md#the-items-of-a-list-in-the-interpreter) | The interpreter keeps every item of a list, an array and a slice in a cell of its own, 85 bytes for a byte, and put each on a list of its own to let it go, 46 more. A list, an array and a slice of numbers, `bool` or `char` is to be kept as its bytes behind one store (`Items`): what needs cells asks for them by name and the store becomes cells where it lies, a slice of bytes is the store and its ends, one item lent makes it cells. The first step is in, the type alone, and an item that holds nothing is let go without the list: sixteen million bytes took 1.4 GB at the most where they took 2.2. The second keeps the bytes, read and written where they lie by what is done often: sixteen million bytes take 21 MB, every program measured is as fast or faster, and every program of the tests runs with bytes and with cells alone | 2658-2662 |
| [What a root and a C file are trusted with](2026-12-03.md#what-a-root-and-a-c-file-are-trusted-with) | A `DirectoryRoot` said that what it opens lies inside its folder whatever links the folder holds; a hard link is the file itself under one more name, so a name inside that is a hard link of a file outside reads and writes that file. The pages say the root keeps out a name from outside, not someone who can write into the folder. A C file of the program can take any file the builder may read, by `#include` or `.incbin`: it is trusted as any C that is built is, and a package brings none | 2663, 2664 |
| [The tests before a merge](2026-12-03.md#the-tests-before-a-merge) | `linux.yml` and `windows.yml` ran after a merge, not before, a newer run on `main` stopped the older, and vcpkg was the image's, never the pinned commit. A pull request into `main` runs both, and a merge does not wait for them; which changes run no test is said once, in `.github/needs-tests.sh`; every run on `main` goes to its end; vcpkg is fetched at its pinned commit. The gifsicle port is protected as this repository is, CodeQL reads the repository, Dependabot watches two more crates and the three images, which are named by digest and run as the user `sg`. The site is published as it is, from a narrow account, and an official package has no line in `_redirects` until `sg` knows what each official name stands for | 2665 to 2671 |
| [The runs go where they are read](2026-12-03.md#runs-where-they-are-read) | Dependabot's nine pull requests each ran the tests of Linux and Windows for changes no test reads, ahead of the runs of `main`. A pull request runs no test, a push to `main` does; a change of only the programs of Rust of the trials or of an image runs none; Dependabot gives one pull request for each entry and looks at the trials, the editors and the fuzzing once a month; a push to `main` is compared with the last run that passed, so what a run GitHub stopped while it waited would have tested is tested by the next | 2672 to 2674 |
| [What a terminal keeps](2026-12-03.md#what-a-terminal-keeps) | On macOS what a program at a terminal made for it wrote was lost when it ended before it was read (issue 185). A copy of the end it got is kept while it runs and a thread reads the terminal into a pipe; a new terminal refused with a code that is no code of the system is asked for again | 2675, 2676 |
| [The order FSEvents keeps on a busy machine](2026-12-03.md#the-order-of-a-busy-watcher) | On a busy macOS FSEvents told a folder made after 20,000 others before most of them, and the `Lost` of what it dropped later still, so a test of the watcher that waited for a mark failed (issue 194). The test waits for every name or a `Lost`; the page says that changes of different names may not come in the order they were made | 2677 |
| [Fuzzing what comes from outside](2026-12-03.md#fuzzing-what-comes-from-outside) | What an editor sends `sg lsp`, `sg.project`, `sg.lock`, `sg fmt` and the packages `json`, `http`, `encoding`, `unicode` and `commandline` read what others wrote and were not fuzzed, and the packages were fuzzed only in the interpreter, guided by its branches, not theirs. Three targets of Rust, the packages compiled with libFuzzer under the sanitizers (`http` through a connection on 127.0.0.1), and a night run started by hand, not by GitHub, where what crashes would be public | 2678-2682 |
| [The line end at the end of a file](2026-12-03.md#the-line-end-at-the-end) | `sg fmt` and the editor's layout refused every file whose last line has no line end, calling it a mistake of their own: reading what they wrote again, they counted the line end they write at the end as a token the file did not have. It is left out of the comparison; two cases of `tests/fmt` end without one | 2683 |
| [What a match took](2026-12-04.md#what-a-match-took) | A value a `match` took was let go by Rust's recursive drop when the `match` ended, and one nested eight million deep overflowed the interpreter's stack of 1 GB; its place is let go by the interpreter's own list however the `match` ends, 0.6 per cent more instructions on a loop of `match`es alone | 2686 |
| [Nothing added to no address](2026-12-04.md#nothing-added-to-no-address) | The run time added zero to the address of a text that holds no bytes and no memory, made from an empty list, when it split, trimmed or sliced it, which C leaves undefined and Clang 19's sanitizer stops at; it adds nothing there, the same instructions as before, and the fuzzing of `commandline` splits the empty text again | 2684 |
| [A folder of a fetch still written in](2026-12-04.md#a-folder-still-written-in) | A folder of a fetch stopped for what git brought was left in the cache now and then, twice in CI on Linux: what the stopped git started wrote in it a moment more, and `sg` tried once. It is tried again a twentieth of a second apart for up to two seconds; a fetch whose folder goes at once waits for nothing | 2685 |
| [CodeQL after a merge](2026-12-04.md#codeql-after-a-merge) | CodeQL's default setup read every pull request too, eight minutes of Rust each, and cannot be told otherwise: a workflow of its own reads the same languages on a push to `main` and once a week, its actions pinned, and the default setup is turned off | 2687 |
| [A reader held a moment](2026-12-04.md#a-reader-held-a-moment) | A test asking that a program end by `SIGPIPE` on a standard error no one reads saw it go on once on Linux: another test starting a program held the end it let go until that program ran. A case that goes on is run again, three times in all | 2688 |
| [Bytes lent to C as they are](2026-12-04.md#bytes-lent-to-c) | A buffer handed to C by `pointer()` made a list kept as its bytes cells for good, and each item was copied one at a time: sixteen million bytes lent once took 1,699 MB. The bytes are copied whole and back, the list stays bytes, 64 KB lent ten thousand times takes 0.12 s where it took 9.6 s | 2689 |
| [A round of a loop](2026-12-04.md#a-round-of-a-loop) | A round of a loop in the interpreter made a scope, the name of its variable and a cell, and let them go: about a fifth of a round of `total += i & 1`. The cell of the name is kept from round to round, two integers go straight to the arithmetic and an empty list of what waits for `dispose` is not taken; a round takes 76 ns where it took 129, and no program measured is slower | 2690 |
| [A server left running](2026-12-04.md#a-server-left-running) | A test of the servers of the server lane ended before its server when a run of the load failed, and fourteen servers were found running on a Mac, the oldest seven days; the server is ended first | 2691 |
| [A value nested deep](2026-12-04.md#deep-values-dropped) | Compiled code dropped a value by the recursion of its drops: forty million levels overflowed the stack of 1 GB, and a program with a group took 43 per cent more memory for ten million. A type that holds itself counts the depth, and past 256 calls the rest goes on a list on the heap in the order of the recursion; any depth runs on a stack of 1 MB, the jq trial with a group drops ten million levels in 1,074 MB where it took 1,530, and no program measured is slower. A link whose next link is its first field drops its fields in their order, as the interpreter does | 2692–2695 |
| [A first line that names `std`](2026-12-04.md#a-first-line-that-names-std) | `use std.time` was answered as a folder `std/time/` that is missing, and `import time` as a function badly written. A name after `std` is told as `use std` is: take the line away. A line that starts with `import` and a name is told that a module is named with `use` and that `std` needs no line; `import` stays a name a program may use; `from name import` and `import "name"` are told the same (2698), and so are C#'s `using System` (2702) and C's `#include` (2703) | 2696–2698, 2702–2703 |
| [The order of the operators, in one table](2026-12-04.md#the-order-of-the-operators-in-one-table) | No document had the whole order of the operators: it was told level by level where each operator was decided. One table, from the tightest row to the loosest, in the book's page on values, the syntax draft and the rules, held by the test `ok_operator_order`; nothing of the language changes. The table has a page of the reference, `sg help operators` (2701) | 2701 |
| [Where a version comes from](2026-12-04.md#where-a-version-comes-from) | The pages told in half sentences which version of a package is in use and what is trusted. Written out: the version in use is the lock's, not the line's; the lock is made at the first fetch, so a tag moved before it is not seen; a folder taken by a `local` line has no version; a `local` line needs its `require` line. Three examples on the page of `sg add`, run by the site's check; nothing of `sg` changes. A `local` line alone stays an error (2700, not taken) | 2700 |
| [A value compared with itself](2026-12-04.md#a-value-compared-with-itself) | `sg build` showed Clang's warning, in words about C, for a program that compares a value with itself (`n == n`). The C sg writes turns that warning off, and the program's own C files keep it; SG says nothing of `n == n` itself (2704, not taken) | 2699, 2704 |
| [A number type of its own](2026-12-04.md#a-number-type-of-its-own) | An id of a user and an id of an order were one type to the checker, and a struct of one field cost `.value` at every use. `distinct UserId = long` is a new type made of a number type: it mixes with no other number, takes a number written in the program, has the operators of its base between two values of the one type and none of its methods, is cast to and from, and is its base in compiled code. An integer of one is an index and counts a range; what is cast to a type of the program may be a value in parentheses | 2705-2714 |
