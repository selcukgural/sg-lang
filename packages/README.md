# The official packages

The packages the language's authors write, test and keep in step with SG, and which a program takes on purpose:
they left `std` in the two-hundred-and-first slice (choices 2266-2286,
[decisions of 28 November 2026](../design/decisions/2026-11-28.md#slice-201)) and the two-hundred-and-second
(choices 2287-2295, [the same day](../design/decisions/2026-11-28.md#slice-202)); `netoptions` was written as one,
for the options of a datagram socket (choices 2317-2329, [29 November 2026](../design/decisions/2026-11-29.md#datagrams-rest)).

| Folder | Address | What it gives | Page of the site |
|---|---|---|---|
| [`json/`](json/README.md) | `sg-lang.org/json` | JSON read strictly, looked into, built and written back; a reader of tokens | [JSON](https://sg-lang.org/library/packages/json) |
| [`regex/`](regex/README.md) | `sg-lang.org/regex` | Regular expressions matched in a time that grows with the text and no more | [Regular expressions](https://sg-lang.org/library/packages/regex) |
| [`compression/`](compression/README.md) | `sg-lang.org/compression` | DEFLATE, zlib and gzip, and zip archives over them | [Compression](https://sg-lang.org/library/packages/compression), [Zip archives](https://sg-lang.org/library/packages/zip) |
| [`http/`](http/README.md) | `sg-lang.org/http` | The server's side of HTTP/1.1 | [HTTP](https://sg-lang.org/library/packages/http) |
| [`encoding/`](encoding/README.md) | `sg-lang.org/encoding` | Hex, Base64 and percent-encoding, read back strictly | [Hex, Base64 and percent](https://sg-lang.org/library/packages/encoding) |
| [`commandline/`](commandline/README.md) | `sg-lang.org/commandline` | The command line, declared and read the GNU way | [The command line](https://sg-lang.org/library/packages/commandline) |
| [`unicode/`](unicode/README.md) | `sg-lang.org/unicode` | The normal forms of Unicode (NFC, NFD, NFKC, NFKD) | [Normal forms of Unicode](https://sg-lang.org/library/packages/unicode) |
| [`netoptions/`](netoptions/README.md) | `sg-lang.org/netoptions` | Broadcast, the time to live, the buffers, a shared port and multicast of a datagram socket | [Socket options](https://sg-lang.org/library/packages/netoptions) |

Each is at version 0.1.0. `compression` uses `unicode` (two names in a zip archive are one when they differ only
in their normal form): its `sg.project` has the `require` line, and a program that takes `compression` from a
folder with a `local` line names `unicode` beside it, with its own `require` and `local` lines (choice 2291).

## Taking one in a program

A program names the package in its `sg.project` and writes `use` in each file that names its types:

```text
require json sg-lang.org/json 0.1.0
```

```sg
use json

void main() {
    var value = Json.parse("[1, 2]") ?? JsonValue.Null
    print(value)
}
```

`sg add sg-lang.org/json` writes the line and fetches the package; `sg lock` keeps the version in `sg.lock`. A
program that names `Json` without the package is told which line brings it (choice 2273).

Until the preview the packages are not fetched: they are kept here, and a program takes one from its folder
with a `local` line beside the `require` line, the path from the program's `sg.project` to the folder:

```text
require json sg-lang.org/json 0.1.0
local json ../sg-lang/packages/json
```

## In this repository

Everything of the repository that uses a package takes it with a `local` line:

- each package's own tests: `<package>/tests/` holds programs of one file, each with the `.out` file of what
  it prints, as `interpreter/tests/cases` does, beside an `sg.project` with `local <package> ..`. `cargo test`
  in `interpreter/` runs every one interpreted and compiled, under the sanitizers (`golden` and `compiled` in
  `tests/golden.rs`); `sg ok_json.sg` in the folder runs one. The larger suites lie there too, each with its own
  `sg.project`: `json/tests/json-suite`, `regex/tests/regex-suite` (and its differential test `differ/`),
  `compression/tests/zip-suite` and `unicode/tests/normalization-suite`, run by `tests/cli.rs`;
- the trials (`trials/jq/sg`, `trials/grep/sg`, `trials/hashsum/sg`, `trials/giftool/sg`, `trials/std/json/sg`,
  `trials/server/http/sg` and the others), `interpreter/examples/zlib`, `interpreter/tests/packages/official`, and
  the fuzz targets `regex`, `inflate` and `zip` (`fuzz/src/lib.rs`, `run_with_package`, which adds the packages
  the package uses);
- the pages of the site: a program on a page that writes `use json` is run with an `sg.project` that takes the
  package, and those it uses, from here (`website/scripts/check-examples.mjs`).

The compiler knows the packages by name in one place only, `OFFICIAL_PACKAGES` in
`interpreter/src/source.rs`, for the hint of a type named without its package; `tests/golden.rs`
(`official_packages_are_as_the_compiler_says`) holds that table to the public types of each package, its
`package` line and the rule that none writes `unsafe` but `netoptions`.

A package has no privilege of `std`: it reaches the system only through `std`'s public types, writes no `unsafe`,
and a panic inside it is shown at the line of the program that called it, as it is for every package (choice
2285). One exception: `netoptions` sets the options of a socket with the system's own functions on the socket's
handle, inside `unsafe`, so a program takes it with `unsafe` at the end of its `require` line (choice 2323).

## At the preview

Each folder becomes a repository of its own, `github.com/sg-language/<name>`, tagged `v0.1.0`, and the site's
`_redirects` sends `sg-lang.org/<name>/info/refs` there, so that `git` and `sg add` find the package at its address
(choice 2268). The `local` lines of the repository then point at a clone or are replaced by `sg.lock`.

Licence: as the repository, MIT or Apache 2.0.
