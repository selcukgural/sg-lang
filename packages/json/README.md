# json

The official package `sg-lang.org/json` (see [the official packages](../README.md)). JSON (RFC 8259) read strictly into a `JsonValue`, looked into without a panic, built and changed by hand, and written back on one line or indented; `JsonReader` gives the tokens of a text one after another, for a text too large to hold as values.

Types: `Json`, `JsonValue`, `JsonObject`, `JsonOptions`, `JsonError`, `JsonErrorKind`, `JsonReader`, `JsonToken`. Every method, with programs that run: [JSON](https://sg-lang.org/library/packages/json) on the site.

## Taking it

```text
require json sg-lang.org/json 0.1.0
```

and `use json` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local json ../sg-lang/packages/json
```

The package writes no `unsafe`, so the `require` line needs none.

## What is here

- `json.sg`: the package, with its `sg.project` (`package sg-lang.org/json`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.
- `tests/json-suite`: the 318 parsing cases of JSONTestSuite (`a_json_suite` in `interpreter/tests/cli.rs`).

Arrays and objects deeper than 256 levels are read and written with a list of its own, not by a recursion (choices 1820, 2279), so a text as deep as `maxDepth` allows needs no deep stack; `ok_json_small_stack` is run compiled on a stack of 1 MB on Linux by `cli.rs`.

## How it was decided and built

Each row is a decision with its reason, in the order it was made, moved here from `design/rules/library.md`
when the package left `std`; the choices are in [the records by day](../../design/decisions/README.md).

| Topic | Decision | Reason |
|---|---|---|
| <a id="json-as-built"></a>JSON, as built | `Json.parse(read text)` gives a `Result<JsonValue, JsonError>` (`Json.parse(read text, options)` since the hundred-and-forty-eighth slice); `JsonValue` is `Null`, `Bool`, `Integer` (a whole number that fits a `long`), `Number` (every other, written back with a `.` or an exponent), `String`, `Array` or `Object`, a `JsonObject` that keeps its members in order (`add` panics on a name that is there, `set`, `remove`, `get`, `names()`) and finds a name by looking at each up to 16 members, through a table past that. `v.get(name)`, `v.at(i)` and `as*` give `null`, never a panic. `toJson()` on one line, `toJson(JsonOptions { indent = n })` on lines (`toJsonIndented(n)` until the hundred-and-forty-eighth slice), escaping only the quote, the backslash and the control characters; writing NaN or an infinity is a panic. Strict RFC 8259: no comments, trailing commas, `NaN` or byte order mark, a name twice an error, half of a surrogate pair an error, nesting to 128; a `JsonError` has the line, the column in characters and a `JsonErrorKind`, a character that cannot be seen named by its code. `==` compares objects in any order. In `std/json.sg`, tested with the 318 parsing cases of JSONTestSuite; 1.15 times cJSON's time. Approved on 19 November 2026, the hundred-and-twenty-eighth slice (choices 1411, 1434-1445) Since the hundred-and-forty-second slice (20 November, choice 1594, from the second scan of the library): a key in an error has the characters a reader does not see escaped (`UnicodeCategory.hides`, shared with `Log`, zip names and the command line); `remove` stays linear, as `IndexMap.shift_remove`; a value read takes 50 to 200 bytes a byte of text, written in the library page; `toJson` writes any depth, which `Json.parse` reads to 128. Since the hundred-and-forty-eighth slice (21 November, choices 1600, 1617-1619, 1623): `toJson` writes 128 levels too and one more is a panic; `JsonOptions { maxDepth = n, indent = k }`, `ICopyable` and given by value, sets the depth of both and the indentation of `toJson`, with no upper bound (each level takes some stack); `TooDeep(limit)` says the depth. Since the hundred-and-forty-ninth slice (21 November, choices 1638-1640, from measuring `std` against Rust and Zig): a `JsonValue` takes 32 bytes, not 96, since a `JsonObject` holds its members behind one pointer, `null` while it has none, and a value read takes about 10 to 30 bytes a byte of text; `o.values()` gives the values in the order of `o.names()`; on 100 MB SG reads, walks and writes JSON faster than `serde_json` and Zig's `std.json`, in less memory (the table is in [the library's benchmarks](../../design/rules/../../benchmarks/library.md)). Since the hundred-and-sixty-sixth slice (24 November, choice 1814): `JsonReader`, the tokens of values one after another (`JsonToken`), a number as written and a name twice left to the program, over a text that may grow between calls (`more`, `rebase`); `Json.parseNext`, approved in 1806, was left out for it. After that slice (choice 1826): a `JsonToken` is `IFormattable`, `Name("id")`, `Number("1.50")`. Since the hundred-and-sixty-seventh slice (24 November, choice 1829): `Json.parse` and `toJson` keep what is open on a list, not in a recursion, so a level takes no stack and `maxDepth` is the only bound; reading costs 1% to 6% of the time of the recursion. Since the hundred-and-sixty-eighth slice (24 November, choices 1832-1834): they call themselves until no more than an eighth of the thread's stack is left (`System.stackLow()`, for `std` alone, looked at every 16 levels), and the list takes the rest; as fast as the recursion, and still bound only by `maxDepth`. | serde_json's `Value` with `preserve_order`, which reads a name twice and keeps the last (Go's `encoding/json` too); SG refuses it so that two readers cannot disagree. No `#[derive(Serialize)]`: no reflection or macros |

## Licence

MIT or Apache 2.0, as the repository.
