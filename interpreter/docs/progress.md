# How far it has come, and what is next

The order in which the language was built, slice by slice, each stretch with the numbers of its choices
(in [`design/decisions/`](../../design/decisions/README.md)), and the slices that come next.

## The back end, piece by piece

The back end, one piece of the language at a time, each compared with the interpreter, run under the
sanitizers and measured against C. Every example that runs in the interpreter and has no `test` block is
now compiled, and printing a value allocates nothing. Modules (`use`, `public`, `readonly`) are compiled
too, and with them the stock and invoice example. A `match` gives its value inside a larger expression, and
`try` and `?? return` stand after a value that owns memory and has no name; the few positions still refused are
listed in 81. The test command runs on compiled code too (`sg test --compiled`). Arrays (`T[N]`) and slices
(`read T[]`, `ref T[]`) are compiled, and a buffer on the stack takes the time of the same buffer in C.
The bit operators and numbers in hex and binary are in the checker, the interpreter and compiled code,
and the sensor example is written as the design wrote it. So are the integer types the design names, the
unsigned ones included, and a hash written with them takes the time of the same hash in C. So are `float`
and `double`, and the n-body simulation takes the time of the same program in C. So are `parse`, the
constants of the number types, the conversions that do not panic and the math methods, and reading a
million numbers out of text takes about the time of `strtoll` and `strtod`. So are `char`, going over a
text (`chars`, `split`, `splitWhitespace`, `lines`), `trim` and the searches, and the log summary is
written as the design wrote it. A text is built piece by piece where it is (`write`, `clear`,
`string.withCapacity`), and building a million lines takes the time of `sprintf` into one buffer in C.
A program reads and writes files whole, reads its input line by line into one text, and sees its command
line (`main(List<string> args)`); it writes to the standard error with `printError` and ends with a code of
its choice with `exit`. Reading two million lines takes 0.82 times `getline` in C, which does not check
that they are text. A file is read and written piece by piece through a `StreamReader` and a
`StreamWriter`, `Stdin`, `Stdout` and `Stderr` are such streams, and a writer left open in a local
variable is a compile error; copying the log line by line into another file takes 0.83 times the time
of `getline` and `fprintf` in C. A writer appends with `File.openAppend`, and bytes are read and
written piece by piece (`readBytes`, `writeBytes`); copying the log as bytes takes 0.94 times the time of
`fread` and `fwrite` in C. A value in `$"..."` takes a width and a letter, as in C# (`{n,5}`, `{b:X2}`,
`{mask:b8}`, `{n:D3}`, `{x:F2}`), and `parseHex` reads hex; printing two million lines with them takes
0.89 times the time of `printf` in C. `list.addAll(slice)` copies a slice of `ICopyable` items to the end of
a list, and gathering a gigabyte of bytes in pieces of up to 255 with it takes the time of `memcpy` in C;
`sort` and `reverse` work on an array and through a `ref T[]`, and on a range in front of them. A pattern
stands inside a pattern (`Add(Number(0), right)`), a `match` looks at text, and an enum has methods; a
`match` on text takes the time of a chain of `memcmp` in C. Patterns are joined with `or`, numbers and
characters come in ranges (`'a'..='z'`), and `null`, `true` and `false` are patterns; sorting bytes into
the classes of a lexer takes 0.87 times the time of the chain of `if`s in C. The names of `is` reach along
`&&` (`if int.parse(read text) is Ok(value) && value > 0 { ... }`), and `is not null` and `is null` narrow
along `&&` and `||`, as in C#; in compiled code a name is one pointer set inside the condition. An
assignment computes its right side first and then finds the place, as Rust does, so the right side can
read a borrow of the value it replaces (`b = Box { n = r.n + 1 }`) and can grow the list it is written
into. `text.replaceAll(old, new)` and `text.repeat(n)` give a new text, and a call of them whose result is
thrown away is a compile error; rewriting lines with them takes 0.94 times the time of the same program in C.
So is every other built-in method that only gives a value (`line.trim()`, `xs.contains(3)` alone); since
the seventy-seventh slice every call that gives a value is, `removeLast` and the functions you write too
(`_ = xs.removeLast()` drops one on purpose). `!` swaps what
a test of `null` says (`if !(x is null)`), and after `while x is null { ... }` the variable is not `null`.
The names of `is not` are seen where it fails, after the `if` too (`if int.parse(read text) is not Ok(n) {
return }` and then `n`), and so are those of an `is` after an `if` whose `else` leaves.
`ulong.fromLittleEndian(data[at..at + 8])` reads a number out of exactly as many bytes as its type takes,
`n.toLittleEndian()` gives its bytes as an array, and the big-endian forms read and write the highest byte
first; XXH64 written with them takes 1.03 times the time of C, and 1.23 times in a checked build, where it
took 3.6.

## Several owners

A value can have several owners: `new shared x`, `share x` and `weak x`, and a type has a second name
with `alias`. What a `shared checked` value points to is changed through any owner, each access checked
against the borrows in progress: a conflict through the same variable is a compile error, one through
another a panic with both lines. `read x as n { }` and `ref x as n { }` lend it for a block, a method takes
the owner with `read FolderRef this`, and the `shared` values that hold each other up when a program or a
test ends are reported. The design's folder tree and its cities and roads run as it wrote them (the
cities without the lambda). All of it is compiled too: a `shared` value is a pointer with the counts in
front of it, the borrows of a `shared checked` one are checked where the checker opened it, and a debug
build reports the leaks; the folder tree takes 1.53 times the same tree in C with plain pointers.

## Tasks

Tasks start with `Task.run(work, x)` and are waited for with `t.wait()`; a task that is not waited for is a
compile error, and what goes to a task owns all it holds. What several tasks change is a `shared locked`
value, reached only inside a `lock` block, and nothing in such a block waits, so locks and waits cannot
deadlock. In the interpreter a task runs on a thread of its own when it is waited for, and the output is the
same on every run; the counter of the syntax draft and the two files of the examples run as the design wrote
them.

All of it is compiled too: a task is a thread of the system with a stack of 8 MB (1 GB since the hundred-and-sixty-sixth slice), a `locked` value has a
mutex in front of its counts, the output stays whole and a panic names its task as in the interpreter, and
every program with tasks runs clean under the thread sanitizer. Four tasks adding to a locked total take the
time of the same program in C with threads and a mutex.

## Async

Async functions run in the interpreter as C# runs them: `async int count()` gives a `Task<int>` that has
started, `await` waits without holding the thread, and `Task.delay(ms)` lets time go by. Waiting the wrong
way is a compile error: `wait`, input and output that holds the thread and a function that does either, in
an async function; `await` in a `lock` block; an async function that awaits itself. Every task is a fiber
that gets the turn where another waits, and the clock moves only when all wait, so the output is the same
on every run. A task is cancelled only where it looks at its token, with `token.check()` or a delay given
the token, and a cancellation is an error of its own, `Cancelled`, which `try` turns into an `IoError`; files
and the input are read and written the async way, with a token that may come last.

Async functions, delays and cancellation are compiled too: an async function is a machine whose variables
live in a frame, `await f()` runs `f` in a frame inside the caller's, and a task is one allocation that runs
on the caller's thread until it first waits, then on a pool of threads, one for each core. Every such
program gives the interpreter's output and runs clean under the thread sanitizer, and what async adds to a
call that does not wait is 1.08 times the same calls in C. Input and output the async way is compiled as
well: the work is done on threads of input and output, started as they are needed, while the task waits,
and a read that the block of a reader already holds is done in place, so reading the input line by line
the async way takes 1.28 times the same program in C (without async, less than the time of C). Tasks are kept
in a list (`List<Task<R>>`) and waited for all at once (`await Task.whenAll(tasks)`, what each gave in the
order of the list) or as they end (`await Task.whenAny(ref tasks)`), and a list whose tasks are not all
waited for is a compile error; compiled, each list has a group that its tasks tell as they end. Streams
are opened, written and closed the async way (`File.createTextAsync`, `await writer.writeLineAsync(x)`,
`await writer.closeAsync()`), and a writer an async function drops on its way out is written and closed
the async way too, awaited where it is dropped, so a thread of the pool never writes a file; copying the
log line by line the async way takes 1.04 times the same program in C. The network is there too: a
`TcpListener` takes connections and a `TcpStream` receives and sends bytes, without async and with it;
compiled, a thread of the pool with nothing to do waits for every socket a task waits for, with epoll or
kqueue, and a cancel ends a wait for a socket, or for a line of the input, at once. An echo server with
eight clients takes the time of the same program in C with blocking threads the async way on macOS (1.03
times), and the time of C without async; with work in each message, the time of C. A connection
is read line by line through a `StreamReader` of its own (`conn.reader()`), which borrows it while it
goes on sending, and a line longer than 64 KB is an error; reading two million lines sent over the
loopback takes 1.14 times `getline` in C, which does not check that they are text (0.89 times without the
check): a reader checks the text of its block at once, not line by line. A fractional number is printed
with Dragonbox, in a third of the time of `printf("%.17g")` in C. Raw memory is there (`raw T`, `unsafe`,
`Memory.allocate`, `Memory.reallocate`, `Memory.copy`, `Memory.free`), checked by the interpreter and not by compiled code, and a
ring buffer over it takes the time of C. C is called through `extern` blocks, linked with the libraries
they name, with C text (`CString`) and the items of a buffer (`buffer.pointer()`), and zlib wrapped in a
module of its own needs no `unsafe` where it is used; sixteen gigabytes through zlib's `crc32` take the time
of the same calls in C. A type of your own is `IDisposable` (its `dispose` runs where its last owner ends)
and `IClosable` (a local of it is closed), a type of C is only pointed at, and a struct of plain data goes
to C by value; zlib's stream, wrapped in a `Deflater`, compresses a gigabyte in 1.04 times the time of the
same calls in C. The clock is there: `Instant` for measuring, `Duration` for a span of time and `DateTime`
for the calendar in UTC, written in SG in the language's own module; ten million readings of the clock
take the time of `clock_gettime` in C, and taking ten million moments apart takes 0.29 times `gmtime_r`.
Random numbers are there too: `Random`, xoshiro256\*\* with a seed, the same numbers everywhere, and
`SecureRandom`, the system's bytes for keys and tokens; a hundred million numbers in a range, and a
gigabyte of the system's bytes, take the time of the same code in C. Folders, paths and the environment are there: `File.move` that never
writes over a file, `Directory.list` sorted the same way everywhere, `deleteAll` that never follows a link,
`Path`, and `Environment.get`; listing a folder of ten thousand files and asking about a file take the time
of `readdir` and `stat` in C. Another program is run and waited for (`Command`, with `run`, `output` and
`status`), with no shell, a table of the environment of its own, an input of its own written while its
output is read, and no descriptor of ours handed to it; starting a program takes 0.70 times
`posix_spawnp` in C, and keeping its output 1.49 times reading the pipe, all of it the check that it is text. The other places in "Slower than C"
wait. A program is also started and talked to while it runs (`start`, its pipes taken out of the
`Process` as a writer and readers, `wait`, `kill`, `terminate`), and one that is not waited for is a
compile error, or stopped where it ends; the async versions take a token, and a cancel stops the program.
A method can be async. Reading the output of a started program line by line takes 0.85 times `popen` and `getline` in C. A character is tested against the tables of Unicode 17.0 and a text changes its case by Unicode's full mappings, which takes a quarter of the time of `towupper` in C. Datagrams are sent and received (`UdpSocket`), and an address is read and printed in SG (`SocketAddress`); an echo over UDP takes the time of C without async, and 1.11 times C (1.49 on Linux) the async way. With them the plan made before a preview of the language (04, "Calling C, the direction") is done. The scheduler of async tasks came close to Tokio's in three slices written in the C of the runtime with no library: a thread of the pool waits on the loop of the network itself, a socket goes on the loop once, and each thread has a queue of its own that the others steal from. An echo over TCP takes 0.89 times C on macOS (1.86 before) and 7.4 times on Linux (28 before, where Tokio takes 5.5), and an echo over UDP 1.06 and 0.57 times C.

