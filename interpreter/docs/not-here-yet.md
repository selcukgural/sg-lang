# Not here yet

- **Of the example of a declaration (2802-2811)**: an example inside a `//` comment, lines of one hidden from the
  reader, one that must fail to compile or is not run (2809, not taken); what an example prints compared with
  what it should (Go's `// Output:`, 2808, not taken); more than one example of a declaration (2804); the pages of
  the library made from its code with their examples, and examples in the language's own module (`sg doc`, with
  the preview, 1392).
- **Of tuples (2741-2781)**: a tuple of places on the left of `=` and `for (k, v) in m` (2749, not taken); a
  function of the library that gives a tuple, `frexp`, the two ends of a channel, `splitAt` (2778-2780, not taken);
  a tuple in a signature of C or in plain data read out of bytes, where a struct with a name is written (2781, not
  taken). In a debugger the type of a tuple keeps the name of its struct of C, `S__attuple0`, but in lldb with
  the formatters loaded; `sg.natvis` shows a tuple as the C has it.
- **Of flags enums (2715-2787)**: a count of the flags of a set (`((uint)access).countOnes()` counts); a set in a
  signature of C, in plain data read out of bytes, in raw memory or in an `atomic` value (its bits go, and come
  back through `fromValue`, 2785, not taken); `match` and `is` on a set, a variant of several bits written by its
  own name, a `flags enum` whose integer type is a distinct type, interfaces of its own (2787, not taken); a set
  from a number with the bits that are no flag dropped by a function of its own, Rust's `from_bits_truncate`
  (2786, not taken: `Access.fromValue(n & (uint)~Access.none()) ?? Access.none()`); the names of the flags in a
  debugger, which shows the number (2792, after the preview).
- **Of distinct types (2705-2792)**: a distinct type of anything but a number type (a text, a `bool`, a
  `char`, a struct: a struct of one field does it); methods of its own, and the methods and members of its
  base (`id.abs()`, `UserId.MaxValue`, `UserId.parse(text)`: written on the base, with a cast); units, so
  that `Meters / Seconds` would be a speed (`Meters * Meters` is `Meters`); a distinct type with type
  parameters; a distinct type as the integer type of an enum with numbers (2791, not taken). The name of the
  type in a field of plain data in the header of a library, which writes the base, and in a debugger, which
  shows the base (2792, after the preview).
- **Of default values of parameters (1620-1628)**: named arguments (`connect("a", retries: 5)`), so a call
  can leave out a parameter that is not last; a default found when the program runs (Kotlin and C++ run
  any expression at each call); a default carried by a `Func` value.
- **Of two windows of one place (2011-2015)**: the check knows a variable declared with its window and given
  no other, and the parts of one call. A window taken from a window (`var inner = ref low[1..]`), a `read`
  variable given another window, a window kept in a struct or a list, and an item that grows through its own
  method beside another item (`rows[i].addAll(read rows[j])`; `var row = ref rows[i]` first is checked) are
  refused beside a window of the same place, as before. The items of a list of lists are counted in the outer
  list (`grid[i][j]` beside `grid[i][k]` is one item, `grid[i]`). Two windows given to two threads at once.
  A window named through a variable that holds the whole place (`ref all[..1]`, with `var all = ref names`)
  beside a window of the place itself is refused, however far apart (195).

