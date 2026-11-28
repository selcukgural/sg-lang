# encoding

The official package `sg-lang.org/encoding` (see [the official packages](../README.md)). Bytes written as text and read back, strictly: hex and Base64 (RFC 4648) and the percent-encoding of URLs (RFC 3986).

Types: `Hex`, `Base64`, `Percent`, `DecodeError`. Every function, with programs that run: [Hex, Base64 and percent](https://sg-lang.org/library/packages/encoding) on the site.

## Taking it

```text
require encoding sg-lang.org/encoding 0.1.0
```

and `use encoding` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local encoding ../sg-lang/packages/encoding
```

The package writes no `unsafe`, so the `require` line needs none.

## What is here

- `encoding.sg`: the package, with its `sg.project` (`package sg-lang.org/encoding`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.

## How it was decided and built

Each row is a decision with its reason, in the order it was made, moved here from `design/rules/library.md` when the
package left `std` (choice 2287); the choices are in [the records by day](../../design/decisions/README.md).

| Topic | Decision | Reason |
|---|---|---|
| <a id="hex-and-base64-as-built"></a>Hex and Base64, as built | `Hex.encode(read data)`, `Hex.encodeInto(ref text, read data)` and `Hex.decode(text)`; `Base64.encode` and `decode` (standard alphabet, `=` padding), `encodeUrl` and `decodeUrl` (`-` and `_`, no padding), in `std/encoding.sg`. Decoding gives `Result<List<byte>, DecodeError>`; a space, a line break, a character of another alphabet, misplaced padding or bits left beyond the last byte is `InvalidCharacter(position)`, an impossible length `InvalidLength`. Inside, a digit is read through a table of 256 values, Base64 six bytes or eight digits at a step, and what is written goes through a block of 64 bytes on the stack before the text or the list (21 November 2026, choice 1664). Approved on 19 November 2026, the hundred-and-twenty-fourth slice (choices 1406, 1407). `Percent.encode`, `encodeInto`, `decode` and `decodeInto` beside them, RFC 3986's percent-encoding: all but the unreserved as `%` and two upper-case digits, decoded into bytes that need not be UTF-8, `+` left as it is, a `%` without two hex digits `InvalidCharacter` at its place (24 November 2026, choice 1867) Since the two-hundred-and-second slice (28 November 2026, choice 2287): in the official package `encoding`, `encoding.sg`. | One text for each set of bytes, and no two readers that disagree; C#'s `FromBase64String` skips white space, Rust's `base64` does not |
| <a id="hex-and-base64-into-a-text-or-a-list-the-program-keeps"></a>Hex and Base64 into a text or a list the program keeps | `Base64.encodeInto(ref text, read data)` and `encodeUrlInto` write the digits at the end of a text, as `Hex.encodeInto` did already; `Hex.decodeInto(ref list, text)`, `Base64.decodeInto` and `decodeUrlInto` add the bytes at the end of a `List<byte>` and give `Result<void, DecodeError>`, and a text that cannot be read leaves the list as it was, also after part of it was added. `encode` and `decode` are the same with a new text or list. Approved on 21 November 2026, the hundred-and-fifty-second slice (choice 1665) | Rust's `base64` has `encode_string`, `encode_slice`, `decode_vec` and `decode_slice`, and `hex` `encode_to_slice` and `decode_to_slice`; a loop over many small values pays for a new text and list each time without them |

## Licence

MIT or Apache 2.0, as the repository.