## Reaching what C reaches

No preview comes out while there is work that C can do and SG cannot (04, "Reaching what C reaches, the
direction", choices 703-718). The slices from the eighty-fourth close that gap in this order: a C file
compiled beside the program, the variables of C, `errno` and a pointer as a number; functions of SG that
C calls (`export`, `CFunc`); calls of C with a varying count of arguments and sqlite; libcurl; signals;
unions, bit fields, `packed` and alignment; atomics and `volatile`; a library built from SG; building
without an operating system; and a RISC-V kernel in QEMU. Windows is talked through after them. The eighty-fourth is
written: a C file is compiled into the unit of the program, so a function of it called in a loop takes the
time of the same loop in C, the variables of C are read and written inside `unsafe`, `errno` is read after a
call and made an `IoError`, and an address is a number when it has to be (719-730). The eighty-fifth is
written: C calls functions of SG (`export`), pointers to functions go both ways (`CFunc`), and a callback
reaches its state through the `void*` C gives back; ten million numbers sorted by `qsort` with a
comparator of SG take the time of the same sort with a comparator of C (731-749). The eighty-sixth is
written: a function of C that takes `...` is called with the types each value says, a number without a
type being an error there, and SQLite is wrapped in a module whose users write no `unsafe`, as fast as C
(750-760). The eighty-seventh is written: libcurl is wrapped the same way, with safe defaults (only
`http` and `https`, certificates always checked, a limit on what a response brings), `Memory.view` gives
the bytes C hands a callback to a list in one copy, and a call of C no longer holds up the other tasks in
the interpreter (761-778). The eighty-eighth is written: a program listens for signals and takes them one
at a time (`Signals.listen`, `next`, `nextAsync`), with no handler of its own, and `examples/shutdown` is a
server that ends cleanly on Ctrl-C or `kill`, tested with real signals sent from outside (779-799). The eighty-ninth is
written: unions, bit fields, `packed` and `align` are laid out as C lays them out on each system, Windows
included, and a binary header is read out of its bytes with no `unsafe` (800-829). The ninetieth is written:
atomic values with the orders of C11, checked when the program is compiled, and `volatile` reads and writes
of raw memory; `examples/queue` is a queue without locks for many producers and many consumers written with
no `unsafe` (830-859). The ninety-first is written: `sg build --library` and `--shared` make a static or
a shared library of SG with its header, C holds values of SG by their address and lends them back, and
`examples/calclib` is a calculator in SG that a program of C uses (860-885). The ninety-third is written:
`sg build --freestanding` gives an object for a machine without an operating system, which takes nothing of
C's library, gives a panic to the program's `onPanic` and takes memory from its `allocate`; what needs a
system is a compile error where it is written, and `examples/bare` runs with a machine of this computer
(895-913). The ninety-fourth is written: `examples/kernel` boots in QEMU's `virt` machine, writes to its
serial port and takes interrupts of the timer, its devices driven in SG and only the instructions of the
core in C, and links with nothing but its own object (914-927). With it, every program of the threshold
runs and is tested, so the threshold of 04 is reached. Next is Windows, talked through (718), and then a
preview of the language.

## Windows

Windows has been talked through (04, "Windows, the direction", choices 928-942): Windows 10 and 11 on
x86-64 and 64-bit Arm, built by Clang with C's library inside the program, tested by GitHub's machines with
Windows on every push to its branch. What does not need Windows comes first, on Linux and macOS: the
ninety-fifth slice is written: `CLong` and `CULong` (C's `long`, 32 bits on Windows), `Path.joinInside`,
`ExitStatus.Code(int)`, `C.lastError()` and `IoError.fromErrno` (943-962); the ninety-sixth is written:
`-L folder`, an `extern` block named by several names of its library, `sg test --compiled` without `fork`,
and a count of the blocks of values that reports a leak on every system (963-979). Six slices of Windows
follow; the first, the base, is written: the interpreter and compiled programs run there with the console,
files and paths, the clock, random bytes and the environment, `OperatingSystem.isWindows()` tells a
program its system, and what Windows does not run yet is a compile error that names its slice (980-998).
The second is written too: tasks, threads, locks, atomics and the async scheduler run on Windows, a delay
of a millisecond waits about a millisecond there, and a write to the console holds its stream (999-1014).
The third is written: the network and async input and output run on Windows, the loop asking the driver
under the sockets on a completion port, a port held alone, and a datagram that came back told as Linux
and macOS tell it (1015-1031). The fourth is written: other programs and signals run on Windows, a
program started through `CreateProcessW` with its words quoted as it reads them back, a batch file only
by its extension and escaped, named pipes overlapped on our end, Ctrl-C, Ctrl-Break and the console
closed as `Interrupt` and `Terminate`, and a command line read without `shell32` (1032-1049). The fifth
is written: C runs on Windows, the interpreter's wrappers a DLL looked for only in the program's folder,
the folders of `-L` and `System32`, a library of SG built as `x.lib` or `x.dll`, the DLLs of `-L` copied
beside a program, and the libraries of the examples taken from vcpkg on the CI (1050-1067). The sixth
and last is written: everything is tested on Windows, the program without an operating system and the
kernel in QEMU included, a debug build no longer needs the C compiler's library for a division of 128
bits, and the benchmarks are measured against C there too, most in its time and those that lean on
Windows' C library several times faster (1068-1079).

## What C has and SG lacked

Before a preview of the language (942) comes what the
language and its library still lack beside C. Consts first, decided with the statics before them (1080-1099):
the hundred-and-third slice is written: `const` at the top of a file and in a block, arrays whose items are
counted, the bytes of a file with `embed`, the count of an array from a const and a const in a pattern, its
value found when the program is compiled and kept in compiled code as one `static const` (1109-1119). The
hundred-and-fourth is written: a const given the value of any function, run by the interpreter when the
program is compiled, with what the function and those it calls do checked to give the same value on every
machine (1100-1108, 1124-1134). The hundred-and-fifth is written: statics, read only, `atomic` and `locked`,
a value known from the start lying in the program's data and any other found the first time it is used, once,
by whichever task comes first (1088-1097, 1135-1147). The lacks of the language measured against C23 and the
draft of C2y were put in a table, with what Rust, C#, Go and Zig have that costs nothing when the program runs,
and those taken come in three slices before the library's. The hundred-and-sixth is written: loops with a name
(`break outer`, `continue outer`), counting down with `(a..b).reversed()`, C#'s raw text and `const assert`,
which alone measures the size of a type; on the way, what a loop moved is followed at every way out of it
(1148-1166). The hundred-and-seventh is written: an enum with numbers of a type it names (`enum Block : byte {
Image = 0x2C }`, `(byte)block`, `Block.fromValue(b)`) and the operations on the bits of an integer (C23's
`<stdbit.h>`: `countOnes`, `rotateLeft`, `reverseBytes`, `log2` and the others) (1167-1192). The
hundred-and-eighth is written: the default value of a field (`int port = 80`), `p with { x = 3 }` and `a?.b`
(1193-1210); on the way, a `match` that gives a borrow keeps what it looks at lent. Then the library, by the
order of C11. The hundred-and-ninth is written: a reader and a writer of a file move with `seek(SeekFrom...)`,
`File.openWrite` writes over what a file holds, and `File.createTemp` makes a file only its user can open
(1211-1222). The hundred-and-tenth is written: the rest of `<math.h>` as methods (`sinh`, `cbrt`, `hypot`,
`erf`, `gamma`, `expMinusOne`, `roundToEven`, `exponent`, `nextUp` and the others), `abs`, `clamp` and the
saturating operations and conversions on integers, `tryNegate`, and `Memory.zeroSecurely` (1225-1248). The
hundred-and-eleventh is written: `binarySearch` on items in order, which gives the first equal one, with
`lowerBound` and `upperBound` (1249-1257). The hundred-and-twelfth is written: `lock ... when`, a block that
waits under a lock until its condition holds and is woken by every `lock` block on the value that ends, in
place of a condition variable that is told by hand, `await lock ... when` in async code (1259-1275). The
hundred-and-thirteenth is written: channels, `Channel<T>(n)` and the `Sender<T>`s it makes, which end for their
receivers when the last sender ends, with no `close` to forget (1276-1299). The hundred-and-fourteenth is written:
the local time zone, `DateTimeOffset` (`d.toLocal()`, `withOffset`, `DateTimeOffset.local`), and dates written
and read in RFC 3339 (1300-1317).

## Hardening

The hundred-and-fifteenth begins the hardening, before the preview: the
command line tested end to end, with its exit codes written down, and the few command lines it took that
were not usages refused; an output closed early ends a program the same way interpreted and compiled
(1318-1330); a review of the soundness of the checker, the boundary of `unsafe` and C, the C runtime and the
tool runs beside it. The hundred-and-sixteenth fixes what that review found, first the small faults, each in
one place: the files a build makes on the way are in a folder only its user opens (1332, 1333); an `export`
function is called from any thread, and C's names are not taken by one (1334); a struct with no fields
holds one byte (1335); a line is written with the lengths of its texts, the byte 0 and more than 2 GB
included, and faster (1336); eight faults of the tool itself, where a program made `sg` panic, overflow its
stack or wait, are errors or panics of the program (1337); what had no bound has one, said where it is met:
a value takes at most 2^61 - 1 bytes, a program nests at most 1000 deep, a const stops growing at 64 MB, a
value nested too deep for the interpreter's stack is a panic, and a large frame is touched page by page
before it is used, so a function never runs past its stack into another thread's (1338, 1341-1345); a
file a program takes in lies in the folder of the file that names it, a name goes to the linker whole, a
DLL is copied by its name only, a task lets go of its task while it has the turn, and C is lent a value at
the alignment of its type (1339); a function whose frame no stack holds is an error of `sg build` (1346). The
hundred-and-seventeenth and the next fix the rules of borrowing: what a part of a call lends lasts until the
call runs, with no exception (1340, 1347); an item a loop lends borrows the collection, borrows join where
ways join and are held into the next round of a loop, writing through a `ref` variable uses it, and
what `lock` and `read ... as` open is lent for their block only, a `ref` reached through `read` only
reads, what a collection keeps it keeps all of, an `IDisposable` value uses its borrow where its block ends, and
what a `shared checked` value holds, looked at, is lent for its line (1340); compiled code finds the
receiver of a built-in method before it computes the arguments (1348);
and then the front end was fuzzed, its rules of safety tried with mutants and its programs fuzzed against
compiled code (1323-1325, 1349-1368), which found an end of a channel behind a pointer that `sg build` could
not compile, a `ref` of a `shared checked` value and an index that changes its text that compiled code turned
into reads of freed memory, and the loops whose overflow check is left out untested (1377-1382). An editor shows the first error as a
program is written and applies four hints with one click (`sg lsp`, `editors/vscode`, 1369-1376); the type
under the pointer, going to a definition and completion come after it.

## The site, and the library grows

The web site teaches the language in a book and pages of its library, every program on them run (1383-1397),
and what writing it found is fixed, each after a test that shows it: a build whose program would take the name
of its folder asks for `-o`, the tool's own output ends quietly when closed, a type of `std` named only in
`$"..."` is found, and a score of hints and messages lead to code that compiles, the index panic among them
naming `xs.get(i)` (1398-1402). The library grows before the reference (1406): hex and Base64 are written
(`Hex`, `Base64`, read strictly, 1407), CRC-32 (`Crc32`, sixteen bytes in a step, 1408, 1414, 1415) and
SHA-256 with HMAC (`Sha256`, `Hmac`, `Bytes.equalInConstantTime`, 1409) and the command line (`CommandLine`,
GNU's way of writing, 1410, 1423-1433) and JSON (`Json`, `JsonValue`, read strictly and tested with
JSONTestSuite, 1411, 1434-1445) and a log (`Log`, a level that is off building nothing, 1412, 1447-1456), and regular expressions (`Regex`, RE2's
meaning, a pattern of the program checked when it is compiled, and the general category of Unicode with
`c.category()`, 1457-1481), and compression (`Deflate`, `Zlib`, `Gzip`, zlib's bytes at every level, opened with a limit, 1465, 1466,
1482-1500), and zip archives (`ZipReader`, `ZipWriter`, checked before anything is read, 1467, 1490, 1491,
1501-1524).

## Trials against Rust and Zig

Real programs are now written in SG, Rust and Zig and measured against each other, each
difference a choice (1418, `trials/`): `grep` and `wc` first, which brought a lazy DFA to `Regex`, the C
compiler `CC` names and an `IoError` written as a sentence (1525-1539). What they found is made right before
the next trial (1543): `print` first, which writes into a block of the program's own, its lines put
together where they are printed (1544-1546), and ends compiled code where it cannot write, as it ends the
interpreter (1547); then reading lines and a search for a plain text, found by its two rarest bytes, and
UTF-8 checked faster (1549, 1550).

## Packages

Packages are here (1552, 1555-1583): a program's `sg.project` names
them, `sg add` fetches them by `git`, with no registry, pinned by the SHA-256 of their files in `sg.lock`
and kept in a cache, the versions chosen by minimal version selection, the `unsafe` of each allowed only
by the program, and a folder `internal` keeps a library's own modules to itself.

## The second review of safety

A second review of safety
(1589) came after them, and what it found is fixed first (1590): what a package or a project brings is
never run or followed, and a package is kept only as itself (1591); the rules of borrowing are made rules,
not cases (1592), and a generator of programs that borrow tries them (1593); the modules of `std` that read
what others write hold on what they are given (1594); compiled code does what the interpreter does where
it did not (1595, 1601-1603); and the tool holds on what a program or a folder gives it (1596, 1604).
A const is made of constant expressions alone, with no calls, as in C# and Go (1606-1608), and a range lent
as `ref` is counted among what a call lends (1610), and `copyFrom` copies the items of a window over as many,
inside one place too (1597, 1609), and Pike's machine copies a thread's slots once, as Rust's does (1598).
A text is put in a normal form of Unicode by the compiler's own tables, as its case is, and every line of
Unicode's tests gives what it should (1599, 1611-1614); zip names are compared in it (1615). The last
parameters of a function may have default values, which a call that leaves them out gets as if it wrote
them (1620-1624), the token of `std` among them (1623), and JSON is written to the depth it is read, which
`JsonOptions` changes for both (1600, 1617-1619).

## Every module measured

Every module of `std` is now measured against Rust and
Zig, and a new one comes in with its measurement (1553, 1629-1637): JSON first, where a `JsonValue` takes 32
bytes and not 96 and an object gives its values in order (1638-1640), then compression and zip, where a
match is compared and copied eight bytes at a time, a list is made at its size (`List<T>.repeat`,
`List<T>.withCapacity`) and a zip reader lends its entries and holds 20 MB for 100,000 of them
(1642-1652), then SHA-256, HMAC, CRC-32 and Adler-32, which go through the processor's own instructions
where it has them and lose to Rust and Zig by at most 1.3 times, from six to nine (1653-1658), then hex,
Base64 and Unicode, where hex and Base64 go through tables and blocks on the stack, a character is written
into a text without a call, and a text or a list kept by the program takes what they write (`encodeInto`,
`decodeInto`), from nine to twelve times slower down to 1.25 to 1.54, and the categories and normal forms
of Unicode were ahead of ICU4X and ICU4C as they stood (1659-1666), then time, random numbers and the log,
where a number written with a least count of digits no longer goes through `snprintf`, which wrote dates in
2.4 times the time of `chrono` and now in its time, the lines of tasks on macOS wait on a lock of the
program's own, the monotonic clock of macOS is the one Rust reads, and a moment in a time zone and a token
of the system's bytes are left slower on purpose or for later (1667-1677), then the network, where an
address is written into the text where it goes and reads ten million in the time of Zig and three quarters of
Rust's, a hex number in `$"..."` no longer goes through a format read at run time, a socket found empty or
full is waited for on the loop at once, as Tokio does, and each call of the network in an async function
takes 224 bytes of one room in its frame, where each took 600 of its own, so 1,000 connections hold what
Tokio's hold; the program measured stopped for good once, when the ports of the machine ran out and the task
that waited for clients was waited for, so the server closes first, a measurement stops at a run that hangs
or fails, and an exit with an error will cancel the tasks it lets go (1678-1690); then an exit with an error
lets its tasks go before it waits for them, as Swift's task groups and Kotlin's `coroutineScope` do: a wait in
them that can say so ends with `Cancelled`, and a delay or a channel without a token runs on (1691-1695).
The hundred-and-fifty-sixth slice measured servers on Linux: a store that speaks a part of Redis's protocol and
an HTTP server, each in SG, Rust, Zig and C under one load written in C, idle, under load, at fixed rates and for
30 minutes. SG holds the least memory of the three languages in all cases but two and the best tail where many connections wait,
and on one core answers more than C, but on four it gets 0.64 times the answers of Zig's threads with few
connections, because a request is read on one core and served on another; the pool now counts the cores the
program may run on, and `is Ok(text)` on a borrowed text names a `read string` (1698-1707).
The hundred-and-fifty-seventh gave each thread of the pool a loop of the network of its own, which a thread with
nothing to do waits on and is woken through; a socket goes on the loop of the thread with the fewest and stays
there, and the clock's thread looks at the loop of a thread busy with one task for long. With 50 connections
the store answers 1,342,000 times a second on Linux where it answered 578,000, 1.49 times Zig's threads and 0.91
times C, and the three systems work the same way; at 70% of the load the tail grew to C's, and two ends that talk inside one program
lost to `tokio`, both kept to be mended (1708-1714).
The hundred-and-fifty-eighth gave a server what keeps it standing: a `TaskGroup`, which holds tasks that give
nothing, lets go of each as it ends and has `whenRoom` wait while a limit of them run, and is waited for with
`whenAll`, which with a token cuts the tasks left and still waits for them; and `cancelAfter`, which sets the
time a source cancels itself again with one atomic write, so a silent connection is closed. The servers keep
their connections in a group. A token made and used in one line no longer keeps its source for ever, a task can
no longer be put on the heap where nobody waits for it, and `CancellationSource.after(0)` is cancelled at once
in the interpreter too (1715-1730). The group costs nothing on the servers' numbers; a limit on the time of a request costs 3 to 4% of the
answers, and beside 10,000 slow clients answers the busy ones within 807 µs at p99 where `tokio` takes 2.47 ms.
The hundred-and-fifty-ninth begins with a list of borrows, `List<read T>`, which follows each source on its own
and which `clear()` lets go of, so one list of pieces is filled again in every round of a loop (1731-1749).
On it a reader lends its block: `buffered()` gives what it holds where it lies, `consume(n)` gives that out,
and `fill()` or `fillAsync` reads more, also when the block holds half a message; the block of a connection
starts at 4 KB and grows to its limit, past which `fill` is the new `IoError.TooLong`. `sendPieces` sends the
windows of a list with `writev`, the list's memory given to the system as it is. The two servers read through
the reader where they kept a buffer of their own, in the same time and memory (an idle connection holds 4.95 KB
where it held 4.98), and a head with a body of 64 KB goes out with `sendPieces` in 0.97 times the time of C's
`writev`, 0.60 times that of a copy into one buffer. The first task that looks at the block of `Stdin` holds
the input, and a read of it by another task after that is a panic (1746). A task of a `TaskGroup` is now freed before the group's lock
is let go, so a program that ends right after `whenAll` no longer finds it taken.
Before it, a thread of the pool that went to sleep on its own loop of the network could lose the wake sent to
it, when the clock's watch held that loop for a short round just then, and wait for ever; it now looks at its
flag once it holds the loop.
The hundred-and-sixtieth asks what the servers stand and where they break (1750-1763). A load that rises
until each server answers less than half of it in time finds SG's store breaking at 449,000 requests a second on
two cores, beside Rust's 449,000 and C's 474,000, and its HTTP server at 470,000, beside C's 499,000 and hyper's
321,000; past that point SG and `tokio` keep answering 350,000 a second while C answers almost nothing in time.
SG read its sockets with `read`, the others with `recv`; with `recv` the store answers 11% more before it breaks.
A stand of its own, `trials/server/load/stand.c`, starts a server and resets its connections at random points,
closes half of them, sends a byte at a time, does not read, sends what is not the protocol, outnumbers its
descriptors and sends it SIGTERM; after each round the server must answer, be back to its descriptors and hold
no more memory idle. Its quick level runs in `cargo test` and, from this slice, in a job of the continuous
integration on Linux. It found SG's store holding all a client asked for that did not read (20 such clients, 3
GB, as in the C version), now 64 KB of answers at a time, and a limit on a request that did not cover the
sending of its answers; the servers can be stopped with SIGTERM and a grace. On a machine given 100 local
ports, an SG client's connections past them give `IoError.AddressNotAvailable`, a variant new in this slice
(1764), and the program goes on, a test run alone by the same job. In a short try of the heavy level
SG's servers stood everywhere, C's spun with their descriptors taken, and `tokio`'s grew round by round after
resets and clients that do not read ([What the servers stand](../../benchmarks/robustness.md)).
The hundred-and-sixty-first gives the library two things the language lacked, found by a first try of HTTP: a
slice that may be missing, `read T[]?`, which a lookup that lends gives back (a window of length -1 in C, as a
`read string?`), and `CancellationSource.linked(read token)`, a source cancelled with the token's source and
by itself, so that a library sets a time limit of its own beside its caller's token (1774, 1775).
The hundred-and-sixty-second is `std/http`, the server's side of HTTP/1.1, written in SG: the program pulls each
request and answers it, a request is read where it lies with nothing copied, connections are kept open and
pipelined answers sent together, and what is malformed or too large the module answers itself, `Host` and the
form of the target checked as RFC 9112 asks (1765 to 1794). The lane's HTTP server is written on it, 2.2%
behind the one written by hand with the same limits; 55 requests on the edges of HTTP/1.1 are a golden test,
and 62 are set beside hyper's answers by hand. Writing it put right the checker's view of a field written
from another and of formatted text, gave tokens `canBeCancelled()`, and let a source of cancellation let go of
leave the clock at once.
The hundred-and-sixty-third measures the last modules 1637 names, the command line, the environment and paths,
against `clap`, `lexopt`, `std::env`, `std::path` and Zig's library (1795 to 1801): SG's programs are the
smallest, 34 to 83 KB, and hold the least memory but where Zig keeps views of ten thousand arguments. Paths
took twice Zig's time: a line of texts alone, `$"{a}/{b}".toString()`, read a format of `printf` twice, and
is now copied straight into its text in every program; and `Path.push` adds a name to a path where it lies,
as Rust's `PathBuf::push` (1802), which puts SG ahead of Zig.
The hundred-and-sixty-fourth takes up what `grep` was left behind on. A text in any case is looked for
sixteen places at a time with no branch, which the C compiler makes vector code of, and a pattern that is only
such a text runs no DFA: `-i error` takes 0.077 s, from 0.147 s, ahead of Rust's 0.086 s. The DFA's loop reads its
table through `getUnchecked`, which reads without the check of the index in a release build and only the
language's own module may write (1803): the address takes 0.189 s, from 0.232 s, against Rust's 0.149 s.
The hundred-and-sixty-fifth searches from the inner text, as Rust's `regex` does: where a pattern is a
concatenation with plain text after its first piece, the search finds that text, reads what comes before it
backwards to where a match starts and the pattern forwards from there, when nothing before it can read the
text's first character, so that no match can start earlier. `grep` of the address takes 0.133 s, ahead of
Rust's 0.148 s, and `findAll` of `\bcache\b` over 100 MB 0.032 s, from 0.210 s (Rust 0.037 s). A DFA's state
with no step is now one state, whatever came before it; made once for each way of what came before, a search
could read past the end of a match to the end of the text.
The hundred-and-sixty-sixth writes a `jq` of JSON in SG, Rust and Zig, held byte for byte to jq 1.8.2 by
44 cases and suites of 3,681 and 6,128 more, and measured beside jq and jaq: SG is ahead of jq in every
case and of Rust in all but five, and behind Zig by 20 to 30% where records are read (1 GB written back:
SG 10.8 s and 6.1 GB, Zig 8.4 s and 5.8 GB, Rust 21.4 s and 10.3 GB, jq 33.7 s and 11.9 GB). What the trial
asked of the language was built in the slice: `JsonReader`, the tokens of JSON one after another (1814);
`: IClonable`, decided long before and never built (1818); `makeUnique`, a `shared` value changed in
place when it has one owner (1813), without which adding to an array a million times did not end; a
stack of 1 GB for `main` and each task, and a stack that overflows told as a panic on every system (1815,
1821); `try` in an argument of compiled code where only reads come before it (1817); `(?x)` in `Regex`
(1822). And what it found: `sort` now merges the runs the items already make (ten million in order: 1.2 s
→ 0.11 s), in the interpreter step for step.
After it, the interpreter's bound on nested calls follows its stack of 1 GB, as compiled code's does, in
place of the 5,000 calls it had (1823): a call took it 36 KB of stack, and with the rare arms of the walk
put apart and its errors boxed it takes about 2.5 KB, so about 380,000 calls fit, and `jq`'s comparison
10,001 deep runs in the interpreter too. A `JsonToken` is `IFormattable` (1826). And the first part of
1820: the interpreter lets go of a value with a list of its own, where Rust's recursive drop ended it
without a word at ten million levels.

Slice 167 finished 1820 as 1827-1830 narrowed it: compiled code stays as it is, its stack of 1 GB holding ten
million levels, and the interpreter writes, copies, compares and makes the keys of a value with a list of its
own, so it walks a chain of a million links as compiled code does (writing one was a panic); a map, a set and
a channel are let go with the list too. `Json.parse` and `toJson` keep what is open on a list, so `maxDepth`
is the only bound: a million levels read and written compiled in 0.8 s, at a cost of 1% to 6% in reading.

Slice 168 (1832-1834) gave that cost back: `Json.parse` and `toJson` call themselves again, and where no more
than an eighth of the thread's stack is left (`System.stackLow()`, for `std` alone, looked at every 16
levels) the rest of the value goes to the list of 167. Compiled, the list takes over about 1.7 million levels
down; side by side with the recursion of before, in a program that looks members up, reading and writing
take the same time, where the list took 1% to 5% more. The interpreter no longer makes a borrow of a borrow
when a recursion passes its `ref` on, which made each step read through all the ones before it: 10,000
levels of `Json.parse` took 125 s, now 0.64 s.