- **Of packages (1552, 1555-1583)**: a package in a folder of a repository (Go's `sub/v1.0.0` tags), an
  address that leads to another through `?go-get=1`, versions before a release, branches and commits, a
  mirror on the network and a page of packages (1575, 1577, 1552); `vcpkg` and `pkg-config` for the
  libraries of C (1560). Git cannot limit what it downloads, so a package that is too large is found
  only once its tag is down (1574); what git brings is watched as it comes, and stopped at the 1 GB of a run
  (2648). Nothing takes old packages out of the cache yet. The cache is asked whose it is on Linux and macOS
  only: on Windows what others may do in a folder is not read (2648). An `sg` ended with a signal that cannot
  be caught (`SIGKILL`) leaves its git on Linux and macOS, which ends when it next writes to `sg` or its
  transfer stalls; on Windows it is ended with `sg` however `sg` ends. The repository and the commit each
  official name (`sg-lang.org/NAME`) stands for, carried by `sg` itself or in a signed index: until then no
  official package has its line in the site's `_redirects`, so that what the site leads to does not alone
  decide what an official name fetches (2669). No record of versions is shared between users, as Go's
  checksum database is: `sg.lock` holds a version to the files it had when it was first locked, and a tag moved
  before that is taken as it is (left to the preview with the index, 2314). The version of a `require` line is not held against the folder its `local` line names.

- **Of the output (1543-1547)**: on Windows, the message of an output that cannot be written is C's text of
  the error compiled and Windows' interpreted (1547). The padding inside a struct of
  plain data lent to C is left as C leaves it, whatever the stack held, where the interpreter writes it 0:
  a `memcmp` over it differs between the two (found by `ok_extern_libc`, whose struct has no padding since).
- **Of zip archives (1501-1524)**: encryption (ZipCrypto, AES) and the methods other than stored and deflated
  (bzip2, LZMA, Zstandard); a reader of one entry as a stream (1511); the comments of the archive and of its
  entries; the mode of Unix and links (an entry that is a link reads as a file that holds its target); an
  archive in memory, or one read from a source that cannot seek; adding to an archive that is written; a level
  other than 6; archives on several disks.
- **Of compression (1482-1500)**: what a gzip header holds
  (name, time, comment), given when a program asks for it; flushing in the middle of a stream (zlib's
  `Z_SYNC_FLUSH`), a preset dictionary, zlib's strategies (`Z_RLE`, `Z_HUFFMAN_ONLY`) and its smaller windows
  and memory levels; the `async` versions of a `Compressor` and a `Decompressor`; a `Decompressor` over a
  `TcpStream` or another source than a `StreamReader`, which waits for interfaces or a push of bytes.
- **Of regular expressions (1457-1481)**: matching bytes (`read byte[]`, 1470); the scripts of Unicode in
  `\p` (`\p{Greek}`) and its long names (`\p{Letter}`); POSIX's leftmost-longest match (1473); the groups of every match at once (Go's `FindAllStringSubmatch`), a
  replacement made by a function, and going over the matches without a list. The tests of Rust's `regex`,
  which 1468 named, are not taken: RE2's are, and the comparison with Go's `regexp` was run while the slice
  was written, not kept as a test. `(?i)` with `\p` goes over every code point up to U+1E943 once in a
  program (the table of each category's foldings), which takes 3 ms compiled and a quarter of a second in
  the interpreter.
- **Of fuzzing for differences (1361-1368)**: the generator writes stages 1 and 2, and the borrows of stage 3
  (1593); moves of other values than lists, and tasks with channels, compared in any order (stage 4), are still
  to come. The reducer takes statements and blocks away, not parts of an expression.
- **Of editor support (1369-1376)**: one error at a time where the mistake is in what is declared, since the
  reading of the declarations stops at the first (the bodies tell one each, 2477, and the syntax one for each
  declaration and method, 2519; the editor answers about the names from the program checked without it, 2523,
  but for a mistake found before the check: a file of `embed` or a C file not there, the libraries of an `extern`
  block); inside a body, a declaration or a method only its first mistake; a `lock` or an async function that waits, and a static that needs
  itself, told only once every body is right; what is shown over the `write` of a `Formatter`, a constant of
  the language (`int.MaxValue`) and a field of an error of the language (`TextError.position`); a
  rename while the program has a mistake, and of a name the index does not know of (a loop's label, a borrow
  source that is not a parameter), which the check after the edits refuses. The hints of the lexer and the parser that
  are certain have a fix (2526), and a name not known its nearest as a guess (2525); the checker's most met
  have theirs too, and those whose code goes in another place (the definition, the signature); a hint that is
  an example or names two ways stays a hint. The colours of the names are asked for a whole file only (no
  `delta`, no `range`), the server does not ask the editor to ask again when a check of another file changes
  them, and a type of the language (`int`, `File`) and an interface named after `:` keep the colours of the
  grammar, since the check does not note them as names (2546). The type of a `var` is shown only as text: it
  is not written in with a click, since SG declares a variable with a type without `var`, and the type of a
  `for` variable cannot be written; nothing says where a type shown is declared (2547). `workspace/symbol`
  finds only what the checks of the open files read: a file of the language's own module that no program reads,
  and a program no file of which is open, are not looked in, and the case of a letter outside ASCII is not
  folded (2550). Not published to the Marketplace or Open VSX: that comes with the
  preview. A panic of the checker is caught and shown as one error, but no program is known that makes one, so
  that way is not tested.
- **Of the hundred-and-fourteenth slice**: the offset of the system's time zone is read again at each call
  (`toLocal`, `local`), each a call of the C library (`localtime_r`), which on glibc takes a lock; a cache of
  the rules is a candidate if a program that converts many moments asks for it. On Windows the exact zone of
  a run cannot be set from outside, so only `ok_time_offset`, which checks the zone of the machine against
  itself, runs there (1310).
- **Of the count of waiting tasks (193)**: compiled code shows the wait of the task started last on a thread of
  its own, as the interpreter does; where only async tasks wait, at several places, the place is the last wait of a
  task on one of the threads of the pool, which may not be the interpreter's. A wait for a thread of input and
  output that a cancel ended still holds the count while the call of the system it began goes on, so a deadlock
  after it is seen only once that call returns. Tasks that wait for each other while others go on are not seen, in
  compiled code or in the interpreter, as in Go.
- **Of `select` (192)**: an arm that waits on what is not
  a channel (a task, a socket, a delay: `Task.whenAny` and a token do those today); a condition on an arm; an
  item sent out of a field kept in it when its arm is not chosen (1999: it is computed and dropped).
- **Of the hundred-and-thirteenth slice**: a `for` that awaits (`for await job in jobs`, with
  `linesAsync`), a channel of a `StreamWriter` (1293), and a `Sender` this function did not make by name followed
  by the rule of 1285 (1294).
- **Of the hundred-and-eighth slice**: `a?.b = 5` and `a?[i]` (1200); a default found where the value is built,
  as C#'s initializer (1194); a default on a field of a variant, on one that borrows and on one of a union
  (1203); `with` on a variant of an enum, and in a const; a field narrowed by `a.b?.c is not null` (fields are
  not narrowed); `?.` on a `Result` (`try` and `??` open it).
- **Of the hundred-and-seventh slice**: an enum open to numbers that are no variant (Zig's `_`); an enum with
  numbers in a signature of C, a struct of plain data or raw memory (1176); a variant's number named by the
  variant alone (`Image + 1`: it is `(byte)Block.Image + 1`), or given by a function (1184); the list of the variants (`Block.values()`); `tryNextPowerOfTwo` (1181).
- **Of the hundred-and-sixth slice**: a range goes down only by one (no step, Rust's `step_by`), and only a
  range is gone over backwards: a list is gone over from its end by its positions,
  `for i in (0..xs.length()).reversed()`. C#'s `$$"""`, where a brace is written once, is not taken (1154).
- **Of consts**: a text inside an array, a struct or an enum (1110).
- **Of arrays of arrays (2398)**: one `read T[]` that looks at every item of an array of arrays at once, row after
  row; an array of arrays seen in another shape; C#'s `T[,]`; counts that come from a variable, which a
  `List` holds; an array as a key. `embed` gives one level. An array of atomic items is built only with its
  items written, at one level as at several (`atomic uint[3]` alone and `atomic uint[3](0)` are refused).
- **Of statics**: a static that holds a function is copied to a local to be called (`var f = Double`, 1140); a `static
  locked` value aligned to more than 16 bytes is refused by the C compiler (1145). Without an operating
  system a circle through a function value spins instead of panicking (1142).
- **Of Windows**, after its six slices: no thread sanitizer there (1011), and a library built from SG is not run
  under the sanitizers there (1062). Job objects, so that a program started ends with the one that started
  it (934), and services of Windows (933). A DLL a DLL of `-L` needs and that lies elsewhere is not copied
  beside the program (1054). Windows on x86-64 is not measured against C (1076). (Two tests were red on
  GitHub's machines until 18 November 2026, both from the tests, not from SG: `shutdown_on_signals` closed
  a console through a window that is only a stand-in there (1046 says how it closes one now), and the
  server of `examples/curl`'s tests, by all that was seen, ended at a reset from a client that gave up,
  which took the next request down with its listener; a reset there now ends only that connection.)
- **Of datagrams**: many datagrams sent or received in one call (`sendmmsg`, `recvmmsg`) and the offloads of
  segmentation (GSO, GRO), which local address a datagram came to (`IP_PKTINFO`) and the class of what is sent
  (TOS): a package can make each through `socket.handle()`, as `sg-lang.org/netoptions` makes broadcast, the time
  to live, the buffers and multicast (2327, 2328). The door is on `UdpSocket` alone: the streams have no
  `handle()` yet (2322).
- **Of other programs**: what a program at a terminal of its own wrote, read whole by `output` (as `script`
  does; only `start` starts one now, 2046); keys read as events, with the sequences a key sends taken apart
  (`Stdin` reads the bytes, 2052); a `Signal.WindowChange` on Windows, whose console tells of a new size among
  the events of its input; a program that joins the
  group of another by its number (`setpgid` to a group; a `Pipeline.newGroup` puts its programs in one group,
  and Windows cannot, 2039); the modes of the terminal of a paused job kept and put back (the raw mode of a
  terminal is here since 198, the settings of a job's are not kept for it); a wait for any child
  (`waitpid(-1)`: each `Process` is waited for by itself, 2039); a group stopped as one on Windows, where
  `killGroup` and a signal other than `Interrupt` reach only the first program (job objects, later); a stream of a program given an open `File` or a socket (Rust's `Stdio::from`; a
  path is given, 2017); a wait with a time limit is `waitAsync` with a token of
  `CancellationSource.after(ms)`. A program let go of by `detach` in the interpreter writes what it
  wrote to an output it shared with the run straight to the output of the process once it has ended. A program
  run by the interpreter sees a pipe for its output and standard error (609), and what a started one
  writes there comes out when it is waited for (629). A `Process` named by `is Ok(process)` is lent, so
  the rule that it is waited for does not see it; it is stopped where the value it is lent from ends.
- **Of what a list takes in the interpreter (2654, 2655, 2658-2662)**: lists, arrays and slices of numbers,
  `bool` and `char` are kept as their bytes, and any other item in a cell of its own, about 85 bytes for an
  item besides the item: a list of structs, of texts, of nullable numbers and the rows of an array of arrays
  (each row is bytes, the array of rows is cells). A list of bytes becomes cells, and takes what it took
  before, when one of its items is lent to change (`ref xs[i]`, `for x in ref xs`, 2660), when it is
  sorted by a function of the program (`sortBy`) or seen through `Memory.viewRef`, and
  when a list of `float` or `double` is put in order. An item lent out of the bytes and written back is
  weighed when a measurement asks for it. An array of one value inside a struct a const or a static is
  given, and a const whose items another const reads, are found an item at a time.
- **Of raw memory**: in the interpreter, memory given back while a place in it is still lent (`var node =
  unsafe ref p[i]`, then `Memory.free(p)`), which a later use of the borrow does not stop; items that
  own memory (the design's `put`, `take` and `moveItems`); the address of a variable (85,
  `Memory.addressOf`). In the interpreter a window of `Memory.viewRef` over memory C gave does not see what
  C writes there after it was made (819).
- **Of the layout of C**: `toBytes`; bit fields in a union, and in a `packed` struct (808); a union or a
  struct without a name inside another; a struct by value to a function of the program's own C file (824).
- **Of a program without an operating system**: machines of 32 bits (906); a `HashMap` and a `HashSet`,
  whose key would have to come from the machine; the functions of `<math.h>` written in SG or taken from
  the compiler's builtins where the machine has the instruction; `double.parse`; `{x:F}` beyond 18 digits
  or for a number too large or too small for the exact way, which is a panic (904); a C compiler other
  than `cc` or Clang for a target (`CC` names a Clang: a cross GCC, `riscv64-unknown-elf-gcc`, does not take
  `--target`, 921); a panic on a second core while the first is told is not
  told (899); `memcpy` and its kin are loops of bytes (905); `sg test --compiled` of such a program; the
  tests of a root module whose `extern` block names functions of the machine, which the interpreter cannot
  link (908).
- **Of the kernel**: supervisor mode, under OpenSBI or its own machine mode below it, and pages of virtual
  memory (914); more than one core (the others wait in `_start`); interrupts of devices through the PLIC,
  and so input from the serial port; a timer for each of several tasks; a kernel for 64-bit ARM or x86-64;
  `sg build` linking it itself with a linker script, or taking a file of assembly (916, 920); the panic
  of a second core while the first is told, and a fault inside `onTrap` (the vector would run on the same
  stack again).
- **Of a library built from SG**: constants in the header (C's program writes the numbers the functions
  give, as `main.c` does); a text given back to C other than into its buffer; a `T*` inside a plain struct
  or a list; a header of its own for a program's `export` functions; `pkg-config`; names of the header
  with a prefix chosen for them; Windows (874). C can still give a freed or forged address to compiled
  code, which only the interpreter catches (865), as C can give one to any library of C.
- **Of atomics**: `fetchNand` and `fetchUpdate` (a loop of `compareExchangeWeak` does their work); atomic
  values of 128 bits; a time limit or a token on `wait` (2384); the system's own wait in place of the table of
  waiters by address (2385); an atomic `shared T`; an order given as a variable (835); a queue of
  `examples/queue` for values of any type, which waits for an item of any type owned in raw memory (its
  cells are `atomic long`; a struct has type parameters now). In the interpreter an atomic value in
  raw memory is read and written as plain memory, so a thread of C that changes it at the same time is not
  seen in one step (850), and since one task runs at a time a program that leans on an order weaker than it
  needs runs right there; compiled tests run under the thread sanitizer.
- **Of calling C**: a `va_list` (`vprintf`), a function
  of SG that takes `...`, and a `CFunc` to a function that takes it (753); the address of a `CString`
  kept by C, a folder of libraries looked in relative to the program's own place (`$ORIGIN`), `pkg-config`,
  frameworks of macOS, Windows. A C function whose name the C library gives another symbol (`stat` on
  some systems) is bound to the plain name. A variable of C is lent to nothing (`ref opterr`), and its
  address is not taken. The C files of one program share one unit, so two of them cannot both define a
  `static` function of one name (730); a C file sees the program's flags, `-std=c11` among them, so
  assembly is written `__asm__`. A variable of the C library keeps its value from one program to the next
  when the tests run them in one process (`opterr`). A C file does not call an `export` function that
  takes or gives a struct by value by its name (747); `CLong` has no arithmetic of its own (947), and
  C's other types of a size that differs (`size_t` is `nuint` already, `wchar_t` is 16 bits on Windows)
  have no type of their own;
  the interpreter runs a function C calls only on a thread that is in a call of C (736).
- **Of debugging in an editor (2573, 2578-2584)**: debugging every test of a program at once (its program runs each
  test in a process of its own); of the tests of one name in several modules, the first alone is debugged; the
  formatters are found in the repository `sg` was built in or by a setting, until a package of `sg` carries them;
  in VS Code the debugger of Visual Studio (`cppvsdbg`) with `sg.natvis`, and gdb on Windows, are not offered; a
  workspace that is not trusted is not among the tests of the editor. The tests of the extension in a real VS Code
  (`npm run test:editor`) are not run in CI. The drops at the end of a block carry the line of its last statement, since a block of the parser keeps
  no place for its closing brace (2577). CodeLLDB lists the runtime's variables of a thread (`sg_stack_mark`) among
  those of `main`.
- **Of the debugger (1943-1949, 2487-2495)**: the names of SG in place of those of the C: of variables (`total` for
  `v_total_1`; how is left open, 2491), and of a function where a breakpoint is set by its name (`break f_pick`)
  and in the line gdb writes when it stops; the formatters of `src/debug` loaded without a line typed by hand in
  a debugger of the command line, and carried by a package of `sg` (2487, 2580); in them a task and a channel, the frame of a function that is awaited and not
  running (the C does not say which of the frames inside `sg_u` it is), and the variant of an enum with numbers
  wider than a byte; on Windows a `char` and a `shared` value told from a `uint` and a pointer (a `.pdb`
  keeps no typedef of a variable), and the tag of an enum, written there as an enum of a fixed type, seen in a
  debugger (it was compiled there as a model only); `sg.natvis`, for the debuggers of Windows, has not been tried in a debugger yet and
  covers only text and the collections of the language's own item types; a stop on a panic of a release
  build, which has no `sg_panic_stop`; the text of the language's own
  module, which lies inside `sg` and is named `<built-in>/std/...`; a path written shorter into the program
  (Rust's `--remap-path-prefix`); the columns of a line. In an optimised build given `-g` a line that only
  computes may have no place to stop on, its arithmetic inlined from helpers of the runtime that keep the lines
  of the C.
- **Of tests**: running the compiled tests at once, several processes side by side (974); the bytes and
  the places of the blocks a debug build reports as not given back, which a build under the sanitizers
  shows (975).
- **Of signals**: the signals of faults (SIGSEGV and the others); real-time signals and the value they carry;
  how many of one kind came (796 for one that comes as the last listener of its kind ends); `alarm()`, which
  the clocks of SG stand for (2025).
  A handler of C set inside `unsafe` and a listener of the same signal are not checked against each
  other (787).
- **Of `examples/curl`**: async requests (libcurl's multi interface on the loop of the network),
  cookies, a proxy, uploads from a file, a choice of HTTP/2, decompressing a body, and a way to turn the
  check of certificates off (there is none, on purpose). The numbers of libcurl's options are written in
  the module with their names in a comment, since SG has no constants of its own.
- **What the borrow check does not do yet.** A type with more than one source (`struct Match<from text, from
  pattern>`); storing a borrow from outside into a value reached through `ref` (the design's
  `where r from name`); a borrow as the error of a `Result`; a `match` used as a value that gives a borrow
  is not followed. A list of borrows is `List<read T>` only: no `List<ref T>`, and no borrows in a map, a
  set or an array (1732). A list of windows (`List<read byte[]>`) has no `get` and no `removeLast`, which
  would give a slice that may be missing (1743).
- A text constant has the type `string` here, not the design's `read string` (04, "String constant"). What the
  design wants of it is here all the same: it is not allocated or freed, has no capacity, and its first write or
  growth copies it, so a constant goes where a `string` or a `read string` goes with no `.clone()`. What differs:
  `var s = "x"` is a `string`, and nothing else: a constant goes where a `read string?` goes as it is too
  (`greet("")`, 1403).
- **Of a `$"..."` kept in a variable, in compiled code** (choice 2343): one that names a field that
  borrows, or a value of a `shared checked`, and one given by anything but a `$"..."` written there or
  another such variable (`var line = c ? $"a" : $"b"`): `sg build` asks to write the `$"..."` where it is
  used.
- The names of an `is` inside a `!` around a whole chain (`if !(r is Ok(v) && v > 0) { return }` and then
  `v`, 295), and a note that names the `break` which keeps a variable a `T?` after a `while` (289).
- A name for a value whose pattern is tested at the same time (Rust's `n @ Number(_)`), a text tested
  for how it starts (choices 243, 248), a constant as an end of a range (`int.MaxValue`), a range open at
  one end (`5..=`), `..=` outside a pattern (254, 255). A pattern of an `or` inside the parentheses that the
  ones before it already take is not caught (256).
- **Of interfaces of your own** (choices 2904 to 2913, 2915 to 2929): an interface is declared, a type has it, a `where` asks for it, and it is the type of a value (`read IShape`, `ref IShape`, `IShape*`). Not in the language yet, each told so where it is written: a value written as text, compared, hashed or copied through an interface, also where the interface is over `IFormattable` or `IEquatable`; a `shared` or a `weak` value of an interface; asking a value of an interface whether its type has another interface; an `async` method, an iterator function and a default value of a parameter in an interface, which are the next step of [the direction](../../design/directions/interfaces.md); an interface with type parameters; the interfaces of `std` (`IReader`, `IWriter`) on the streams and the sockets. In compiled code an `IShape*?` takes three words where two would do. A debugger shows a value of an interface as its two words, the address and the table, and not as the value of the type behind it. Not in the direction: fields, bodies, functions of the type, associated types. `IDisposable` and
  `IClosable` on an enum. An `IDisposable` value that holds a `raw T` going to another task. `.toString()` on an `IFormattable` struct or enum.
- **Of generics** (choices 2812 to 2864): a function, a method, a struct and a union of variants have type
  parameters. A generic struct or union written with types is not taken or given by a function of C or an
  `export` function, nor named in a `CFunc` (choice 2845). The types of a union are not found from where its
  value goes: `Option<long> x = Option.Some(1)` is an `Option<int>` given where an `Option<long>` goes, and
  `Option.None` is written `Option<int>.None` (choice 2858). The methods the language calls (`dispose`,
  `close`, `format`, `equals`, `compare`, `hash`, `clone`) take no type parameters of their own (choice
  2862). Not in the language: associated types, a number as a parameter (`Buffer<N>`),
  specialization, a default type, an alias with type parameters (`alias Link<T> = ...`), the name of a
  generic function or method as a `Func` value, `raw T`, `atomic T`, `vector T[N]` and `Memory.allocate<T>` of a type
  parameter, a `where` that asks for a number (so no arithmetic on a `T`), a value made by the name of a type
  parameter (`T()`, `T.MaxValue`), a cast to one, `hash` called by name on a value of one (`compare` and
  `equals` are, choice 2842), a `for` over a value of a type parameter (a `for` goes over a struct, a union or an
  enum of your own by its `readItems`, `refItems` or `takeItems`, choice 2882, and no `where` asks for one), and
  types found from where a value goes. A
  `T?` or a `shared T` written by a generic function, struct or union does not take every type (`int?`, `int*`): such
  a use is an error where the types are given. The names of the items of a tuple are not kept through a
  generic struct or union (choice 2857). Nothing generic is in the library yet (`min`, `max`, a `Stack`, an
  `Option`).
- The task of `Task.whenAll` kept in a variable to be awaited later (`var all =
  Task.whenAll(tasks)`), and a `for` over a list of tasks (a `break` would leave tasks); a method or a function of a struct
  started as a task (a `Func` is a function written at the top level). Of async: `linesAsync` (a `for`
  that awaits), an async function or method kept as a `Func`. A token cancelled while a file is
  read or written does not stop the work (433); one cancelled while a task waits for the network or for a
  line of the input that can make the program wait does (471, 472). Of the network: a stream received from
  by one task and sent to by another (and so `send` through a `shared` stream), the reader of a connection
  kept in a field or given back (it carries a borrow; `StreamReader<from conn>`), a writer of a connection,
  `sendfile`, and the block of a reader let go while its connection is idle, as Go's pool does (1741). One
  function for a `TcpStream` and a `UnixStream` (the sockets do not have the interfaces of `std` yet, so a server that
  listens at a port and at a path writes the code of a connection twice), and so HTTP over a socket of the
  machine (`HttpConnection.create` takes a `TcpStream`, 1960). Of sockets of the machine: the abstract names of
  Linux, datagrams, who the other side is (`SO_PEERCRED`), a descriptor sent over one, and `socketpair` (1964).
  The sizes of a socket's buffers, `SO_LINGER`, `SO_REUSEPORT` and timeouts of a call of the network (1968).
  `checked` on its own, in a value with one
  owner (`checked int hits` in a plain struct, the design's `RefCell` outside `Rc`). `List<shared T>.clone()`,
  since a list has no `clone` yet, so the design's hint "loop over a copy" is not given. A conflict through two
  items of one list (`xs[i]` and `xs[j]`) is left to run time even when `i` and `j` are the same name.
- An alias of a collection used to build it (`Names()`, 330). Running the tests of one module only.
- A collection changed inside its own `for` through another `ref` to it is not caught (it is part of the
  borrow check); the direct forms are. Here a list is gone over by position and a map or a set as it was when
  the loop started.
- `reserve`, `clone`; an `IHashable`
  type with its own `equals` or `hash`.
- What Unicode has beyond the tables of 635 and the normal forms (1599): grapheme clusters, sorting by a language, the width
  of a character, the title case, the Turkish and Azeri case mappings (640), and names in Unicode in the
  source. Replacing only the first places
  (`replacen`), replacing in place without a new text; a `padLeft` is a width: `$"{name,10}"` (229); the positions
  of the characters (`charIndices`); splitting at most n times. Writing the type of an
  iterator, and a `for` over a type of your own that has `next`: an iterator of your own is an iterator function,
  `yield long values(read this)`, which a `for` goes over and nothing else calls (choices 2865 to 2888). Not in
  the language with them: an iterator kept as a value (so no `next()` of your own, and no two gone over together),
  an item lent out of the iterator function itself (a buffer used again each round), an iterator function that
  ends with an error (it gives a `Result` for each item), one that goes over itself and changes what it gives on,
  `(...).reversed()` of one, and `yield` in an `async` function and a `for` over an iterator function in one.
  `text.capacity()` and
  `text.reserve(n)`; a `ref string` given to a `format` method in place of its `Formatter`.
- A number is written in decimal, hex and binary (`{n:x}`, `{n:b}`) and read in decimal and hex
  (`parse`, `parseHex`), not in binary. C#'s other letters (`N`, `C`, `P`) and formats made of
  characters (`{x:0.00}`), a fill other than a space, centring, and a width that comes from a variable
  (choices 224, 229); `e` and `g` are C's, not C#'s (1892), and not in a program built with
  `--freestanding`, which has no `snprintf`. A fractional number is not read out of bytes or written into
  them (`double.fromLittleEndian`); its bits are `toBits` (1891). Of `<math.h>`: `nextafter` toward a
  number (`nextUp` and `nextDown` do it), the sign of Γ beside `logGamma`, `lround` and the other roundings
  to an integer (`round()` and then a conversion do it), `fdim`, `fenv` and the rounding modes (1225-1236).
  `saturatingDivide`, `saturatingNegate`, `saturatingAbs` and a saturating shift.
- An array as a key, looking for a run of items in a slice. `addAll` of
  items that are not `ICopyable`, moving every item of one list into another, adding a range of a list to
  the same list (`extend_from_within`), a sort that does not allocate (choices 235, 236, 239). A sort or
  a search in order with a function that compares, or by a key (`sortBy`, `binarySearchBy`; 1254).
- A panic of a shift names no way out: there is no `tryShiftLeft` yet.
- `IoError` does not carry the path
  (choice 195). `PermissionDenied` and `NoSpace` are mapped but have no test: the tests cannot make a file
  they may not read or fill a disk.
- **Of folders and the environment**: changing the owner of a file (`chown`), patterns of
  names (`*.txt`), a listing of a whole tree, all the variables at once, the path of the program itself. On Windows a junction is no link to `File.linkInfo` and
  `File.readLink` (`Other`, `InvalidInput`), though `Directory.list` calls it `Link` (1976); the times of a link
  itself are not set.
- **Of watching a folder (199)**: a rename told as one change with both names (Linux and Windows could pair them,
  FSEvents cannot); watching a single file (its folder is watched, and the program picks its name); waiting for a
  quiet time (debounce) in `std`; telling a file written from its attributes changed; the names macOS keeps cost
  about 65 bytes each (a table of hashes would cost less, but a folder deleted could not take its names out); a
  folder moved away on Windows is found gone only with the next change in it; `watchAll` on a Linux without `/proc`
  (it watches each folder through its descriptor there, 2647), and a change told by its name at a path longer than
  1,024 bytes on macOS (FSEvents has a folder above read again: a `Lost` of it).
- **Of the lock and the memory of a file (191)**: a lock of a part of a file (`fcntl`'s ranges, `LockFileEx` of
  a range), the order in which waiting programs get a lock (`lockAsync` tries it every 1 to 10 ms, 1983), a file
  put in memory to be written or of a part only (`MAP_SHARED` with `PROT_WRITE`, an offset), and advice to the
  system on how it is read (`madvise`). Permissions are not written in octal by `$"{mode:o}"`.
- **Of a folder as a root (200)**: under a `DirectoryRoot` a file is not moved, copied, given a link or permissions;
  a whole tree is not made or removed (`createAll`, `deleteAll`); a file is not read or written whole in one call
  (`readText`, `writeBytes`), locked through its path, put in memory or watched. A root does not stop a path at
  another file system mounted inside the folder (Linux's `RESOLVE_NO_XDEV`). On Windows a link made to something
  that is not there yet is a link to a file and is not gone through as a folder, and a folder that holds an open
  file or folder is not renamed by anyone. A rename that swaps a folder out of the root while a path is walked
  through it is not seen by the walk (Linux's `openat2` sees it and asks again).
- **Of one file read and written (200)**: one stream that both reads and writes, reads and writes at a place given
  with each call (`pread`, `pwrite`), and the length of an open file without `info()`. After the end of its file a
  reader of compiled code reads on only after a seek, where the interpreter's reads what was written since.
- **Of a file with no name (200)**: a name given to it later (`linkat` of Linux), one in a folder the program
  chooses, and on Windows a file that has no name in the folder while it is open.
- **Of the clock**: time zones by name (`Europe/Istanbul`, the IANA database; Windows has no files of it) and
  `TZ` on Windows (1300, 1309), a date without a time and a time without a date, the text of HTTP's dates
  (`Tue, 18 Nov 2026 09:30:05 GMT`) and the names of the months, minutes and hours in the text of a `Duration`
  (`1m30s`), `Task.delay` given a `Duration`, `abs` and `dividedBy` on a `Duration`, the number of a day of the
  week and an order of the days. A pattern of your own (`yyyy-MM-dd`, `%Y`) is not taken (1306).
- **Of random numbers**: shuffling a list and picking one of its items (`xs.shuffle(ref r)`,
  `r.choose(xs)`) wait for a built-in method (nothing generic is in the library yet, choice 2833);
  Fisher-Yates is four lines (`ok_random_seeded` has it). `nextFloat`, numbers of a normal distribution (`nextGaussian`), and `split` to give a task a
  generator of its own that does not overlap.
- **Of values that are never read**: a value written over before it is read (`x = 1` then `x = 2`), or given
  after the last read, passes; Rust warns on both, with a look at every path. A list only added to is read by
  `add`, a method called on it, and passes too.
- **Of JSON**: a reader of a stream (a value read while the text comes, `serde_json::StreamDeserializer`),
  turning a struct into JSON and back on its own (no reflection or macros: the program writes both by hand),
  JSON Pointer (`/a/0/b`) and JSON Lines (1411).
- **Of the log**: files and their rotation, structured fields (JSON lines, `key = value`), a level for each
  module (`RUST_LOG=my_crate=debug`), the file and line of the call, and a way to force colours on (1412,
  1455). A general lazy argument, of which `Log`'s is one case, would be a closure (1447).
- Copying (`clone`), `==`, `compare`, `hash` and the writing of a value go by recursion in compiled code, one frame
  or two for each level of a value that holds itself; the stack of 1 GB holds some thirty million levels (1821).
  Dropping such a value goes on from a list on the heap past 256 calls (2692), as the interpreter lets go of one
  with a list of its own (1820); the others are left for when a program needs them (2694).

Words from the design that are not implemented produce "is not in the interpreter yet" instead of a confusing
error.
