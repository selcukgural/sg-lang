# commandline

The official package `sg-lang.org/commandline` (see [the official packages](../README.md)). The command line of a program, declared and then read the GNU way: flags, options with a value, and the words in their places, with `--help` written for it.

Types: `CommandLine`, `Arguments`, `CommandLineError`. Every function, with programs that run: [The command line](https://sg-lang.org/library/packages/commandline) on the site.

## Taking it

```text
require commandline sg-lang.org/commandline 0.1.0
```

and `use commandline` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local commandline ../sg-lang/packages/commandline
```

The package writes no `unsafe`, so the `require` line needs none.

## What is here

- `commandline.sg`: the package, with its `sg.project` (`package sg-lang.org/commandline`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.

## How it was decided and built

Each row is a decision with its reason, in the order it was made, moved here from `design/rules/library.md` when the
package left `std` (choice 2287); the choices are in [the records by day](../../design/decisions/README.md).

| Topic | Decision | Reason |
|---|---|---|
| <a id="the-command-line-as-built"></a>The command line, as built | `var cl = CommandLine("gifcrop", "Crops GIF images.")`, `cl.flag(name, letter, help)`, `cl.option(name, letter, valueName, help)` (the letter a `char?`, `null` for none), `cl.positional(name, help)` (must be given, in order), `cl.rest(name, help)` (the words left, once and last) and `cl.version(text)` (`--version`, no short letter); `cl.parseOrExit(read args)` gives an `Arguments` or ends the program (the help or the version to the output with 0, an error and `Try 'gifcrop --help'.` to the standard error with 2), `cl.parse(read args)` a `Result<Arguments, CommandLineError>`. GNU's way of writing: `--name value`, `--name=value`, `-vq`, `-ovalue`, options after the words, `--`, a lone `-` a word; an option takes the next word whatever it is; a long name is never shortened, and an unknown one is told the declared name at most two edits from it. `a.option(name)` gives the last value, `a.options(name)` all. What is declared or asked wrongly (a name twice, `-h`, a name not declared or declared as another kind) is a panic with what to write. The values are text. In `std/command_line.sg`. Approved on 19 November 2026, the hundred-and-twenty-seventh slice (choices 1410, 1423-1433) Since the hundred-and-forty-second slice (20 November, choice 1594, from the second scan of the library): a word in an error has the characters a reader does not see escaped, and the nearest name is looked for only among names of about its length (a word of a megabyte took a minute in the interpreter). Since the two-hundred-and-second slice (28 November 2026, choice 2287): in the official package `commandline`, `commandline.sg`. | Rust's `clap` with its builder, which also never shortens a long name; Go's `flag`, which stops at the first word and has no words that must be given; GNU's `getopt_long`, which takes `--verb` for `--verbose` |

## Licence

MIT or Apache 2.0, as the repository.
