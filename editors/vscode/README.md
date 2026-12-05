# SG for Visual Studio Code

Colours for SG (`.sg` files), with the brackets, `//` comments and indentation of the language,
the errors of the checker as you type, from `sg lsp`, and files laid out as `sg fmt` lays them
out, with a warning on each name written against the naming rule, lenses that run and debug the
program and its tests, and snippets for the forms written most.

`.sg` files and `sg.format` have an icon of their own in the file tree and on their tabs: the
letters `sg` in teal. VS Code shows it when the file icon theme has no icon of its own for the
language, as the default theme, Seti, has none.

## Colours

The grammar is a TextMate grammar (`syntaxes/sg.tmLanguage.json`), which Sublime Text and the
JetBrains editors read too. It colours the words of the language, the built-in number types,
numbers in decimal, hex and binary, texts with their escapes, `$"..."` with the values inside
`{...}` coloured as code and their format (`{n:x8}`), raw text (`"""..."""`, and
`""""...""""` that holds `"""`, closed by as many quotes as opened it), characters,
operators, the names of functions where they are called or declared, and names in PascalCase as
types (types, variants and consts are written so).

## Errors as you type

The extension starts `sg lsp`, the language server built into `sg`. A file is checked as part of
the program `sg` would read it in (the nearest folder above it with a `main.sg`, or the file
alone), with what the editor holds and has not saved, 300 ms after the last change. A program of
a folder is read with every module of the folder, also one no file names yet, and with the tests
of each file. The first
mistake of each function, method and `test` block is shown, each with its notes and its hint, in
every file of the program; what follows a mistake in the same body is shown once that one is put
right, and a mistake in a declaration is shown alone; a mistake in the syntax is shown once for
each declaration and method, and the outline and what is shown of the names still come from what
could be read. A second place an error
names (where a value was moved) is a link. A hint whose code is certain comes as a
quick fix (the light bulb, or Ctrl+. / Cmd+.): a conversion `(int)x`, `.clone()` of a text that is
only borrowed, `_ = ` before a value dropped on purpose, a missing `use` line, and the hints of the
syntax and of the checker that name what to write (`count += 1` for `count++`, `&&` for `and`,
`read names` where a borrow goes, `count != 0` for a number as a condition), and of the code that
goes in another place (`Point : IEquatable` in the definition, `ref` for the `read` of a parameter
through which a value is changed). A name that is not known
comes with the nearest one as a quick fix that is not the preferred one: `sg: did you mean `total`?`.
While a declaration is wrong, what is shown of the names comes from the program checked without it.
When the program
has no error, a `use` line that brings no name the file uses is shown dimmed.

## What a name is

With the pointer over a name, VS Code shows what it is, as the line of SG that declares it: `int
half(int value)`, `read string name`, `Shape.Circle(int radius)`. Go to Definition (F12, or
Ctrl/Cmd and a click) opens where the name is declared, in the file, in a module of the program
or in a package; Go to Declaration opens the same place, which for a function or a type of C is
its line of the `extern` block; Go to Type Definition opens the struct or the enum of a value. They work while
a function has a mistake, up to the mistake, and while a declaration is being written, for the
names that are as they were.

Over a declaration, VS Code also shows the `//` lines written right above it. A name of the
language's own module (`Path.join`) opens its file, a copy that cannot be edited; over a method of
a type of the language (`items.add(1)`, `text.length()`) it shows the signature, what it does,
and a link to its page of the library. The Outline view, the breadcrumbs and Go to Symbol in
Editor (Ctrl+Shift+O, Cmd+Shift+O on a Mac) show what a file declares, each type with its
fields, variants and methods inside it. A file of a package opened alone is checked with the
other files of the package. The extension has no code for these: the server says it serves
them, and VS Code asks.

Find All References (Shift+F12) lists every place a name is used, and the places in the file are
marked when the cursor is on it. Rename Symbol (F2) renames a name everywhere the program writes
it, in files that are not open too: the server checks the program again with the new name, and
VS Code gets the edits only when nothing is wrong and every name means what it meant; otherwise it
shows why. A name of the language, of a package of the cache or one C knows, a module and a
program with a mistake are not renamed. A name written against the naming rule has a quick fix
(Ctrl+., Cmd+. on a Mac) that renames it as the rule writes it, and one that renames every such
name of the file or of the program.

