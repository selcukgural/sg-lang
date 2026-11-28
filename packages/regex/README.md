# regex

The official package `sg-lang.org/regex` (see [the official packages](../README.md)). Regular expressions as RE2, Go's `regexp` and Rust's `regex` mean them: the time a match takes grows with the length of the text and no more. `Regex.of(pattern)` panics on a pattern that is not one, `Regex.compile(pattern)` gives a `Result`.

Types: `Regex`, `Match`, `Captures`, `RegexError`, `RegexErrorKind`. Every method, with programs that run: [Regular expressions](https://sg-lang.org/library/packages/regex) on the site.

## Taking it

```text
require regex sg-lang.org/regex 0.1.0
```

and `use regex` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local regex ../sg-lang/packages/regex
```

The package writes no `unsafe`, so the `require` line needs none.

## What is here

- `regex.sg`: the package, with its `sg.project` (`package sg-lang.org/regex`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.
- `tests/regex-suite`: RE2's search tests, 1772 of 1888 cases (`a_regex_suite` in `interpreter/tests/cli.rs`), and `tests/regex-suite/differ`, the differential test against Rust's `regex` and PCRE2 (`python3 packages/regex/tests/regex-suite/differ/run.py --quick`).

Since the package left `std` (choices 2270, 2280) a pattern written in the program is no longer checked when the program is compiled, and the DFA's table is read with the check of the index: 3 to 6 per cent of `grep`'s time over 100 MB, measured on the day.

## How it was decided and built

Each row is a decision with its reason, in the order it was made, moved here from `design/rules/library.md`
when the package left `std`; the choices are in [the records by day](../../design/decisions/README.md).

| Topic | Decision | Reason |
|---|---|---|
| <a id="regular-expressions"></a>Regular expressions | *Decided on 20 November 2026 (choices 1457-1464, 1469-1474, 1477-1481).* `Regex` comes with the language, written in SG; TLS and encryption stay with C libraries. RE2's meaning: a match takes time in proportion to the text, so no back references and no look-around. Go's syntax with `\d \w \s \b` in ASCII and `\p` by the general category; `(?i)` by Unicode's simple case folding (C and S of CaseFolding.txt); `(?x)` (choice 1822). `Regex.of(pattern)` takes only a pattern written in the program, checked when the program is compiled, and gives a `Regex`; kept in a `static` it is compiled once. `Regex.compile(pattern)` gives a `Result<Regex, RegexError>`, and a pattern written there is checked when the program is compiled too. `isMatch`, `find` (a `Match`: `start` and `end` in bytes), `findAll`, `captures` (by number and by name), `replaceAll` (`$1`, `${name}`, `$$`; `$1x` is group 1 and `x`, a group the pattern lacks a panic), `split`. Only the leftmost match the pattern prefers; a `string`, or bytes with `isMatchBytes`, `findBytes`, `findAllBytes` and `capturesBytes` (row ["Regular expressions, as built"](#regular-expressions-as-built)). A count at most 1000, a program at most 100,000 steps, groups 250 deep, a name given to two groups an error | Go keeps `regexp` in its library, Rust leaves `regex` to a crate; both mean what RE2 means. The pattern a program writes is known when it is compiled, so its mistakes are compile errors, where Go's `MustCompile` panics and Rust's `unwrap` does |
| <a id="regular-expressions-as-built"></a>Regular expressions, as built | `std/regex.sg`: the pattern is read into a tree, compiled to a program (Thompson's construction) and run by Pike's machine; plain text every match starts with is looked for first. A search makes its own lists of threads (`findAll` and `replaceAll` once), so a `Regex` is never written by a search and a `static` one is read by any number of tasks without a lock. Since the hundred-and-thirty-third slice (20 November, choices 1535-1539, found by the `grep` of 1418): an inner text every match holds is looked for first; lazy DFAs answer `isMatch`, find where the preferred match ends (forwards, in Pike's order) and where it starts (the reverse program, backwards), and Pike's machine runs only for the groups; their states and Pike's machines are kept in the `Regex` in a `shared locked` field, so a `static` one is still searched by any task, taking the lock once a search. `grep` over 100 MB is 1.5 to 1.8 times Rust's `regex` where the DFA reads every byte and faster where an inner text skips; 1.8 to 2.3 times Zig with PCRE2's JIT there (choices 1540-1542 put Zig in the trials in the place of Go). `x*` of an `x` that can match nothing is `(x+)?`, as Go. A pattern written in the program is read by `Regex.problem` when the program is compiled, the way a const is found. Tested by RE2's search tests (1772 cases, none wrong) and, while it was written, 207,000 random patterns and texts against Go's `regexp`; at about Go's speed then. The hundred-and-thirtieth slice Since the hundred-and-forty-second slice (20 November, choice 1594, from the second scan of the library): `x*` counts its body among the 100,000 steps (`((a{1000})*){1000}` was a program of a gigabyte); each DFA is emptied at about 2 MB counted in bytes, the moves past ASCII with them; the slots of the groups grow with the threads alive, by thread, not with the program; a `[:` with no `:]` is looked for once; the items of a class with `(?i)` are folded once, when the class is finished; a repetition after `\Q...\E` repeats its last character, as Go. Since the hundred-and-forty-sixth slice (21 November, choice 1598): Pike's machine copies a thread's slots once, as Rust's PikeVM, its closure walking on the thread's own slots and giving each save back as its stack unwinds; `captures` and `replaceAll` find where the match starts and ends first, by the DFAs or, when they give up, by Pike's machine with two slots, and the machine of every group runs only there. 4,000 groups kept alive take Rust's time with a fifth of its memory. Since the hundred-and-sixty-fifth slice (23 November, no choice): where the inner text is a run of the pattern's concatenation after its first piece, the pattern starts with no plain text and is not anchored, and nothing before the inner text can read its first character, the search starts from the inner text, as Rust's "reverse inner": what comes before it is read backwards by a DFA of its own to where a match starts, the pattern forwards from there, anchored; where the next inner text lies before the place the last forward read stopped, the search goes the usual way. A DFA's state with no step is one state, whatever came before it. Since the hundred-and-sixty-sixth slice (24 November, choice 1822): `(?x)` passes over spaces and `#` comments outside a class, and spaces in a count, as Perl and PCRE do; Rust's passes over them in a class too. Since the hundred-and-seventy-third slice (24 November, choices 1840-1843): the search reads a `read byte[]`, a `string` giving its bytes; past ASCII it checks the bytes of each character, and a byte that starts none is `RegexNotText`, which no step takes, read one byte wide, and backwards the longest character of UTF-8 that ends at a place; `isMatchBytes`, `findBytes`, `findAllBytes` and `capturesBytes` search bytes that may not be UTF-8, as Rust's `regex::bytes`, with no empty match inside a character, as PCRE2's `MATCH_INVALID_UTF`; the literal and the inner text are looked for with `indexOf` of bytes. Held to Rust's `regex` and PCRE2 by `interpreter/tests/regex-suite/differ` (2,030,000 cases of text, 1,000,000 of bytes): SG differs nowhere the two agree. Since the hundred-and-seventy-fourth slice (24 November, no choice): an inner text folded in case is looked for by the two of its places whose bytes are the rarest in text, sixteen places at a time, the last block overlapping the one before it; an inner text that starts every match, with no plain prefix, takes the DFAs from their first state straight to where it is next, as the prefix does; one byte alone counts as one step commoner when the inner text is chosen. | |

## Licence

MIT or Apache 2.0, as the repository.