Slice 169 (1835) measured the walks of the interpreter that 167 put on a list, against the recursion of
before: writing took half the time and `==` a tenth less, but `clone`, keys and sorting 8% to 20% more, the
list being made for every small value. A key or a copy of a value with no deeper parts is now made at once,
and the walks stay on their list (1835): every one is as fast as the recursion or faster, but letting go, at
4%. On the way: a long list was sorted in the square of its length (100,000 numbers in 1.15 s, now 0.09 s),
and `map.add` wrote every key into text in case it panicked, calling a key's own `format`, which compiled
code calls only for the panic.

Slice 170 (1836): a function of compiled code whose values may take a page of its stack touched the frame
and 64 KB more at every call, so that a frame larger than the stack ends at the page below it (1345); it now
touches only where the frame may reach the bottom eighth of the stack, below the mark of 1833. A `def` of
SG's `jq` called ten million times took 1.24 s, now 0.88 s.

Slice 171 (1824, 1825, 1837) made the numbers of the three versions of `jq` one way, as 1819 asks: a whole
number of up to 15 digits read is its `double`, any other keeps its literal and works out its `double`
when it is wanted, two numbers read are compared by their `double`s first, and a whole `double` is written
as an integer. SG had written every long number into text as it read it: the numbers of 100 MB are written
back in 0.77 s, where they took 2.11 s (Zig 0.61 s, Rust 1.90 s), and ten million whole numbers in
0.16 s, where they took 0.70 s.