What may be written at the cursor is offered as you type, and with Ctrl+Space: after a dot the
fields and methods of a value, the variants and functions of a type, the names of a module, the
members of a type of the language; where a name stands alone, the variables seen there first,
then the names of the program and the language's; after `use`, the modules. Only the name is
written in, and what it is shows beside it.

The parameters of a call show as you type its `(` and each `,`, and with Ctrl+Shift+Space
(Cmd+Shift+Space on a Mac): the line that declares what is called, with its comment, and the
parameter being written marked.

Once a file has been checked, its names take the colours of what they mean, over those of the
grammar: a variant as a variant, a const as a const, a field as a field, and what the language
has as part of its library, in the colours of the theme (`editor.semanticHighlighting.enabled`
turns them off). A file folds by its brackets, its raw texts, its comments and its `use` lines,
also while it has a mistake. The type of a variable declared with `var` is shown right after the
word (`var ‹int› count = 3`), and that of the variable of a `for` after `for`
(`editor.inlayHints.enabled` turns them off). **Go to Symbol in Workspace** (`Ctrl+T`, `Cmd+T` on
macOS) finds the declarations of every program open by their letters in order: `pnt` finds `Point`,
and a member is named with its type (`Point.sum`).

## Running and counting

Above `main` a lens **▶ Run** runs the program in a terminal of VS Code, from the folder of the
program: `sg` with the folder of a program of a folder (one with a `main.sg`), or with the file.
Above each `test` a lens **▶ Run test** runs that test (`sg test <program> --only "name"`), and
above the first test of a file **▶ Run all tests** runs every test of the program. A workspace
that is not trusted runs nothing: trust it first (Workspace Trust), since its code would run.
Beside **▶ Run** and **▶ Run test** stand **Debug** and **Debug test** (see Debugging below).

Above each declaration at the top of a file, but `main`, and above each method, a lens says how
many places write its name, its declaration left out, in the program and its packages; clicked,
it lists them where the lens is. The counts are those of the last check that found nothing
wrong, so they do not drop while a line is half written. `editor.codeLens` turns the lenses off.

## Calls and implementations

**Show Call Hierarchy** (Shift+Alt+H) on the name of a function, a method or a function of C, at
its declaration or where it is called, lists who calls it, each under the function, the method
or the test the call is in, and turns to list what it calls; a name taken as a `Func` counts as a
call. **Go to Implementations** (Ctrl+F12, Cmd+F12 on a Mac) on an interface of the language after
`:` (`struct Point : IEquatable`) lists the structs and enums of the program and its packages that
say it; on a method an interface asks for (`format`, `equals`, `hash`, `compare`, `clone`,
`dispose`, `close`), the methods of that name of those types, or the type where the language makes
the method. On an interface of the program (`interface IShape`), wherever it is named, it lists
the types that have it, and on a method it declares the methods those types write for it; a
rename of such a method renames them all. As for the rest, the extension has no code for these.

## Laying out a file

The extension is the formatter of `.sg` files: Format Document (Shift+Alt+F, Shift+Option+F on a
Mac) and Format Selection lay out the file or the lines picked as `sg fmt` does, with the
`sg.format` above the file, and with `"editor.formatOnSave": true` each save does. Only the lines
that change are touched. With `removeUnusedUses yes` in `sg.format`, a `use` that brings no name goes
when the last check found it. An
`sg.format` file is coloured, its `//` comments toggle with Ctrl+/ (Cmd+/), and a line of it that
`sg` cannot take is shown as a warning. A name written against the naming rule, `read_line` where
SG writes `readLine`, is a warning on the name, as `sg fmt` tells of it.

A new line in a `.sg` file is indented with four spaces, the `indent` that `sg fmt` starts from,
unless VS Code finds another step in the file or your settings for `[sg]` say otherwise. A
project whose `sg.format` sets another `indent` gets it at the next layout.

`sg.path` in the settings names the `sg` program; without it, `sg` is looked for on the `PATH`. A
workspace that is not trusted cannot set it.

## Debugging

A breakpoint is set in a `.sg` file, in the gutter or with F9. Above `main` the lens **Debug** stands
beside **▶ Run**, and **Debug test** beside each **▶ Run test**: a click builds the program with
`sg build`, a debug build whose lines are those of the `.sg` files, and stops it on the breakpoint.
F5 with no `launch.json` does the same for the program of the file in the editor. Nothing is
written beside the files: the program is built in a folder of the extension for the workspace.
A test is built alone, `sg build --test --only "name"`, and run with `--only 0`, since the program
of the tests runs each test in a process of its own, which a debugger does not follow; so there is
no lens that debugs every test.

