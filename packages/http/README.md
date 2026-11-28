# http

The official package `sg-lang.org/http` (see [the official packages](../README.md)). The server's side of HTTP/1.1 (RFC 9112) on a `TcpStream`: the program pulls a request, looks at it and answers it, in an ordinary task; what is malformed or too large is refused by the package.

Types: `HttpConnection`, `HttpRequest`, `HttpOptions`. Every method, with programs that run: [HTTP](https://sg-lang.org/library/packages/http) on the site.

## Taking it

```text
require http sg-lang.org/http 0.1.0
```

and `use http` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local http ../sg-lang/packages/http
```

The package writes no `unsafe`, so the `require` line needs none.

## What is here

- `http.sg`: the package, with its `sg.project` (`package sg-lang.org/http`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.
- The conformance test of `trials/server/http/conformance` and the stand of `trials/server` (`the_servers_stand` in `interpreter/tests/cli.rs`).

The `Date` of an answer is written from `DateTime.now()` and the wait of a lingering close counted by an `Instant`, the public clocks of `std` (choice 2281).

## Licence

MIT or Apache 2.0, as the repository.
