---
title: Library
description: The types that come with SG, each with its methods, their signatures and programs that run.
sidebar_position: 0
---

# Library

SG's library is small, and comes in two parts, with the official packages beside it.

**Built into the language** are the types the compiler knows by themselves: the numbers, `bool`, `char` and
`string`; `T?` and `Result<T, E>`; arrays, slices, `List<T>`, `HashMap<K, V>` and `HashSet<T>`; `File`,
`StreamReader`, `StreamWriter` and the standard streams; `Task<R>`, `Channel<T>`, `shared locked T`, `atomic T`
and cancellation; `Memory` and the types of C. Their methods are checked by the compiler itself, which is how
it can say, for example, that `name.trim()` alone does nothing.

**The module `std`** is the part written in SG: the clock (`Duration`, `Instant`, `DateTime`,
`DateTimeOffset`), random numbers (`Random`, `SecureRandom`), CRC-32 and Adler-32 (`Crc32`, `Adler32`),
SHA-256 and HMAC (`Sha256`, `Hmac`), a log (`Log`), the general category of a character (`UnicodeCategory`),
folders and paths (`Directory`, `DirectoryWatcher`, `Path`, `FileInfo`), other programs (`Command`, `Process`, `Pipeline`), `Terminal`, `Environment`, `Signals`, `MemoryOrder`, and the network
beyond a TCP connection. It comes with the compiler. A program gets it by naming one of its types, from every
module, with nothing written: `use std`, like `use std.time`, is an error whose hint is to take the line away. Only `std` itself can
reach the calls of the system under it, so a program always goes through a type that gives the call its
meaning.

**The official packages** are JSON (`json`), regular expressions (`regex`), compression and zip archives
(`compression`), HTTP (`http`), hex, Base64 and percent (`encoding`), the command line (`commandline`) and the
normal forms of Unicode (`unicode`): written in SG by the language's authors like `std`, but each a package a
program takes with a `require` line of its `sg.project` and a `use`, and with no privilege another package lacks.
[Official packages](./packages/index.md) says how.

```sg
void main() {
    var pause = Duration.fromMilliseconds(250)
    var r = Random.fromSeed(7)
    var path = Path.join("logs", "today.txt")
    var roll = r.nextInt(1, 7)
    print($"{pause} {path} {roll}")
}
```

It prints, on Linux and macOS:

```text
250ms logs/today.txt 5
```

## How the pages are written

Each page takes a few types. For each type there is a paragraph on what it is for, then a table of its methods
with their signatures as SG writes them, what each one does and what it gives or panics with when it cannot do
its work, and short programs that run. Each program is checked: it runs, and prints what is shown under it, in
the interpreter and compiled.

In a signature, `read this` means the method looks at its value and `ref this` that it changes it; a method
with neither is called on the type (`Duration.fromSeconds(1)`). A `Result<T, E>` is a value or an error, and a
`T?` a value or `null`. The ideas behind them are in the [book](../learn/book/01-getting-started.md).

## The pages

- [Text](./string.md): `string`, `read string` and `char`, searching, splitting, case, building text and
  writing values into it.
- [Numbers](./numbers.md): the integer and fractional types, their constants, conversions, checked, wrapping
  and saturating arithmetic, bits, math, `parse` and bytes in either order.
- [Collections](./collections.md): `T[N]`, slices, `List<T>`, `HashMap<K, V>` and `HashSet<T>`.
- [Files and folders](./files.md): `File`, `StreamReader` and `StreamWriter`, `Stdin`, `Stdout` and `Stderr`,
  `Directory`, `DirectoryRoot` (a folder that paths from outside do not lead out of), `DirectoryWatcher` and
  `FileChange`, `Path`, `FileInfo`, `MappedFile` and `IoError`, links, permissions, the lock of a file, a file read
  and written through one opening and a file with no name.
- [Time](./time.md): `Duration`, `Instant`, `DateTime`, `DateTimeOffset` and the clocks under them.
- [Tasks](./tasks.md): `Task<R>`, `Channel<T>` and `Sender<T>`, `shared locked T`, atomics and cancellation.
- [Random numbers](./random.md): `Random`, with a seed, and `SecureRandom`.
- [Programs and the system](./process.md): `Command`, `Process`, `Pipeline`, `ExitStatus`, `Terminal`, `RawMode`, `TerminalSize`, `OperatingSystem`, `Environment` and `Signals`.
- [Shells and terminals](./shells.md): groups and sessions, a job in front at the terminal, `ProcessChange`, and a program at a pseudo terminal of its own.
- [CRC-32 and Adler-32](./checksum.md): `Crc32`, the checksum of gzip, PNG and ZIP, and `Adler32`, that of zlib.
- [SHA-256 and HMAC](./hash.md): `Sha256`, `Hmac.sha256` and `Bytes.equalInConstantTime`.
- [Log](./log.md): `Log` and `LogLevel`, lines of a log to the standard error, never read for anything in them.
- [The network](./network.md): `TcpListener` and `TcpStream`, `UnixListener` and `UnixStream` for sockets of
  the machine, `UdpSocket` and `Received` for datagrams, and `SocketAddress`.
- [Memory and C](./memory.md): `Memory`, `pointer()` of the items of a list, `CString` and `string.fromCString`,
  and `C` for `errno` and the last error of the system.
- [What every type has](./types.md): what the language makes for a struct and an enum, `take` of a `T?`,
  `replace`, `makeUnique` of a `shared T`, the variants of `Result<T, E>`, and `print`, `assert`, `panic`, `exit`,
  `same` and `swap`.

The official packages, each taken with a `require` line ([how](./packages/index.md)):

- [JSON](./packages/json.md) (`json`): `Json`, `JsonValue` and `JsonObject`, JSON read strictly, looked into,
  built and written back.
- [Regular expressions](./packages/regex.md) (`regex`): `Regex`, `Match` and `Captures`, patterns matched in a
  time that grows with the text and no more.
- [Compression](./packages/compression.md) (`compression`): `Deflate`, `Zlib` and `Gzip`, both ways, at once or
  as a stream; zlib's bytes at every level, and a limit on what is opened.
- [Zip archives](./packages/zip.md) (`compression`): `ZipReader` and `ZipWriter`, archives checked for Zip Slip
  and bombs before anything is read.
- [HTTP](./packages/http.md) (`http`): `HttpConnection`, `HttpRequest` and `HttpOptions`, the server's side of
  HTTP/1.1, each request pulled and answered, read where it lies, and what is malformed or too large refused by
  the package.
- [Hex, Base64 and percent](./packages/encoding.md) (`encoding`): `Hex`, `Base64` and `Percent`, bytes written
  as text and read back strictly.
- [The command line](./packages/commandline.md) (`commandline`): `CommandLine` and `Arguments`, flags, options
  and words read the GNU way.
- [Normal forms of Unicode](./packages/unicode.md) (`unicode`): `Unicode.normalize` and `Unicode.isNormalized`,
  a text in NFC, NFD, NFKC or NFKD.
- [Socket options](./packages/netoptions.md) (`netoptions`): `UdpOptions` and `Multicast`, broadcast, the time to
  live, the buffers, a shared port and multicast of a datagram socket.
