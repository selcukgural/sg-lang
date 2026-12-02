---
title: Install
description: Build the sg command from source, and set up an editor.
---

# Install

SG is built from source for now; packages come with the preview. It runs on Linux, macOS and Windows.

## What it needs

- **Rust**, stable, to build the `sg` command. `sg` itself has no dependencies.
- **A C compiler** to build programs: `sg build` compiles through C. On Linux and macOS that is `cc` (GCC or
  Clang); on Windows, LLVM's Clang (`winget install LLVM.LLVM`) with the Build Tools of Visual Studio.

Running a program in the interpreter (`sg file.sg`) needs no C compiler, unless the program calls C.

## Build it

```bash
git clone https://github.com/sg-language/sg-lang
cd sg-lang/interpreter
cargo build --release
```

The command is `target/release/sg`; put it on your `PATH`.

## Use it

```bash
sg hello.sg                      # runs the program in the interpreter
sg build hello.sg -o hello       # compiles it through C: a debug build, which checks overflow
sg build hello.sg --release      # optimised; overflow wraps
sg test hello.sg                 # runs its tests; --compiled runs them compiled
sg emit-c hello.sg               # prints the C
sg help read                     # the page of a word, with no network
sg build --help                  # the page of a command
```

A folder is a program too (`sg shop`): every `.sg` file in it, with the folders beside it as its modules.

## An editor

The extension for VS Code is in the repository (`editors/vscode`): colours, an icon for `.sg` files, the
mistakes of the program as you type, with a fix applied with one click for some hints, what a name is with the
pointer over it and where it is declared (Go to Definition, Go to Declaration), every place a name is used (Find All References)
and renaming it (Rename Symbol), the outline of a file, a lens above `main` and each test that runs it, one
beside it that debugs it in the debugger for C that is installed, and one above each declaration that counts the places of its name, who calls a function and what it calls (Show Call
Hierarchy), the types that say an interface (Go to Implementations), a file laid out as
`sg fmt` lays it out (Format Document, or on each save with `"editor.formatOnSave": true`), and snippets for
the forms you write most: type `main`, `fn`, `struct`, `enum`, `match`, `for` or `test` and pick the form. It
starts `sg lsp`, the language server built into `sg`. It is not on the Marketplace yet; until then:

```bash
(cd editors/vscode && npm ci --ignore-scripts)
code --extensionDevelopmentPath="$PWD/editors/vscode" .
```

opens a window with the extension loaded from the folder. To have it in every window, make its package and
install that:

```bash
(cd editors/vscode && npm ci --ignore-scripts && npm run package)
code --install-extension editors/vscode/dist/sg-lang-*.vsix
```

Either way, set `sg.path` to the `sg` you built if it is not on the `PATH`.

The extension for Zed is in the repository too (`editors/zed`): colours, the outline, brackets and indentation,
the mistakes of the program as you type with their fixes, and a file laid out as `sg fmt` lays it out
(`editor: format`, or on each save once `"format_on_save": "on"` is set for the language `SG`). It starts
`sg lsp` as well. It is not in Zed's registry yet; until then, with Rust installed by
[rustup](https://rustup.rs), which Zed needs to build it, open the command palette, run `zed: install dev
extension` and pick the folder `editors/zed`. It starts the `sg` on the `PATH`; one you built is named in
Zed's `settings.json`, with the word it is started with:

```json
"lsp": { "sg": { "binary": { "path": "/home/ada/sg-lang/interpreter/target/release/sg", "arguments": ["lsp"] } } }
```

It has no icon for `.sg` files and no snippets yet.