The extension brings no debugger: it starts the first of these that is installed.

- **CodeLLDB** (`vadimcn.vscode-lldb`) brings its own lldb, on Linux, macOS and Windows.
- **LLDB DAP** (`llvm-vs-code-extensions.lldb-dap`) runs the `lldb-dap` of LLVM, which Xcode has on
  a Mac (`xcrun -f lldb-dap`).
- **The C/C++ extension of Microsoft** (`ms-vscode.cpptools`) runs gdb, on Linux. Its licence lets
  it run only in Microsoft's own VS Code. This one has not been tried.

The debugger loads the file that shows a text, a list, a map, an enum or a `Result` as SG writes
it, and stops the program where it panics: `sg_lldb.py` or `sg_gdb.py`, in
[`interpreter/src/debug`](https://github.com/sg-language/sg-lang/tree/main/interpreter/src/debug).
The extension finds them beside an `sg` built in a copy of the repository
(`interpreter/target/release/sg`); `sg.debugFormatters` in the settings names their folder when
`sg` is elsewhere. Without them the values are shown as the C has them, which is said once. The
SG Book has a chapter on it,
[Debugging a program](https://sg-lang.org/learn/book/debugging.html).

A configuration of `launch.json` says more, of the type `sg`:

```json
{
    "version": "0.2.0",
    "configurations": [
        {
            "name": "Debug",
            "type": "sg",
            "request": "launch",
            "program": "${workspaceFolder}",
            "args": ["--verbose"],
            "debugger": "lldb-dap"
        },
        {
            "name": "Debug a test",
            "type": "sg",
            "request": "launch",
            "program": "${workspaceFolder}",
            "test": "sums two"
        }
    ]
}
```

- `program`: a file of SG, or the folder of a program. It is built before each start.
- `args`, `cwd`, `env`: the words given to the program (not with `test`), the folder it runs in
  (the program's own by default), and variables added to its environment.
- `test`: the name of a test; its program holds the tests of that name, and the first is run.
- `debugger`: `codelldb`, `lldb-dap` or `gdb` (Linux); by default the first installed.

When `sg build` fails, its messages are in the terminal of its task and nothing starts. A workspace
that is not trusted debugs nothing, and does not read `sg.debugFormatters`. On Windows the debugger
of Visual Studio (`cppvsdbg`, with `sg.natvis`) is not offered yet: a configuration of its own,
written by hand, can still name `"visualizerFile"`.

What a debugger shows is the C's: a function is named `f_main`, a variable `v_total_1`, and the
runtime's own variables of a thread (`sg_stack_mark`) may stand among those of `main`. Both are
known and wait for a later step.

## Snippets

In a `.sg` file, one of the words below and Tab (or the snippet picked from the list of
suggestions) writes the form, laid out as `sg fmt` lays it out; Tab then goes from one place to
fill in to the next. Where several forms share a word, the list shows each with what it is, and
the word in brackets picks that form alone.

| Word | What it writes |
|---|---|
| `main` | `void main() { }`; with `List<string> args` (`mainargs`); `Result<void, E> main()`, in which `try` can be used (`mainresult`) |
| `fn` | a function (`function`); one that returns a `Result<T, E>` (`result`) |
| `struct` | a struct with a field |
| `method` | inside a struct or an enum, a method that takes `read this`, `ref this` or `this` |
| `create` | the constructor of a struct, `Name create(...)` |
| `format`, `compare` | the methods an `IFormattable` and an `IComparable` type write themselves |
| `enum` | an enum, a list of names; with numbers (`enumnumbers`) |
| `union` | a union, whose variants carry values |
| `interface` | an interface with the signature of a method |
| `match` | a `match` with an arm for `_`; on a `Result`, with `Ok` and `Error` (`matchresult`) |
| `if` | `if`; with `else` (`ifelse`); `if value is not null` (`ifnotnull`); `if result is Ok(value)` (`ifis`) |
| `for` | over a range `0..count`; the last first (`forreversed`); over a collection with `read` (`forread`) or `ref` (`forref`); over the entries of a `HashMap` (`formap`) |
| `while` | `while condition`; `while true` (`loop`) |
| `test` | `test "..." { assert(...) }` |
| `use` | `use module` |
| `try` | `var value = try ...` |
| `orreturn` | `var value = found ?? return ...` |
| `print` | `print("...")`; with values, `print($"...")` (`printvalues`) |
| `printerror` | `printError("...")` |
| `const`, `list`, `map` | a const; a `List` with its first items; a `HashMap` with its first entries |

## Trying it

From the folder of the repository, once (it fetches `vscode-languageclient` and what packages and
tests the extension, each pinned in `package-lock.json`; no script of a package is run):

    (cd editors/vscode && npm ci --ignore-scripts)
    code --extensionDevelopmentPath="$PWD/editors/vscode" interpreter/examples

opens a window of VS Code with the extension loaded; set `sg.path` there to
`interpreter/target/release/sg` if `sg` is not on the `PATH`. It is not published to the
Marketplace yet.

## A package

    (cd editors/vscode && npm ci --ignore-scripts && npm run package)
    code --install-extension editors/vscode/dist/sg-lang-*.vsix

The first line writes `editors/vscode/dist/sg-lang-0.0.1.vsix`, the file VS Code installs an
extension from; the second installs it, as Extensions: Install from VSIX... does in the editor,
and every window has the extension from then on. The package (about 370 KB) holds the program,
the grammars, the snippets, the icon of `.sg` files (`icons/sg-file.svg`), the extension's own
icon (`icon.png`, the logo, which a store and the list of extensions show; 40 KB), the licence, and
`vscode-languageclient` with the packages it loads;
`.vscodeignore` leaves out what only describes or tests them. `LICENSE.txt` in it is written from
the two licences at the root of the repository (`scripts/license.mjs`). `vsce`, which makes the
package, says the 150 files of JavaScript would load faster joined into one; they are left as
they are, so that the extension stays plain JavaScript with nothing to build.

## Tests

    cd editors/vscode
    SG=../../interpreter/target/release/sg npm test
    npm run package && npm run test:package
    SG=../../interpreter/target/release/sg npm run test:editor

`SG` names the `sg` program; without it, `sg` is looked for on the `PATH`.

- `test/snippets.mjs` writes every snippet out as VS Code would, into a small program around it,
  and gives it to `sg fmt --check` (the layout, and the names against the naming rule) and to
  `sg test` (the checker), and runs the ones that are whole programs. What is typed at a place with
  no default is written in the test, beside the snippet's name; a snippet without such a case fails.
- `test/grammar.mjs` reads the samples in `test/grammar/` with the grammars, through the engine
  VS Code reads them with (`vscode-textmate`, `vscode-oniguruma`), and compares the name of every
  token with the `.snap` file beside the sample. After a change to a grammar that is meant,
  `node test/grammar.mjs --update` writes the `.snap` files again, and the difference is read in
  the commit. The sample of SG must itself pass `sg fmt --check` and `sg test`.
- `test/package.mjs` opens the package and follows every `require` from `extension.js`: each file
  it reaches must be in the package, and beside those the package may hold only the files its
  `package.json` names (the two icons among them), the licences, and the `package.json` of each
  package; a folder of JavaScript that nothing loads fails it.
- `test/editor/run.mjs` runs the extension in a real VS Code, 1.148.0, which `@vscode/test-electron`
  downloads once into `.vscode-test/`; the user's settings and the workspace, a copy of
  `test/editor/workspace`, are made new each time. `test/editor/suite/index.js` asks the editor
  through its own commands, the ones a click or a key reaches: the error of a file and its fix,
  layout, hover, definition, implementation, references, rename, completion, the parameters of a
  call, the hints, the colours, folding, the symbols, the lenses with what Run and Run test run, the
  calls in and out. Then a breakpoint is set on a line of SG, and the program is built and stopped
  there in CodeLLDB and in lldb-dap, by the configurations of the type `sg` in
  `test/editor/workspace/.vscode/launch.json`, with `sg_lldb.py` found beside the `sg` of the
  repository: the values must be shown as SG writes them, and a program that panics must stop with
  its line of SG in the stack. The lens Debug must build the program in the extension's folder and
  stop it, Debug test must stop in the test, which runs alone and passes, and a test no program
  has must start no debugger. The two debuggers, each at a pinned version, are installed
  once from the Marketplace into `.vscode-test/extensions`; `npm run test:editor -- --no-debug`
  leaves them and their checks out. About 90 seconds; a window of VS Code opens while it runs.

The icons are not drawn here: `brand/icon/make.py` writes `icons/sg-file.svg` and
`brand/wildcat/make.py` writes `icon.png` (see `brand/README.md`).