Slice 172 (1839) ran each suite of `jq` on all three versions, where each had been run on its own: they
differed in 101 cases, each taken back to jq 1.8.2 and made one way, with more found round them that the
three had alike (jq's grammar of `as` and of `-`, constant keys, paths through `reduce`, ties of doubles in
Rust, SIGPIPE). The suites are kept in `trials/jq/tests` and run by hand against jq.

Slice 173 (1840-1843) looked at `grep` and `wc` as `jq` was (1812): `Regex`, held to Rust's `regex` and
PCRE2 on two million random patterns and texts, differed from neither where the two agreed; a line that
is not UTF-8 stopped the three `grep`s at its first bad byte. A line is now read as bytes with
`readLineBytes` and searched with `isMatchBytes`, `findBytes`, `findAllBytes` and `capturesBytes`, where a
byte that is not UTF-8 matches nothing, and bytes look for a run of bytes with `indexOf`. The three
`grep`s go on past such a line and write it as it is; the test of `Regex` against the two is kept in
`interpreter/tests/regex-suite/differ`.

Slice 174 made the search in any case of `Regex` faster, nothing it matches changed: a folded inner text
is looked for by its two rarest bytes sixteen places at a time (`rr` of `error`, where `er` had stopped the
search about once a line), with a last block that overlaps the one before it; a text that starts every
match takes the DFAs from their first state straight to where it is next, as `prefix` does; and one byte
alone is no longer chosen as the inner text before a longer one. `grep -c -i error` takes 0.042 s, from 0.065 s, ahead of Zig's PCRE2 (0.047 s) and Rust (0.063 s);
`findAll` of `(?i)error [a-z]+` takes 0.039 s, from 0.226 s (Rust 0.025 s), and of `x+error` 0.007 s, from
0.171 s (Rust 0.014 s).

Slice 175 (1844-1853) is the trial of a store of keys and values with a log written before each change,
`trials/kv`, in SG, Rust and Zig, held to a model written in Python and killed in the middle of its sets. It
asked two things of the language. A writer is put on the disk with `syncData` (`fdatasync`, `F_FULLFSYNC` on
macOS) and `sync`, cut to a length with `setLength`, and a folder's names synced with `Directory.sync`; a
sync that failed stays the writer's error. And a `List<T>` is a key when `T` is, looked up by a slice of
what it holds, so a part of the buffer a line lies in finds its key without a copy. The trial found the hash tables of
compiled code slow where a map is large: a slot now keeps 32 bits of its key's hash, so a search compares only
keys whose hash agrees and growing hashes nothing again; ten million keys are compacted in 4.3 s, ahead of
Rust's 5.4 s, and the table benchmark takes the time of C. On Windows the trial found compiled `File.replace` refused
where its target was open, as the log is when it is compacted; it now renames over it with POSIX semantics, as
Rust and the interpreter do.

Slice 176 (1854-1860) is the trial of a pool of workers, `trials/hashsum`: the SHA-256 of each file it is
given, worked out by as many workers as there are processors and written in the order given, byte for byte as
GNU's `sha256sum` writes it, in SG, Rust and Zig, held to GNU itself. The language gained
`Task.processorCount()`, counted as Rust's `available_parallelism` counts (a cgroup's quota and the affinity
on Linux, the affinity on Windows too). The trial found a trap: a channel no sender holds has ended, so
workers given their receivers before the sender was made stopped at once, and one of sixteen did the work;
using a channel before its first `sender()` is now an error of the compiler. It found too that a `readSome` of
a file copied every block through the reader's own: a block as large as the reader's now reads straight into
the caller's, and sixteen workers hold 3.3 MB, the least of the three. The pools scale alike, ten times from
one worker to sixteen; what is left is SHA-256 on one processor, 1.14 times Zig.

