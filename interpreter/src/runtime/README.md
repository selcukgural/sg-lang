# The runtime of compiled programs

The C that `sg build` writes into a program besides the program's own code. It is the same in every
program that carries it, so it lives here as C, one file for each part (choice 2589), and
`src/emit_c.rs` takes each in with `include_str!` under the name of a constant (`RUNTIME` is
`core.c`, `IO_RUNTIME` is `io.c`). The code written for each program (its types, its functions and
the glue between them) is made in `emit_c.rs`.

These files are not compiled on their own. `emit_c.rs` puts the parts a program uses into its C,
one after the other in the order of the table below, after the `#include`s and the settings
(`#define SG_...`) it writes first; a part may use what a part before it defines. Its functions
are `static`, so the C compiler of a release build leaves out each one nothing calls; an object of
`--freestanding` has each function in a section of its own for a link with `--gc-sections`.

A file holds the text of its part exactly: what is in it is in the C of every program that
carries it, byte for byte, comments too. So a note about a whole file goes into this table or the
`///` comment of its constant in `emit_c.rs`, not at the top of the file.

| File | Constant | What it holds | Who carries it |
|---|---|---|---|
| `freestanding_prelude.c` | `FREESTANDING_PRELUDE` | In place of the headers of C's library: the little of it the runtime uses, `malloc` going to the program's `allocate` | a program built with `--freestanding`, first |
| `core.c` | `RUNTIME` | Texts, the checks and the text of a panic (written plain, `sg_sink_plain`, 2649; a text inside a value, `sg_quoted_to`, 2650), the output and its buffer, the start of `main` on a stack of 1 GB and what is said when it overflows | every program |
| `unicode.c` | `C_FUNCTIONS` (`unicode.rs`) | The case and the classes of a character, after the tables `unicode.rs` writes | a program that tests or changes the case of a character or a text |
| `raw.c` | `RAW_RUNTIME` | `Memory.allocate<T>(n)` and raw memory | a program with `raw` memory |
| `ffi.c` | `FFI_RUNTIME` | The name of a C function for the linker, and `CString` | a program with an `extern` block |
| `clock.c` | `CLOCK_RUNTIME` | The monotonic clock and the clock of the system | a program that reads a clock |
| `processors.c` | `PROCESSORS_RUNTIME` | `Task.processorCount()` | a program that asks it |
| `hardware_hash.c` | `HARDWARE_HASH_RUNTIME` | CRC-32 and SHA-256 by the processor's own instructions | a program that computes them |
| `dragonbox.c` | `DRAGONBOX` (`shortest.rs`) | The fewest digits of a `float` or a `double`, after the tables `shortest.rs` writes | a program that writes a fractional number |
| `task.c` | `TASK_RUNTIME` | Threads of tasks, the pool and the clock of async tasks, cancellation, and the boundary where a panic under a `TaskGroup` stops (`sg_bounded_run`, `sg_bounded_poll`, the tasks a panicked one left) | a program with tasks, async functions or `locked` values |
| `chan.c` | `CHAN_RUNTIME` | `Channel<T>` and `Sender<T>` | a program with channels |
| `select.c` | `SELECT_RUNTIME` | `select` over channels | a program with `select` |
| `static.c` | `STATIC_RUNTIME` | A `static` found where it is first used | a program with such a static |
| `io.c` | `IO_RUNTIME` | Files read and written, the input, the command line, `exit` | a program that reads or writes files or reads its input |
| `files.c` | `FILES_RUNTIME` | The file system beyond reading and writing, and the environment | a program that lists, moves or deletes, or reads the environment |
| `root.c` | `ROOT_RUNTIME` | `DirectoryRoot` | a program with `DirectoryRoot` |
| `process.c` | `PROCESS_RUNTIME` | Other programs (`Command`, `Process`, `Pipeline`) and the terminal | a program that starts another or uses the terminal |
| `net.c` | `NET_RUNTIME` | Sockets, `TcpListener` and `TcpStream` without async | a program with the network |
| `udp.c` | `UDP_RUNTIME` | `UdpSocket`, `SocketAddress` and a lookup of a name | a program with datagrams |
| `process_pipes.c` | `PROCESS_PIPES_RUNTIME` | The reader of a pipe from another program | a program that reads one |
| `async_io.c` | `ASYNC_IO_RUNTIME` | The threads that do blocking work for an async task | a program with async input and output |
| `net_async.c` | `NET_ASYNC_RUNTIME` | A loop of epoll, kqueue or AFD for each thread of the pool | a program with the network the async way |
| `process_async.c` | `PROCESS_ASYNC_RUNTIME` | `System.waitAsync` | a program that waits for another the async way |
| `udp_async.c` | `UDP_ASYNC_RUNTIME` | `System.lookupAsync` | a program that looks up a name the async way |
| `signals.c` | `SIGNALS_RUNTIME` | `Signals.listen` and a `SignalListener` | a program that listens for signals |
| `watch.c` | `WATCH_RUNTIME` | `Directory.watch` and a `DirectoryWatcher` | a program that watches a folder |
| `test_support.c` | `TEST_SUPPORT` | What the `test` blocks call | a program of tests |
| `freestanding.c` | `FREESTANDING_RUNTIME` | The end of a panic, handed to `onPanic`, and the functions of memory a C compiler calls | a program built with `--freestanding` |
| `freestanding_division.c` | `FREESTANDING_DIVISION` | The division of 128 bits | a program built with `--freestanding` |
| `shared.c` | `SHARED_RUNTIME` | `shared`, `weak`, `shared checked` and `shared locked` values, and the leak report | a program with shared values |
| `when_told.c` | `WHEN_TOLD_RUNTIME` | `lock (read token) ... when` | a program that waits so |
| `deep.c` | `DEEP_RUNTIME` | The list on the heap that drops a value of a type that holds itself past 256 calls of its drops, in the order of the recursion (choice 2692) | a program with a type that holds itself |
| `table.c` | `TABLE` | The hash table of a `HashMap` or a `HashSet`: a template, written once for each type of table, whose `@` marks `emit_c.rs` fills in | a program with a map or a set, where its types are written |
| `test_runner.c` | `TEST_RUNNER` | Each `test` block run in a process of its own | a program of tests, last |

Changing a file changes what every program that carries it is built from: the tests of the
interpreter (`cargo test`) build and run programs of each kind on every system.
`a_small_program_carries_a_small_runtime` in `tests/cli.rs` holds the smallest program to `core.c`
alone, and to at most 24 KB more than the same program in C; what programs carry is told in the
book, [What a program carries](../../../website/docs/learn/book/14-building.md#what-a-program-carries).
