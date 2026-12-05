---
title: Status
description: Where SG stands before its preview.
---

# Status

SG is before its preview. The language, its checker, an interpreter and a back end that compiles through C
are built and tested on Linux, macOS and Windows; what is written here can still change.

## What is there

- **The language**: integers of every width with checked overflow, `float` and `double`, `char` and text in
  UTF-8, structs, enums with values and `match`, `T?` and `Result<T, E>`, modules, consts computed when the
  program compiles, statics, arrays, slices, lists, maps and sets.
- **Memory safety without a collector**: one owner for each value, `read` and `ref` borrows checked when the
  program compiles, `shared` values with several owners, and `shared checked` values changed through any of them
  with a check when the program runs. `unsafe` marks raw memory and C.
- **Tasks**: tasks that are always waited for, groups of tasks with a limit and a graceful end, `async` and
  `await`, cancellation with a time that can be set again, locks with a condition, channels, and atomic
  values with the orders of C11.
- **C**: calling C and being called by it, C's types laid out as C lays them out, and libraries of SG that C
  links. SQLite, libcurl and zlib are wrapped in modules whose users write no `unsafe`.
- **A library**: files, folders and paths, other programs, the network (TCP and UDP), signals, time and time
  zones, random numbers, Unicode, hex and Base64, CRC-32 and Adler-32, SHA-256 and HMAC, the command line,
  JSON, a log, regular expressions, compression (DEFLATE, zlib and gzip), and zip archives.
- **A machine without a system**: a program built for one (`--freestanding`), and a small kernel for RISC-V.
- **Tools**: `sg test`, a debug build that counts every block of memory and reports leaks and that gdb, lldb
  and the debugger of Windows read on the lines of SG, `sg lsp` with an
  extension for VS Code, `sg fmt` with the settings of an `sg.format`, and packages without a registry: `sg add` fetches them by `git`, pinned by the SHA-256
  of their files in `sg.lock`.

## How it is tested

Every test program runs both in the interpreter and compiled, under the address, undefined-behaviour and
thread sanitizers, and the two must print the same. Real programs (`grep`, `wc`, `jq`, a key-value store,
servers, and [gifsicle](https://github.com/sg-language/sg-gifsicle), which writes the same bytes as the C
original) are written in SG and measured: [Benchmarks](./benchmarks/index.md) has the numbers, the cases SG
loses as well as those it wins.

## Not yet

Async methods in an interface of a program (a program declares its own interfaces, asks for one with
`where`, and uses one as the type of a value: `read IShape`, `IShape*`), the readers and writers of the
library behind such interfaces, and a full standard library. Closures are left out on purpose: a function value is the
address of a named function. For now the reference of the language is the index of every name, under Reference at the top of each page, and the pages of the library are written by hand until `sg doc` makes them from the source. The full
list of what is missing is kept in the repository:
[Not here yet](https://github.com/sg-language/sg-lang/blob/main/interpreter/docs/not-here-yet.md).
