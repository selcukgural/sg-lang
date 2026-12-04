---
title: Official packages
description: JSON, regular expressions, compression and zip archives, HTTP, hex and Base64, the command line, the normal forms of Unicode and the options of a datagram socket, each a package of its own that a program takes with one require line.
sidebar_position: 100
---

# Official packages

Eight parts of the library are packages, not part of the language: they are written in SG by the language's
authors, tested with it and kept in step with it, but a program takes one only when it asks for it, with a line
of its `sg.project` and a `use` in the file that names its types. They have no privilege a
package of anyone else lacks: they reach the system only through `std`, the same way any program does. All but
`netoptions` write no `unsafe`, so their `require` line needs no `unsafe` after it; `netoptions` calls the system's
functions of sockets on a socket's handle, and its line ends in `unsafe`.

| Package | Address | Types | Page |
|---|---|---|---|
| `json` | `sg-lang.org/json` | `Json`, `JsonValue`, `JsonObject`, `JsonOptions`, `JsonError`, `JsonReader`, `JsonToken` | [JSON](./json.md) |
| `regex` | `sg-lang.org/regex` | `Regex`, `Match`, `Captures`, `RegexError` | [Regular expressions](./regex.md) |
| `compression` | `sg-lang.org/compression` | `Deflate`, `Zlib`, `Gzip`, `Compressor`, `Decompressor`, `CompressError`, and the zip archives: `ZipReader`, `ZipWriter`, `ZipEntry`, `ZipMethod`, `ZipError` | [Compression](./compression.md), [Zip archives](./zip.md) |
| `http` | `sg-lang.org/http` | `HttpConnection`, `HttpRequest`, `HttpOptions` | [HTTP](./http.md) |
| `encoding` | `sg-lang.org/encoding` | `Hex`, `Base64`, `Percent`, `DecodeError` | [Hex, Base64 and percent](./encoding.md) |
| `commandline` | `sg-lang.org/commandline` | `CommandLine`, `Arguments`, `CommandLineError` | [The command line](./commandline.md) |
| `unicode` | `sg-lang.org/unicode` | `Unicode`, `NormalizationForm` | [Normal forms of Unicode](./unicode.md) |
| `netoptions` | `sg-lang.org/netoptions` | `UdpOptions`, `Multicast` | [Socket options](./netoptions.md) |

Each starts at version 0.1.0. Zip archives are in the package `compression`, since they are read and written by
its DEFLATE. `compression` uses `unicode` (two names of a zip archive are one when they differ only in their
normal form), and a package one uses comes with it: a program that takes `compression` from `sg.lock` gets
`unicode` too, and one that takes it from a folder with a `local` line names `unicode` beside it, with its own
`require` and `local` lines.

## Taking one

The `sg.project` beside the program names the package, and the file that uses it writes `use`:

```text
// sg.project
require json sg-lang.org/json 0.1.0
```

```sg
use json

void main() {
    match Json.parse("{\"name\": \"Ada\", \"langs\": [\"SG\", \"C\"]}") {
        Ok(value) => print(value.get("langs")?.at(0)?.asString() ?? "none")
        Error(e) => print(e)
    }
}
```

```text
SG
```

`sg add sg-lang.org/json` writes the `require` line and fetches the newest version; `sg lock` writes the version
fetched into `sg.lock`. The name after `require` is the one `use` writes, and the module the types are in:
`json.Json` when a type of the program's own has the name `Json` too.

A program that names a type of a package it does not take is told which line brings it:

```sg error
void main() {
    var value = Json.parse("[1]") ?? panic("not JSON")
    print(value)
}
```

```text
error: there is no variable or type named `Json`
```

A panic inside a package (`Gzip.decompress(data, -1)`, a limit below 0) is shown at the line of the program that
called it, as one inside `std` is.

## Where they are kept

Until the preview, the packages are kept in the repository of the language, in
[`packages/`](https://github.com/sg-language/sg-lang/tree/main/packages), each in a folder with its own
`sg.project`, README and tests. A program takes one from there with a `local` line, which uses the folder in
place of fetching:

```text
require json sg-lang.org/json 0.1.0
local json ../sg-lang/packages/json
```

The `require` line is still written: a `local` line alone names no package. A folder has no version, so the
`0.1.0` of the line is not held against what the folder has, and `sg.lock` holds nothing for the package.

At the preview each moves to a repository of its own, `github.com/sg-language/<name>`, and its address
`sg-lang.org/<name>` leads `git` there; a program's `require` line stays as it is, and the `local` line goes.