Slice 177 (1861-1871) is the file server of the server lane, `trials/server/files`: GET and HEAD of the files
under a folder, with ranges, `If-Modified-Since` and folders, in SG, Rust, Zig and C, with nginx measured
beside them, each held to one model by `check.py` at every edge and to the load's check of every byte. The
language gained an answer of `std/http` begun with its length (`beginAsync(status, type, length)`), the dates
of HTTP (`DateTime.toHttpDate`, `parseHttpDate`) and percent-encoding (`Percent`). Asked whether an async
function may call `File.info`, the rule that nothing holds the thread in async code lost its exception for the
file system: the calls of `File` and `Directory` that ask the disk have `Async` versions on the threads of input
and output, and without `Async` they are an error there. The checker now also follows a static function
written `Type.f(...)` to what it holds, which it had missed. On Linux the state of a file, its opening and a read
are first asked of the kernel with the promise not to wait (`openat2` with `RESOLVE_CACHED`, `preadv2` with
`RWF_NOWAIT`) and handed to a thread only when it would (1872): handed over every time, SG answered 60,400
requests of 1 KB a second; asked first, 395,000, against C's 598,000, Zig's 486,000 and nginx's 521,000. Files of
1 MB and a file of 1 GB go at C's speed; what is left, a processor 1.5 to 1.6 times C's for each answer and a range
read through the reader's block, is in [Slower than C](../../benchmarks/slower-than-c.md) ([the
tables](../../benchmarks/server.md#files)).

Slice 178 (1873) measures what each request costs a server. For a file of 1 KB the file server made twice C's
calls of the system: `File.infoAsync` and then `File.openTextAsync` each walked the path through a descriptor
of its own before the file was opened, so that no FIFO would be. `File.openRegular` opens only a regular file,
refusing anything else before it is opened (`IoError.NotAFile`), and `reader.info()` asks the open file:
opened first, a file walks its path twice where it walked it three times. Files of 1 KB get 452,000 answers a second where C gets 637,000 (0.71 times, from 0.66), and with 1,000 connections 0.63 times (from 0.52); a 304, which opens the file now in all four as nginx does, cost both a seventh.
After it, without a choice, two costs of SG's own code: `indexOf` of a byte asks `memchr`, and a wait for a
socket takes its token's lock rather than the clock's, one for the whole program, twice an answer. The
HTTP server's `/ping` gets 1.35 million answers a second where it got 1.22 million (C 1.40 million), 404s
955,000 where 914,000 (C 1.18 million).

Slice 179 (1874-1881) is the trial of a GIF tool, `giftool`, the step towards the showcase: a GIF read, cropped,
flipped, turned, drawn whole or cut to what changed, and written again, with LZW by hand in SG, Rust and Zig, and
`--info` byte for byte as `gifsicle -I`; held to a model in Python, itself held to gifsicle, pixel for pixel.
The three are within 4% where the work is LZW and the pixels; where colors are looked up in a map SG takes 14% to
24% more than Rust, its `HashMap` lookup being 2.5 times Rust's ([the tables](../../benchmarks/programs.md#giftool)).

Slice 180 (1882) is what the GIF tool found: a lookup in a `HashMap` took 2.5 times Rust's. The slots are found
as Rust's hashbrown finds them, eight looked at in one read, and a key of four bytes is hashed in one block: a
hundred million lookups take 0.48 s where they took 0.97 (Rust 0.39), a log of 1 GB is read back into `kv` 6%
faster in 9% less memory. From this slice on a change of the language is measured against what SG was, and a
program against the C program it mirrors, not written again in Rust and Zig.

Slice 181 (1883-1894) is the last trial of the order of 1418: an interpreter of Lox written after clox, the C one of
*Crafting Interpreters*, and held to it byte for byte, on the book's 246 tests and on 5,000 programs made from a
seed, as it is, with its collector at every allocation and interpreted. Its objects, which refer to each other in
cycles, are the items of one list and a value holds a handle; a value is 64 bits of NaN boxing, as clox's. It found
three gaps, each built in the slice: the bits of a `double` (`toBits`, `fromBits`, 1891), `%e` and `%g` in
`$"..."` (1892), and a hash of a key of a fixed size as hashbrown's foldhash in place of SipHash (1893), with which
the lookups of fields and methods take half the time (a hundred million lookups in a `HashMap<uint, nint>` 0.16 s
from 0.49, Rust's std 0.39). What is left of the gap to clox is in [the tables](../../benchmarks/programs.md#lox).

Then the showcase (1895-1900): gifsicle written in SG, file by file, in [a repository of its
own](https://github.com/sg-language/sg-gifsicle) under gifsicle's license; its core gives what gifsicle 1.99 gives.
Slice 182 (1901) is the first gap it found: `isTerminal()` of every reader and writer, so that a tool can refuse to
write bytes to a terminal, as gifsicle does. The port was finished the same day (resizing, colors, `--lossy`,
`--transform-colormap`; the same bytes as gifsicle in 54,356 runs) and measured against gifsicle: 1.03 to 1.19 times
its time on large frames, 1.24 to 1.33 on animations compressed again and again, where the LZW encoder and a table
the port must fill count most ([the tables](../../benchmarks/programs.md#gifsicle)). `-j` came last: the frames
of an unoptimized GIF resized on several threads, each frame moved with its local colormap through a channel to
the thread that owns it, with no lock where gifsicle has two and an atomic counter; 3.5 times as fast with eight
threads, as gifsicle, and the same bytes in 58,767 runs.

Slice 183 (1910-1916) gives the language `c ? a : b`, as C# has it: `if` stays a statement, the arms take the
names and the narrowing an `if` would give them, and compiled code writes the `if` it is.

Slice 184 (1918-1920) writes a type alias `alias Scores = HashMap<string, int>`, as D does, in place of C#'s
`using`. `alias` is a word only where an alias starts; `using X = T` is an error whose hint is the new line.

Slice 185 (1921-1926) counts an index from the end, as C# does: `xs[^1]` is the last item, `xs[1..^1]` all but
the first and the last. What is indexed is computed once, a panic names `^n` as it was written, and the 22 places
of the repository that wrote `xs[xs.length() - 1]` write `xs[^1]`.

Slice 186 (1927-1934, 1940, 1942) built `sg build --static`, a program with musl linked in, measured it and set it
aside: musl's `malloc` made a program that allocates much 1.5 to 10 times slower, 45 times on four threads, and the
HTTP server a quarter slower; the work is on a branch of its own. Of it, 1932 is built: with musl or a glibc
before 2.34 a started program gets no descriptor but 0, 1 and 2.

Slice 187 (1935-1941) gives every build flags of C after `--`, after sg's own: most quietly, those that change
fractional results, take a guard away or touch SG's runtime with a warning on every build, and those sg owns or
that change the layout of C refused. No flag turns off a check of SG.

Slice 188 (1943-1949) makes a compiled program debuggable on the lines of its own files: a debug build carries
`-g` on the three systems, and the C names before each statement the line of SG it stands for, with the file's
absolute path, so gdb, lldb and the debugger of Windows stop on lines of `.sg` files. Tested with lldb and gdb.

Slice 189 (1950-1959) carries names of the system that are not text without a loss: a word of the command
line, a variable of the environment or a name in a folder comes as a `string`, each byte that is not UTF-8 a
character from U+10FF80, which goes back to that byte when the name is given to the system; on Windows a half
of a pair alone does the same through WTF-8. `Path.systemBytes` and `Path.fromSystemBytes` give the bytes and
take them; `VariableError` keeps `Missing` alone.

Slice 190 (1960-1972) adds sockets of the machine, `UnixListener` and `UnixStream`, received from and sent on as
a TCP connection is, on Windows too, with the listener's file taken away where it ends; `closeSending` on both
kinds of connection; `setNoDelay` and `setKeepAlive` on a `TcpStream`; `[::]` taking v4 too on every system, a v4
peer given as v4; and `writePieces`, several pieces written to a file with one `writev`.

Slice 191 (1973-1986) adds links (`File.createLink`, `createHardLink`, `readLink`, `linkInfo`), the permissions
of a file (`info.permissions`, `File.setPermissions`) with numbers written in octal (`0o755`), the lock of a file
on every reader and writer (`lock`, `lockShared`, `tryLock`, `tryLockShared`, `unlock`, and `lockAsync`, which
waits on the clock so that a cancel ends it), and a file put in memory to be read, `try unsafe
File.mapRead(path)`, a `MappedFile`. Each has an async form; `lock` is a word that is the name of a method after a
dot.

Slice 192 (1987-2001) adds `select`, which waits on several channels at once and runs the arm of one that can go
on, a random one of those ready: `jobs.receive() as job => ...`, `results.send(r) => ...`, and `ended`, which runs
once every channel has ended, since an arm whose channel has ended is never chosen. It gives a value as a `match`
does; a token adds `cancelled`; async code writes `await select`. A variable sent keeps its value in the arms that
do not send it.

Slice 193 (2002-2010) gives compiled code the interpreter's panic when every task waits and nothing is left that
could end a wait (399), at the same place. It counts the threads of the program that are awake and the waits for
something outside the tasks (a delay, a socket, another program, a signal, work on a thread of input and output),
as Go's `checkdead` does; a thread takes itself off only when it goes to sleep, so a task that goes on without a
wait pays nothing.

Slice 194 (2011-2015) lets two `ref` windows of one list, array or window go together when they share no item,
Rust's `split_at_mut` written as two ranges: `var left = ref xs[..k]` beside `var right = ref xs[k..]`, or
`merge(ref xs[..mid], ref xs[mid..])`. An item is a window of one (`swap(ref xs[i], ref xs[j])`) and a field of an
item counts as the item. That they share none is checked when the second is taken, a panic if they do; ends
written as numbers are told apart when the program is compiled, and for `..k` beside `k..` the compiler of C
leaves the check out.

Slice 195 closes four places where the checker took a program that broke the rules of borrowing, found by the
generator of slice 194: a value that borrows written into an item of a list, an item lent from a list whose items
carry a borrow, and a variable declared with a borrow lent to a call beside its place, also as windows.

Slice 196 (2016-2029, with the plan of 197 and 198) sends the streams of a program where a shell sends them:
`outputTo`, `appendOutputTo`, `inputFrom`, `errorTo`, `appendErrorTo`, `discardOutput`, `discardError` and
`errorToOutput` (`2>&1`). `Pipeline` joins programs by pipes of the system, as fast as C's `posix_spawn` and pipes
and faster than `sh` for small ones, and fails as `set -o pipefail` says but not for `yes | head`. `tryWait` looks
without waiting, `detach` lets a program go on and has the runtime take it away once it ends, and
`Process.currentId`, `parentId`, `signalId` and `killId` name programs by their numbers. `xs[^1]` in an async
function compiles now.

Slice 197 (2023-2026, 2030-2041) gives a shell's job control. `Command.newGroup()`, `newSession()` and
`foreground()`, and `Pipeline.newGroup()` and `foreground()`, start programs in a group or a session of their
own, the group put in front at the terminal before its first program runs (by `fork` and `exec` on Linux and
macOS for that one way). `process.signalGroup`, `killGroup` and `groupId` reach the group, and a `Process` of a
group that is not waited for stops the whole group. `waitChange`, `tryWaitChange` and `waitChangeAsync` give a
`ProcessChange`: paused, gone on, or ended. `Terminal.giveTo` and `takeBack` move the terminal between a job and
this program, `IoError.NotATerminal` says there is none, and `Signal` has `TerminalStop`, `Continue`,
`TerminalInput`, `TerminalOutput`, `Child` and `Alarm`, with `Signals.stopSelf()`.

Slice 198 (2042-2053) gives a program a terminal of its own and this program a raw one. `Command.terminal(rows,
columns)` starts a program at a pseudo terminal made for it (ConPTY on Windows), in a session of its own whose
terminal it is; `process.takeTerminalReader()` reads what it shows, `takeTerminalWriter()` types its keys, and
`resizeTerminal` gives it another size. `Terminal.rawMode()` makes the input of this program raw and gives a
`RawMode` that puts it back, as the language does at the end, at a panic and at a signal that ends the program;
`Terminal.size()` gives the rows and the columns. A terminal carries as much through SG as through C. After the
slice (2054) Linux starts such a program with `posix_spawn`, as it starts any other: 21% faster than with `fork`,
1.06 times C started the same way. In the interpreter an async read or write of such a terminal, or of a pipe
of another program, no longer holds the other tasks while it waits ([issue
10](https://github.com/sg-language/sg-lang/issues/10)), and `Stdout` and `Stderr` written into a pipe no one reads end
the program as `print` and `printError` do, every time (2055, [issue 7](https://github.com/sg-language/sg-lang/issues/7)).

Slice 199 (2056-2065) watches folders. `Directory.watch(path)` and `Directory.watchAll(path)` give a
`DirectoryWatcher` whose `next` and `nextAsync` give each change after the call: `Created`, `Deleted`, `Changed` or
`Lost`, the same on Linux (inotify), macOS (FSEvents) and Windows (`ReadDirectoryChangesExW`): a rename is two
changes, a folder is never changed, what comes into the tree is told whole, at most 16,384 changes wait. On Linux
it is as quick as `inotifywait` and keeps less; on macOS its delay is FSEvents' as `fswatch`'s is, and the names it
keeps, which take the place of FSEvents' flags that hold what happened seconds before, cost about 6.5 MB at 100,000
names.

Slice 200 (2066-2077) keeps paths from outside inside a folder, and reads and writes one file through one opening.
`Directory.openRoot(path)` gives a `DirectoryRoot`, the folder held by its handle: what it opens, lists, makes and
removes lies inside it, a link followed only while it stays inside, and a path that leads out, by `..`, from the
root of the system or through a link, is the new `IoError.OutsideRoot`. Linux asks the kernel to keep the path under
the folder (`openat2`), macOS and Windows walk it part by part, and a path longer than the system's limit works.
`File.openUpdate(path)` opens a file that is there to be read and written, `writer.openReader()` gives a reader of
the same open file with a place of its own, and `position()` says where a stream stands. `File.openTemp()` gives a
file with no name that is gone when it is closed, also when its program is ended. Tests swap the names a program
asks for between what is inside and links that lead out during a hundred thousand calls, send a gigabyte through a
file with no name, and compare a file written and read at random places with what C's `"r+"` leaves.

Slice 201 (2266-2286) takes JSON, regular expressions, compression with zip archives, and HTTP out of `std`: they
are the official packages `sg-lang.org/json`, `regex`, `compression` and `http`, kept in
[`packages/`](../../packages/README.md) until the preview, which a program takes with a `require` line and `use`
like any other package. A type of one named without it is told the line that brings it. They lost what only
`std` had: `char.foldCase()`, `UnicodeCategory.hides` and `escape`, and `Path.staysInside` became public for
them; JSON goes on with its own list past 256 levels; `Regex` checks the index of its DFA, 3 to 6 per cent of a
search that reads every byte; nothing runs when a program is compiled any more, so a wrong pattern of `Regex.of`
and a wrong level of compression are panics. A panic inside any package is shown where the program called it,
as one inside `std` is. JSON, compression and HTTP take the time they took. A compiled program on macOS loads
CoreServices only when it first watches a folder, which took a millisecond from every start of one that could.

In the two-hundred-and-second slice (choices 2287-2296) hex, Base64 and percent, the command line and the normal
forms of Unicode left `std` too, as the official packages `encoding`, `commandline` and `unicode`; the log stays,
since the compiler builds the text of a line of a level that is off only when it is on. The normal forms were
the compiler's own, in Rust for the interpreter and in C for compiled code; they are SG now, with tables made by
`tools/unicode_tables.py`, and `Unicode.normalize(read text, form)` takes the place of `text.normalize(form)`.
`compression` is the first package to use another (`unicode`, for the names of a zip archive). Measured against
the code it replaced and Rust's ICU4X, a text goes into NFC and is checked as faster than ICU4X, and into NFD in
1.08 times its time (the compiler does not put a small function in the place of its call; [slower than
C](../../benchmarks/slower-than-c.md)); run by the interpreter, the forms take far longer than the Rust they
replace, the price of writing them once. On the way, `text.write(c)` of a character past ASCII writes it
straight into the text, where it went through a copy.

In the two-hundred-and-third slice (choices 2297-2299) a small function, of at most four statements and no loop,
is written `static inline` in the C, which clang at `-O2` otherwise often keeps apart. Measured with the compiler
before and after on eleven trials, nothing is slower beyond the noise; NFD takes 1.03 times ICU4X's time where it
took 1.08, and NFC and the check gain as much. Eight statements were tried first and made one case of Lox 1.08
times slower. The C compiler takes up to 3.5 per cent longer, and sg-gifsicle grows by 32 KB. The package
`unicode` keeps decoding a character in place: the same decoding as a function, put in place, still took a tenth
more.

In the two-hundred-and-fourth slice (choices 2300-2301) compiled code writes only the functions and methods reached
from `main`, the `export` functions, the tests and the hooks the runtime calls. The C of a program that compresses a
file falls from 2.3 MB to 0.9 MB, sg-gifsicle's from 4.0 MB to 3.4 MB; the programs are the same, since clang dropped
those functions before, but a program that has no task is no longer built for several threads because a package it
uses has an async function.

In the two-hundred-and-fifth slice (choices 2302-2306) the rules of ownership are said with fewer words: the page opens
with four core rules and what follows from them, twelve rows that recorded how the rules are compiled and run moved to
[ownership, as built](ownership-as-built.md), a `weak` value has one rule, and the form `(ref T)?`, never built, is gone.
Three things are written one way: a method that borrows `this` returns from `this` without writing `from this`; one more
owner of a `shared` value is `share x`, `x.clone()` on one being an error that says so; and a file is opened with
`File.open` and `File.create`, which read and write bytes as well as text, where `openText` and `createText` said
otherwise (and `File.createTempPath` gives the path that `createTemp` gave). The old names are errors whose hint is the
new one. The job control and the pseudo terminals got a page of their own on the site.

## Next

Before the preview comes what it needs ([What the preview needs](../../design/decisions/2026-11-30.md#preview-needs),
2429-2437): a borrow no longer leaves an arm of `?:` or `match` whose values have ended (2429), and a list, an array
and a slice are sorted and searched in the order of a named function, `sortBy`, `binarySearchBy`, `lowerBoundBy` and
`upperBoundBy` (2430, 2438-2442), and a call that takes a path puts it in its `IoError`, `nope.txt: not found`
(2431, 2443-2451). `sg fmt` lays out the files as an `sg.format` says, from the command line, in CI and in the
editor (2432, 2452-2469), and tells of each name written against the naming rule, now written, with the name it
would be; `--check` fails for it and the editor warns (2470-2475). The parser's unreachable arm and the notes of the renames of 29 November are gone (2435).
A check tells the first mistake of every function, method and test at once, in the editor and on the command line,
where it stopped at the first of the program (2477, 2478): the first step of the language server of 2433.
A tree-sitter grammar of SG stands in `editors/tree-sitter-sg`, for the editors that colour by one, held to the compiler by every `.sg` file it parses and by every word that is also a name (2498-2500), and the extension for Zed in `editors/zed` loads it and starts `sg lsp` (proposed 2503-2510); it is installed from its folder, and what it shows in a window is still to be looked at.
The second is what its requests stand on: places as an editor counts them, a picture of each check, a worker that
checks before it answers, and every module of a program's folder read (2481, 2486). The third is the type
under the cursor, going to where a name is declared and to where the type of a value is, from an index of what
the checker notes as it reads (2484). The fourth is the outline of a file, the `//` lines above a declaration
shown over it (2476), the files of the language's own module written read only into the cache to go into (2479),
the row of the library shown over a member of a type of the language (2480), and a file of a package opened alone
checked with its package (2511). A file of the sources of the language's own module opened in the editor is
checked with the whole module (2512). The fifth is every place a name is used, and renaming a name everywhere the
program writes it, given only when the program checked again with the edits finds nothing wrong and every name
means what it meant (2482); a name against the naming rule is renamed by a quick fix, alone or with every such
name of the file or the program (2485). The sixth reads a file to its end whatever is wrong in its syntax: a line
that went wrong is passed over with the lines written further right than it, a bracket or a body not closed is
closed by the line under it, and the first mistake of each declaration and method is told; the editor checks what
could be read for the outline and the names (2516-2520). The seventh, on 1 December, checks a program whose
declarations are wrong again without the part each mistake is in, for what the editor shows of the names, while
the first mistake alone is still told (2523, 2524); offers the nearest name to one that is not known as a guess,
a quick fix that is not preferred (2525); and makes the hints of the lexer and the parser whose code and place are
certain into fixes, held by a test that makes each and checks again (2526), then the hints of the checker that the
tests meet most, a second batch, and those whose code goes in the definition of a type or the signature of a
function, a third. On the way, a line of many brackets
after the first mistake of a file no longer takes the lexer a time that grows with its square. The eighth offers
what may be written at the cursor, from the text checked again with a made-up name there (2527-2536), and the
parameters of the call the cursor is in (2532). Then the rows of the library they show grew from 300 to 465: a
call the language does for a type is shown as the type written, the math of the numbers and the async calls of
the files are tables, and a new page holds what the language makes for every struct and enum, `Result`, and
`print` and the other functions of the language (2537-2540, 2543-2545); then to 537, with a page of the network,
one of `Memory` and C, and `OperatingSystem` on the page of programs (2541, 2542). The ninth colours the names
by what they mean, from the index (2546), and folds a file by its tokens, also one with a mistake (2549); then
shows the type of a `var` right after the word, of every one whose type a program may write, which all 5,288 of
the repository write in place of `var` and still check (2547), and finds the declarations of every program
checked by their letters in order (2550); and goes to the declaration of a name as to its definition, which in
SG is one place (2522). The tenth runs the program and each of its tests from a lens above it, `sg test --only`
running the tests of one name, and counts the places of each declaration above it (2552-2557, 2562, 2563); then it shows the calls into a
function and out of it, and goes from an interface of the language to the types that say it (2558-2560).
In both editors a breakpoint is set on a line of SG and a configuration written by hand builds the program and
stops it there in CodeLLDB or lldb-dap, which the extension for VS Code is now tested with, in a real VS Code
(2571-2573). A line of SG is stopped on once in lldb, also where its C computes a value in a block of its own (2575).
A program and one test are then debugged with no configuration written: a lens "Debug" beside "Run" in VS Code,
whose type of debugging `sg` runs `sg build` and starts the debugger with the formatters found, and the run buttons
of Zed through a locator; `sg build --test --only "name"` builds one test for a debugger, and nothing of an editor
goes into `sg` (2578-2584).
The runtime's C, which a compiled program carries, now lives in files of its own (`src/runtime/`), and the C
written for every program is the same, byte for byte (2589-2593).
What a program carries of it is named in one sentence, told in the book with the sizes of small programs, and
held by a test: `print("hello")` carries the core alone and is at most 24 KB larger than the same in C (2585-2588).
The mended documents follow; `embed`, `Memory.offsetOf` and `(a..b).reversed()` stay (2436 withdrawn).
A function of a thousand lines of `print` is compiled in 1.9 s for release and 1.0 s for debug, from 14.4 s and
6.4 s: past 256 pieces of `print` it calls them apart, and Clang makes a debug build without GlobalISel (2594-2597).
The Rust of the compiler, the checker, the interpreter and the tools is 388 lines shorter, with nothing it does
changed: the C, the errors and the layout of every program in the repository are the same byte for byte (2600).
A static function called as `Type.func(...)` in a `lock` block is checked as one called as `Type(...)`, so one that
takes a lock or waits is refused there; before, a compiled program could wait for ever on its own lock (2598).
`sg fmt --settings-used` reads an `sg.format` once, with its limit, and shows the defaults for one not taken (2599).
A copy of a field or an item that carries a borrow carries what its owner borrowed, a field or an item that holds a
`read` borrow makes its owner borrow what it is pointed at, `swap` of two such items exchanges the borrows, also in
compiled code, and a `ref` chosen by `?:` or `match` lends each place it may be (2601).
The `http` package reads the line of a chunk only from the bytes that have come, waits for a line end split between
its `\r` and its `\n`, refuses a chunk size past what the body may still take before adding it up (413), and counts
`headTimeout` once from the first byte of a head; `DateTime.parseHttpDate` compares names as bytes (2603).
`HttpOptions.bodyTimeout`, 60 s by default, bounds the whole of a body, counted once from when it is first read, as
`headTimeout` bounds a head: a body sent a byte at a time had only the limit on each read (2617).
A head whose lines end in `\r\n` and in a line feed alone, mixed, and a line of chunks that does not end in `\r\n` are
refused with 400; a head of line feeds alone is still taken (2618).
A panic in a task of a `TaskGroup`, or in a task it started, ends that task alone: it is told at once, the task's
frames unwind and drop what they hold (`dispose` runs), the tasks it left are cut and waited for, whoever waits
for it panics in turn, and the program ends with 1 when `main` ends; a test fails. A `lock` block, a static being
found, a stack or a memory that ran out and a second panic still end the process. Only a program with a group is
compiled with `-fexceptions`; Windows on Arm ends the process, in the interpreter too (2619, 2621 to 2634).
The language's own module names only what it declares, whatever the program and its packages name: neither a package
nor a folder of modules can have a name it keeps, what its calls of the compiler are written with (`System`,
`Clock`, `Entropy`) or a name it declares at the top that starts with a capital (`LogFrom`), listed by `build.rs`
from its sources; a name in small letters (`digits`) is still a folder's (2604, 2636).
`sg build` writes nothing through a link: a link at the name of the program, of a library's header, of `x.dSYM`
(or in it) or `x.pdb` is refused before anything is compiled, the header and the DLLs copied beside a program go
into a new file put in place, and a name that is not plain is shown with `_` in the header's comment and quoted in
the link command printed (2605).
A `lock` block, an async function and the value of a static are held to their rules through the calls the language
makes without one written: `==` calls `equals`, `<` and `sort` `compare`, `print` and a text `format`, and a value
that ends there `dispose`, of the value and of every value in its fields; a function of the language given a value
is taken to call any of them. One walk (`src/unwritten.rs`) finds them for the rule of locks and waits and for what
a static reads (2602). A static that compares structs is found where it is first used, so their own `equals` runs
with the program and not while it is built, which stopped the compiler when that `equals` read a static (2637).
The files of a project are read as given by anyone, by one reader (`src/reading.rs`): `sg.project`, `sg.lock`,
`sg.format` and the files of SG only when each is a file of the disk, never a pipe, a device or the input of `sg`;
`sg.lock` at most 1 MB, a file of SG 16 MB; a file found in a folder of the program or of a package, and `sg.project`
and `sg.lock`, only when it lies in that folder, also where a link leads; a folder of modules a link leads out of is
passed over. A `local` folder is a path with `/`, never one of another machine or a device (`\\host\share`). `embed`
takes at most 64 MB in all, a file named again read once. `sg fmt` reads files of the disk only and an `sg.format`
gives at most 100 warnings and one more; the server, one warning for an `sg.format` past 64 KB (2606, 2639 to 2642).
On Windows a file under a `DirectoryRoot` that is a point marking a file kept by a service (OneDrive, a socket),
which the system opens by following, is taken only when the file opened is the one the walk found, by its volume and
its number; a name changed to a link in between is walked again (2643).
What is done once for each line, static, arm or mistake costs the same for the last as for the first (2607): a run of
empty lines and comments is looked through once; the statics a const could have are found by one interpreter; the
arms of a `match` on numbers are looked up in the ranges the arms above take; where the lines of a file start is
found once. At most 1,000 mistakes are told by `sg`, and in the language server 1,000 in a file and 10,000 in a
check, then how many more; the server finds the parts that fold and the layout on a thread of their own.
In the runtime's C of compiled programs (2610): `makeUnique` asks whether its value has one owner and nothing looking
at it in one step, so a task that becomes an owner from a `weak` look meanwhile is counted; a call of the system is
given at most 0x7ffff000 bytes and the rest after, where macOS refused a buffer of 2 GiB; a width counts the
characters of a text longer than 2 GiB in 64 bits; a receive of a datagram into a buffer with no room is
`MessageTooLong` on macOS too; and a program started with `fork` beside tasks that open sockets gets only its streams.
On macOS a program started by the interpreter costs the same whatever the limit of open files is (2644): the child
asks the system what is open and marks those, where it marked every number up to the limit, a tenth of a second for
each program under a limit of a million.
What an editor is offered, and the parameters of a call, cost the same whatever else the folder of the file holds
(2645): the check behind them tells no hints, which read every other file of the folder, and a name with a dot is
asked for as a folder before the folder above it is listed.
A program the checker takes and the back end gives no C for is written in the list `NOT_COMPILED` of
`tests/golden.rs`, or the test of compiled programs fails (2646): three programs that call
`Directory.createAllAsync`, which was not compiled, had been run by the interpreter alone. It is compiled now, and so
are `<`, `<=`, `>` and `>=` on two `shared` values.
`Directory.watchAll` finds the folders under the watched one each by its name in the folder that holds it, on Linux
and macOS (2647): it named them by their paths, so a folder that became a link while it was read was read through
the link, names outside the watched folder were told, and on Linux the folders outside were watched. A scan keeps
at most 32 folders open; Linux watches the folder that is open, through `/proc/self/fd`, and a tree deeper than a
path is watched to the bottom; a folder that cannot be opened or watched is a `Lost` of it.
Fetching packages is bounded (2648): git lists the folders of a tag with its files, so a tag of folders with
nothing in them is stopped at 20,000 as one of files is, where git walked it for ever; every git has a limit of
time, 30 minutes for a run of `sg`, and ends with the `sg` that started it; a run takes at most 1 GB from git and
keeps at most 1 GB of packages, a resolution reads at most 1,000 versions, and what was fetched before a limit is
kept for the next run. On Linux and macOS the cache is made for the user alone and is not read when others can
write in it. `con .sg` in a package and `nul` or `ada.` in an address are refused.
What `sg` and the run time write of a text from outside is plain (2649): the line of a file under a mistake, the
name of the file, the message of a panic, the error `main` ends with and the path in the text of an `IoError` have
every character that is not seen, or that drives the terminal, by its code (`\u{1b}`), compiled and interpreted;
they were written as they came. A line of a message after its first is written four spaces in, so a text in the
message of a panic is no place, no second `panic:` and no line of `Log`. The sides of an `assert` that failed
are written the same by both back ends, where compiled code wrote the bytes of a text as they were. The scripts
of the debuggers read at most 512 bytes of the name of a test.
A text and a character inside a value that is printed are written by one rule in both back ends (2650): in
quotes, with what is not seen by its code; compiled code let C1 and the marks of direction through, and the
interpreter took what to escape from Rust's tables. A list of a thousand texts is printed in 0.15 to 0.66 s
where it took 0.39 to 0.95 (two thousand times, compiled for release on macOS).
The name of a test has no character that is not seen (2651): a character of no width, a mark of direction or a
filler is refused as a control character was, with the name without it as the hint, so two names that read the
same in the report are one name. The characters a package's file names and `sg.project` may not hold are that
same list (2652), with the spaces other than the space and the selectors of a character's look; thirty-three
characters of format the older list lacked are refused there now.
A source file has no character that turns the direction of the text as itself (2653): the nine embeddings,
overrides and isolates are a compile error in a comment, a text, a character and a raw text, where a file with
one was taken with no word said; a text has one by its code, and the mistake carries the edit.
What a program writes shortly costs what is written (2654, 2655): what is asked of a struct of two structs of
two structs is answered once for each type, where it was found again for every field and 60 structs were never
checked; a static known when the program is compiled lies in the program when its type takes at most 64 MB, as
a const, and is found at its first use above; a const or a static given an array of one value is that value
and how many, and an array of zeros is written into neither the C nor the file of the program (sixteen million
zeros took 5 GB to check and are built in 0.09 s); and an empty text repeated is the empty text at once in the
interpreter, as in compiled code.
A value takes at most 2^60 - 1 bytes (2656), what Clang takes for a struct of C, where 2^61 - 1 let through
types the C compiler refused; a key is counted beside its value in a map, the lock and the counts with a value
that is `shared` or `locked`, and what a pointer points at is measured.
The lock of a `static locked` array of zeros of a page or more is set up where the static is first used (2657),
so its zeros are not in the file of the program: sixteen million `long` behind a lock made a program of 135 MB
and make one of 80 KB; a locked static found later sets its lock up as it is found.
The items of a list, an array and a slice lie behind one type in the interpreter (`Items`, 2658-2662), and
those that are numbers, truths or characters are kept as their bytes: sixteen million bytes made by `repeat`,
as an array or read from a file take 21 MB where they took 1.4 GB at the most (2.2 GB before the first step),
a static of sixteen million `int` 69 MB where it took 1.6 GB, and every program measured runs as fast or
faster. What needs the cells asks for them by name; an item lent to change makes its list cells. Every
program of the tests runs both ways, with bytes and with cells alone (`SG_ITEMS=cells`).
Two promises say what is built (2663, 2664): a `DirectoryRoot` keeps paths and symbolic links inside its
folder, and a hard link of a file outside is that file, so the root keeps out a name from outside, not someone
who can write into the folder; a C file of the program is trusted as any C that is built is, since an
`#include` or an `.incbin` takes any file the builder may read, and a package brings none.
A pull request into `main` ran the tests of Linux and Windows, a merge not waiting for them (2665-2671), and
since 2672 runs none, a push to `main` alone doing; a change of only the programs of Rust of the trials or of
an image runs no test, and Dependabot gathers its updates (2673, 2674):
a run on `main` that has started goes to its end, and a push is compared with the last run that passed, so what a run stopped while it waited left is tested by the next; vcpkg is fetched at its pinned commit, CodeQL reads the repository, and the
images of the tests, the fuzzing and the server lane are named by digest and run as a user of their own.
The names of an `is` on what a call gives, owned and holding no borrow, borrow that value alone, as those of a
`match` do: after `conn.receive(ref buffer[..]) is Ok(n)` the buffer is free to be read and changed.
A `try` or an `await` on the right of `&&`, `||` or `??` after a left side that made a value let go after the
statement is compiled (issue 184), the value let go where the interpreter lets it go.
What a program at a terminal made for it wrote is kept until it is read, on macOS too, where it was lost when
the program ended first (issue 185, 2675), and a new terminal refused with a code that is no code of the
system is asked for again (2676). A program the tests run in the interpreter in a process of its own is killed
after three minutes, as a compiled one is, and the test says which.
On a busy macOS a test of the watcher took a mark for the end of the changes made before it, which FSEvents
tells first there (issue 194, 2677); it waits for every name or a `Lost`, and the page says so.
The language server's reading of what an editor sends, `sg.project` and `sg.lock`, and `sg fmt` with its
`sg.format` are fuzzed (2678); the packages compiled under the sanitizers and a night run come next (2679-2682).
`sg fmt` lays out a file without a line end at its end, which it refused as a mistake of its own (2683, the
first finding of the target `fmt`).
The packages `json`, `encoding`, `unicode` and `commandline` are fuzzed compiled, with libFuzzer and the
sanitizers (`fuzz/compiled.sh`, 2679), and `http` through a connection on 127.0.0.1 (2680); `fuzz/night.sh` runs
every target in turn, started by hand (2682).
The interpreter lets go of a value a `match` took with its own list, where Rust's recursive drop overflowed the
stack on one nested eight million deep (2686).
Compiled code adds nothing to the address of a text that holds no memory when it splits, trims or slices it,
which C leaves undefined and the sanitizer of Clang 19 stopped at in the fuzzing of `commandline` (2684).
A folder of a fetch that git stopped is taken away again for up to two seconds, as what git started may still
write in it, where it was now and then left in the cache (2685).
CodeQL reads a push to `main` and the repository once a week, in a workflow of its own, not each pull
request (2687).
A test of a standard error no one reads runs a case that went on again, three times in all, as another test
starting a program may hold for a moment the end it let go (2688).
The interpreter lends C the items of a list kept as their bytes by `pointer()` as a copy of those bytes, where
it made them cells for good: sixteen million bytes lent once took 1,699 MB and take 41 MB, and 64 KB lent ten
thousand times took 9.6 s and takes 0.12 s (2689).
A round of a loop in the interpreter keeps the cell of its name from round to round, two integers go straight
to the arithmetic, and an empty list of what waits for `dispose` is not taken: a round of `total += i & 1` takes
76 ns where it took 129, a `for` in a `for` 4.03 s where it took 6.79, and no program measured is slower (2690).
A test of the servers of the server lane that fails ends its server first, where it left it running (2691).
Compiled code drops a value of a type that holds itself by recursion only 256 calls deep, then from a list on the
heap in the same order, so a value of any depth is dropped on a stack of 1 MB, where forty million levels
overflowed the stack of 1 GB; the jq trial with a group drops ten million levels in 1,074 MB where it took 1,530,
and no program measured is slower. A link whose next link is its first field drops its fields in their order, as
the interpreter does, where `dispose` ran the other way round (2692-2695).

`use std.time` is told as `use std` is, to take the line away, where it was answered as a folder `std/time/` that
is missing; a line that starts with `import` and a name is told that a module is named with `use` and that `std`
needs no line, where `import` was read as the type of a function badly written (2696, 2697).

The order of the operators is written in one table, which no document had: the book's page on values, the syntax
draft and the rule "Order of the operators", held by the test `ok_operator_order`. Nothing of the language
changes.

The pages of packages say where a version comes from and what is trusted: the version in use is the lock's, a tag
moved before a version is first locked is not seen, and a `local` line needs its `require` line, whose version is
not held against the folder. The page of `sg add` shows each with a mirror, run by the site's check. Nothing of
`sg` changes.

`from os import path` and `import "fmt"` are told what `import os` is told (2698). `sg build` no longer shows
the C compiler's warning for a program that compares a value with itself: the C sg writes turns it off, and the
program's own C files keep it (2699). A `local` line alone stays an error (2700). The table of the operators
has a page of the reference, `sg help operators` (2701).

`using System` and `#include <stdio.h>` are told that a module is named with `use` and that `std` needs no
line, where the first was answered as an alias badly written and the second as a character that cannot be read
(2702, 2703); a line of this kind with a `;` at its end is told of the line, not of the `;`.

`distinct UserId = long` makes a number type under a name of its own (2705-2714): it mixes with no other number
without a cast, takes a number written in the program, has the operators of its base between two values of the
one type and none of its methods, is an index and counts a range, and is its base in compiled code, in a
signature of C too. The checker alone keeps it apart: the tree it hands on names the base (`src/erase.rs`), and
the 719 programs of the tests that compiled before are written to the same C, byte for byte. With it a cast to
a type of the program takes a value in parentheses, a fractional number and a type of a module: `(UserId)(a +
b)`, `(Meters)2.5`, `(stock.ItemId)n`.

The hint of a panic of arithmetic on a distinct type, or of a cast out of one, casts to the base, which has
the methods it names (2725): `((byte)level).tryAdd((byte)by)` where it said `tryAdd`, a method a `Level` does
not have. The pass that changes a distinct type into its base notes the places and writes their hints
(`Program::hints`), which the interpreter and compiled code show in the stead of their own. A `public`
function, field or alias that shows a type that is not public inside an array, a slice, a vector, a `Task`, a
`Channel`, a `Sender`, an `atomic` or a `locked` value, a raw pointer or a `CFunc` is refused, as it was inside
a `List` (2726): the check names every form of a type.

`flags enum Access : uint { Read` / `Write }` is an enum whose value is a set of its variants (2715-2724,
2727-2731): each variant is a bit of the unsigned integer the enum names, the next one unless it is written,
and a variant of several bits names flags above it. `|`, `&`, `^` and `~` work on sets and keep to the bits
that are flags; `has`, `isEmpty`, `none()` and `fromValue` are given by the language; a set is written
`Read | Write`, is copied, compared and hashed with nothing written, and is not matched. To the checker it is
an enum with numbers whose every variant has a const; after the checker `Access.Read` is that const cast to
the enum and `has` is arithmetic on the bits, so the back ends gained the three operators, `~`, a cast and how
a set is written. In compiled code a set is its integer. The editors show it, offer what the language gives it
after the dot, and rename a flag where a flag below it is made of it.

A tuple (2741-2742, 2744-2745, 2747-2764): `(int, string)` and `(int quotient, int remainder)`, made with
`(a, b)`, read by place or by name, taken apart with `var (q, r) = e`. To the checker a tuple is a type of its
own whose names follow the type and are compared where one tuple goes into another; the parser turns
`var (q, r) = e` into a hidden variable named by the parentheses and one declaration for each name, so every
later pass sees plain `var` lines. The names are taken away with the distinct types, and the C back end makes a
struct of C for each list of item types before it starts (`tuples.rs`), so drop, copy, `==`, hash, clone and
writing are those of a struct, and only how a tuple is written, `(1, "one")`, is its own. The interpreter keeps a
tuple as a struct with no name. The editors parse a tuple and `pair.0.1`, and offer the items after the dot.

`match` and `is` on a tuple (2746, 2765-2774): `(0, _)`, `(Ok(n), null)`, `pair is (0, name)`. The checker reads
a tuple pattern as the patterns inside a variant's parentheses, item by item, and the search for missing values
takes a tuple as an enum of one variant; the C back end tests and takes apart each item where it is in the struct
made of the tuple, and the interpreter where it is in the struct with no name.

What tuples left (2775-2781): a tuple behind a `T*` is matched as an enum behind one, which took the checker
finding the tuple past the pointer (`tuple_behind`) and the C back end letting a tuple through a box, as its
patterns already looked into boxes. A rename in an editor follows the name of an item: the checker notes each
place a type writes it and each `.name` that reads it, and the index makes the item a field declared where its
type is first written, with every other place that writes the same type pointing at it. The debugger formatters
show a tuple as `(3, 1)`, lldb with its type as SG writes it. `frexp`, the ends of a channel, `splitAt`, and a
tuple at the border of C were not taken.

What flags enums left (2782-2787): `for flag in access` goes over a copy of the set, each flag of one bit in the
order the enum writes them; in compiled code a loop over a static table of those flags, in the interpreter the
same list made when the loop starts. A set a `T*` owns goes on either side of `|`, `&`, `^`, after `~` and on the
right of `|=`, lent as a `read` of the set as `==` already did. `Access.Read` inside its own enum is the const of
the flag, the checker noting `Access` for the editors. `from_bits_truncate`, a set at the border of C, `match`
on a set and its own interfaces were not taken.

What distinct types left (2788-2792): the header of a library writes `typedef int64_t UserId;` and the name in
the signatures, from a copy of the signatures the checker keeps before it writes the bases; `(Cents)-5` has a
fix, `(Cents)(-5)`, when a name or a number follows the `-`; and a `vector` holds a distinct type of a number,
its size that of the base, with `(Cents[4])v` read as a cast when a name follows. A distinct type of anything
but a number, its own methods, units and the integer type of an enum were not taken, and its name in a
debugger waits with the names of the program there.

What completion left (2793): a name is offered in the count of an array named by a const of a block, in the
field of a struct that names a source, after `from`, in a pattern of an `or` after the first, in a `when` and an
arm of a `select` cut before their `=>`, in an item of a value over several lines, in a raw text, in a loop
with a label, a range in brackets and a `match` inside a call; after the dot of a function of an alias, of the
`compare` of an enum, the `clone` of a box and the `fromBytes` of a struct of structs. A `lock`, the head of an
`if` over two lines and a type inside `<>` are read too. Of 110,342 places of the programs of the repository none is
missed, and the test of completion allows none. The pages of the library have rows for `bool.toString`,
`bool.equals` and `TextError.position`, which completion offers from, and the test fails on a member with none. The signature help, which closes a line the same way, misses no call
of its test either (16 before).

Next come the heavy level of the stand and the whole table of the file server, run at night. XML is not in `std` (1551, in place of 1413)
and is left to the community, not an official package (2427). After them come the reference of the language on the site
(1394), the rest of the third stage of the generator of programs, which moves, and the preview (942) with
`sg doc` (1392). The showcase is done; what it left for the language is its LZW encoder, 1.08 to 1.21 times gifsicle's
because clang puts the lossy search inside the encoder's loop: a way for a program to keep a function apart, or
another answer, is to be weighed as a slice ([Slower than C](../../benchmarks/slower-than-c.md)).
