# SG for Zed

The extension that teaches [Zed](https://zed.dev) the SG language: the colours, the outline, the
brackets and the indentation of `.sg` files, from the tree-sitter grammar of this repository
(`editors/tree-sitter-sg`), and what `sg lsp` gives as a file is written, the mistakes of the
program with their fixes, and the file laid out as `sg fmt` lays it out.

It is not in Zed's registry yet. It is installed from this folder, as a dev extension.

## What it gives

- **Colours, the outline, brackets, indentation** for `.sg` files, and the text objects of Zed's Vim
  mode (`af`, `if`, `ac`, `ic`, `gc`, `]m`). `//` comments are toggled with the editor's own key, a
  comment goes on on the next line, quotes and brackets close themselves outside a text and a
  comment, and a step in is four spaces, which `sg fmt` starts from.
- **The mistakes of the program as you type**, from `sg lsp`: each error with its notes and its
  hint, a hint whose code is certain as a fix (`(int)x`, `.clone()`, `_ = `, a missing `use`,
  `count += 1` for `count++`, `read names` where a borrow goes, `Point : IEquatable` in the
  definition), the nearest name to one that is not known as a guess, a
  `use` that brings no name shown as not needed, and a name written against the naming rule as a
  warning. What else the server answers (the type under the cursor with the comment above its
  declaration, going to a definition or a declaration, the symbols of a file, the places a name is used, renaming
  a name and the quick fixes that rename a name against the naming rule, what may be written at the
  cursor, the parameters of the call it is in) reaches Zed as it is built into
  `sg lsp`, with nothing to change here. The server also colours the names by what they mean and
  tells which parts of a file fold; Zed colours and folds by the tree-sitter grammar, and whether
  it reads those of the server has not been looked at in a window yet. The types shown after `var`
  and `for` are inlay hints, which Zed shows once `inlay_hints` is enabled in its settings; the
  declarations of every program open are found with `project symbols: toggle` (`cmd-t`).
- **Laying out**: Zed formats with the language server where it has no formatter of its own for a
  language (`"formatter": "auto"`), so `editor: format` and `editor: format selections` lay the file
  or the lines picked out as `sg fmt` does, with the `sg.format` above the file. Formatting on
  every save is a setting of Zed:

  ```json
  "languages": { "SG": { "format_on_save": "on" } }
  ```

- **`sg.format`**, the file of layout settings: its `//` comments, and each line of it that `sg`
  cannot take shown as a warning. It has no colours: Zed colours by a tree-sitter grammar, and
  this small file has none.

- **Run buttons** beside `main` at the top of a file and beside each `test`. Zed cannot tell from
  one file whether it is a program of its own or a file of a folder that is one (a folder with a
  `main.sg`, or a module of one), so a button offers both: `sg: run this file` and
  `sg: run the folder`, and for a test, that test of the file or of the folder
  (`sg test ... --only "name"`), or all the tests of either. A module's tests run through its
  folder. A test whose name holds an escape (`\"`) or a `'` has no button: the tasks give the name
  to the shell in single quotes, as they give the paths, so that a space does not split it; a path
  that holds a `'` does not run. The buttons come from
  `languages/sg/runnables.scm` and the tasks of `languages/sg/tasks.json`, which run the `sg` of
  the `PATH`. With `"code_lens": "on"` in Zed's settings, the counts of the places of each name
  show above its declaration too, as in VS Code; clicking one does nothing in Zed yet.
- **Calls and implementations**: `call hierarchy: show incoming calls` and
  `call hierarchy: show outgoing calls` on the name of a function, a method or a function of C list
  who calls it, by the function, method or test each call is in, and what it calls;
  `editor: go to implementation` goes from an interface of the language after `:` to the types that
  say it, and from a method it asks for (`equals`, `format`, ...) to those types' methods; from an
  interface of the program to the types that have it, and from a method it declares to the methods
  they write for it. Not looked at in a window yet.

What it does not give: an icon for `.sg` files (see below), and snippets.

## Installing it

1. Install SG, so that `sg` is on the `PATH` (`sg --version` answers in a terminal).
2. Rust is needed, installed with [rustup](https://rustup.rs): Zed compiles the small crate of this
   folder to WebAssembly, and fetches the target for it by itself.
3. In Zed: the command palette, `zed: install dev extension`, and pick this folder,
   `editors/zed`. Zed fetches the grammar from GitHub at the commit `extension.toml` names and
   compiles it, which takes a minute the first time.
4. Open a folder with `.sg` files. The language of the file reads `SG` at the bottom right.

Another `sg` than the one on the `PATH` is named in Zed's `settings.json`. With a `path` there
Zed starts that program with the arguments written beside it and none of its own, so `lsp` is
written too:

```json
"lsp": {
    "sg": {
        "binary": {
            "path": "/home/ada/sg-lang/interpreter/target/release/sg",
            "arguments": ["lsp"]
        }
    }
}
```

When `sg` is found nowhere, the extension answers Zed with a message that names this setting, which
Zed shows where it tells of a language server that did not start (and in `zed: open log`); the
colours and the outline work without `sg`.

One setting of Zed can change what a program means: by default Zed takes the spaces off the ends
of lines when a file is saved, also inside a raw text (`"""..."""`) that goes over lines, where they
are part of the text. A program that keeps such spaces turns it off:
`"languages": { "SG": { "remove_trailing_whitespace_on_save": false } }`.

## The icon of `.sg` files

Zed takes the icon of a file from the icon theme that is chosen, and an extension cannot give one
language an icon inside a theme: it can only bring a whole icon theme of its own, which then has
to draw every other kind of file too. So the extension brings none. The icon is prepared for the
themes instead, `brand/icon/sg-file-zed.svg`, in the form of Zed's own file icons (16 by 16, no
fill on the root and a black one on the path, which the theme tints, inside the inner 12 by 12):

- Zed's built-in theme: a pull request to `zed-industries/zed` that adds the file as
  `assets/icons/file_icons/sg.svg`, the line `("sg", &["sg"])` to `FILE_SUFFIXES_BY_ICON_KEY` and
  `("sg", "icons/file_icons/sg.svg")` to `FILE_ICONS` in `crates/theme/src/icon_theme.rs`.
- An icon theme that is an extension (Material Icon Theme, Catppuccin Icons, ...): a pull request
  to that theme, in the form it asks for; the coloured `brand/icon/sg-file.svg` is for those.

None is opened yet.

## Debugging

`sg build` makes a debug build by default, whose lines are those of the `.sg` files, and Zed
carries CodeLLDB. A breakpoint is set in a `.sg` file as in any other, in the gutter or with
`editor: toggle breakpoint`. The run button beside `main` and the one beside a test can then
debug: its menu offers `debug: sg: run this file` beside `sg: run this file`, and so on, since the
extension is a locator, which turns the task of the button into a debug scenario. Its build step
is `sg build`, which writes the program into a folder of the extension's own among Zed's
(`extensions/work/sg/debug`), never beside the files of the project, and shows what it says in the
terminal of the debugger; CodeLLDB then starts it with the formatters loaded. A test is built
alone, `sg build --test --only "name"`, and run with `--only 0`, since the program of the tests
runs each test in a process of its own, which a debugger does not follow; so the buttons that run
every test do not debug. The build is made by the `sg` the settings name (`"binary": { "path": ...
}` above), else by the one on the `PATH`, as the run buttons are.

The formatters show a text, a list or an enum as SG writes them, and stop the program where it
panics: `sg_lldb.py`, in `interpreter/src/debug` of the repository. They are taken from the
repository whose `target/release/sg` is the `sg` that builds the program, its links followed;
another folder is named in Zed's `settings.json`:

```json
"lsp": { "sg": { "settings": { "debugFormatters": "/path/to/sg-lang/interpreter/src/debug" } } }
```

An extension of Zed cannot look at the files of the system, so lldb looks when the program starts;
when the file is not there it says so in the Console, and the values are shown as the C has them.
What the settings say is read when Zed starts the language server: a run button debugged before
that is built by the `sg` of the `PATH`.

This was tried in Zed 1.30.2 on macOS, with `sg` named in the settings and not on the `PATH`:
`debug: sg: run this file` and `debug: sg: run the folder` stop on the line of `main`, the
Variables show a list as `len=2 cap=4` and a struct as `{x:1, y:2}`, and the program runs to its
end; `debug: sg: test "sums two" of this file` stops on a line of that test, started with
`--only 0`, which ends with 0.

A project can still say it itself, in `.zed/debug.json`, which `debugger: start` offers; its `build`
runs first:

```json
[
    {
        "label": "main.sg",
        "adapter": "CodeLLDB",
        "request": "launch",
        "program": "$ZED_WORKTREE_ROOT/main",
        "cwd": "$ZED_WORKTREE_ROOT",
        "build": { "command": "sg", "args": ["build", "main.sg", "-o", "main"] },
        "initCommands": ["command script import /path/to/sg-lang/interpreter/src/debug/sg_lldb.py"]
    }
]
```

That configuration was tried in Zed 1.31 on macOS: the program stops on the line, the Variables show
a list as `len=2 cap=4` with its items and a struct as `{x:1, y:2}`, and it runs to its end. What the
debugger shows is the C's: a function is named `f_main`, a variable `v_total_1`, and the runtime's
own variables of a thread (`sg_stack_mark`) stand among those of `main`. The README of the extension
for VS Code tells more of the debuggers.

## Working on it

| File | What it is |
|---|---|
| `extension.toml` | The manifest: the grammar (this repository, `editors/tree-sitter-sg`, at a commit), the language server, the two languages, the locator of debugging |
| `languages/sg/config.toml` | The language: its files, comments, brackets, the size of a step, its debugger |
| `languages/sg/*.scm` | The queries Zed reads. Copies of `editors/tree-sitter-sg/queries/`, where they are changed, but `runnables.scm`, which only Zed reads |
| `languages/sg/tasks.json` | What the run buttons of `runnables.scm` run |
| `languages/sg-format/config.toml` | `sg.format`, a language without a grammar |
| `src/lib.rs`, `Cargo.toml`, `Cargo.lock` | The crate that tells Zed how to start `sg lsp` and turns a run button into a debug scenario, with the versions it is built from; its tests (`cargo test`) turn each task of `tasks.json` into its scenario, and run what lldb is given to find the formatters with `python3` |
| `LICENSE-APACHE`, `LICENSE-MIT` | Copies of the licences at the root: Zed's registry reads the licence of an extension from its own folder |
| `check.js` | Holds all of this in step, without Zed |

```sh
cd editors/zed
node check.js            # the copies, the manifest, the queries, the run buttons, the grammar at `rev`
node check.js --write    # after a query or a licence changed where it is kept
rustup target add wasm32-wasip2
cargo build --locked --release --target wasm32-wasip2
cargo test --locked      # the locator, on this machine
```

`node check.js` needs the tree-sitter CLI of `editors/tree-sitter-sg` (`npm ci --ignore-scripts
&& node verify-cli.js --install` there) and `python3` 3.11 or later, whose TOML reader it uses.

**The grammar and `rev`.** Zed does not build the grammar from the tree. It fetches this
repository at the commit `[grammars.sg]` names (`rev`) and compiles `src/parser.c` and
`src/scanner.c` of `editors/tree-sitter-sg` there, while the queries are those of this folder.
So the commit that is published must name a `rev` whose grammar is the grammar of the tree, and
`check.js` compares the two. A change that moves the grammar cannot name its own commit, since
the commit does not exist until the change is merged. So between two releases the tree may run
ahead of `rev`: the check then says so in a note, with the commit to set, and does not fail.
`node check.js --release` makes no allowance: it is run on the commit that is published, and
refuses a `rev` that is behind.

The version is written twice, in `extension.toml` and in `Cargo.toml`, and the check holds them
equal.
