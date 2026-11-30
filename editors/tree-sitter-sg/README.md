# The tree-sitter grammar of SG

A [tree-sitter](https://tree-sitter.github.io) grammar for SG (`.sg` files): the syntax tree an
editor colours a file by, finds its brackets in, indents it with and draws its outline from. Zed,
Neovim and Helix read such a grammar. It is not published anywhere yet; the extension for Zed
in `editors/zed` uses it, with copies of the queries that a check there holds equal to these; it lives in this repository so that a change of the language and the change of the
grammar are one pull request (choice 2498).

The compiler does not use it. The source of truth for the syntax is the compiler's own front end
(`interpreter/src/lexer.rs`, `interpreter/src/parser.rs`), and two checks hold the grammar to it
(choice 2499): every `.sg` file of the repository that the compiler parses must parse here too, and
so must every word of the language written as a name wherever the compiler takes it as one.

## What is here

| File | What it is |
|---|---|
| `grammar.js` | The grammar. Each conflict it declares says why it is there |
| `src/scanner.c` | The two things the generated lexer cannot do: the line end that ends a statement, and raw texts (`"""..."""`, `$"""..."""`) |
| `src/parser.c`, `src/grammar.json`, `src/node-types.json`, `src/tree_sitter/` | What `tree-sitter generate` writes from `grammar.js`. Kept in the repository: an editor builds the parser from `src/parser.c` at the revision it is given, and does not run the generator |
| `queries/highlights.scm` | Colours, with the capture names Zed's themes know |
| `queries/indents.scm`, `queries/brackets.scm`, `queries/outline.scm` | Indentation, bracket pairs and the outline, in the form Zed reads |
| `queries/overrides.scm`, `queries/textobjects.scm` | Two more that Zed reads: where a text and a comment are, and what a function, a class and a comment are to its Vim mode |
| `queries/locals.scm` | Where a name is declared and used, for `tree-sitter highlight` and the editors that read it |
| `test/corpus/*.txt` | A piece of SG and the tree it must give, for every form of the language |
| `test/highlight/highlights.sg` | Lines of SG and the capture each part takes. A `.sg` file of the repository like any other, so it is kept as `sg fmt` lays it out: a comment stands at the indentation of the code around it, which is why a line that opens a block takes no comments there |
| `check-corpus.js` | The check against the compiler, over the files of the repository |
| `check-words.js` | The check against the compiler, over the words that are also names |
| `check-lib.js` | What the two share |
| `verify-cli.js`, `cli-checksums.json` | The check that the `tree-sitter` program is the pinned one |

There is no `injections.scm`: a value inside `$"..."` is parsed by the grammar itself, so nothing
is handed to another parser.

## Working on it

Node.js and a C compiler are needed, and for the check against the compiler `sg` built for release
(`cargo build --release` in `interpreter/`).

```sh
cd editors/tree-sitter-sg
npm ci                       # the tree-sitter CLI, at the version package-lock.json pins
node verify-cli.js           # the program npm fetched is the pinned one
npx tree-sitter generate     # grammar.js -> src/
npx tree-sitter test         # test/corpus and test/highlight
node check-corpus.js         # every .sg file of the repository, against the compiler
node check-words.js          # every word that is also a name, in every place a name stands
```

`npm run check` runs the five in that order. `npx tree-sitter parse file.sg` prints the tree of a
file, and `npx tree-sitter highlight file.sg` colours it in the terminal.

When the language changes:

1. Change `grammar.js` as the compiler's parser was changed, and `src/scanner.c` if the lexer's
   line-end rule or its raw texts changed.
2. Add the new form to a file of `test/corpus/`, with the tree it must give. `npx tree-sitter
   test --update` writes the tree the parser gives now; read it before keeping it.
3. `npx tree-sitter generate`, and commit `src/` with the grammar.
4. `npm run check`. The new tests of the language (`interpreter/tests/cases/ok_*.sg`) are part of
   the check as soon as they are in the repository.
5. A node that was renamed or taken away: the queries of `queries/` name nodes, and
   `check-corpus.js` fails for a query the grammar can no longer run.
6. A new word that is a name elsewhere is part of `check-words.js` once it has a token in the
   lexer, stands in `WORDS` of the parser or has a page in `website/words/`; a word with none of
   the three is added to `OTHER_WORDS` there, and a new place a name can stand to `PLACES`.

## The checks against the compiler

`check-corpus.js` takes every tracked `.sg` file (`git ls-files '*.sg'`: the library, the
packages, the trials, the examples, the benches, the tests) and asks the compiler whether it
parses: `sg fmt -` lays out what it reads on its standard input, and for that it lexes and parses
that one file without checking it. It ends with 0 for a file that parses and with 1 for one that
does not. A file the compiler parses must give a tree without an `ERROR` or a `MISSING` node here.
So the tests of type errors, which parse, are part of the check, and the tests of syntax errors
are left out by the compiler's own answer, not by a list.

The check also fails for a query that this grammar cannot run, and when tree-sitter parsed fewer
files than it was given.

`check-words.js` is for what those files seldom do. Many words of SG are words only where they
stand, and a grammar reads a word as a keyword more easily than the compiler does. The check
writes every word (those with a token in the lexer, those of `WORDS` in the parser, those with a
page in `website/words/`, and a few it lists itself) in every place a name can stand (a variable,
a parameter, a field, a function, a label, the value of a `match`, about seventy of them), one
small file for each. The compiler says which of them parse, and those must parse here: `var from
= 1` and `long as = 2` do, `var if = 1` does not and is left out.

Neither check compares trees with the compiler's. The tests of `test/corpus/` hold the shape of
the tree, form by form.

## How the grammar follows the compiler

- **Line ends.** A line end ends a statement. The compiler's lexer drops it inside `( )` and
  `[ ]`, after a token that cannot end a statement, and when the next line starts with a dot.
  Here the line end is a token the grammar asks for only where a statement, a member or an arm
  can end; inside brackets and after an operator it is never asked for, and stays white space.
  The scanner adds the one rule that looks ahead: no line end is given when the next line that
  holds anything starts with `.` (and not with `..`).
- **Types and values.** `a < b` and `List<int>`, `xs[i]` and `Point[4]`, `a * b` and `Node* p`,
  `c ? a : b` and `Node? n`, `(x) - y` and `(Block)code`, `if ready {` and `Point { x = 1 }`: the
  compiler reads ahead to tell them apart. The grammar follows both readings until one fails
  (the `conflicts` of `grammar.js`).
- **Words that are names.** `from`, `when`, `with`, `as`, `select`, `vector`, `test`, `alias`,
  the names of the number types and others are words of the language only where they stand, and
  names elsewhere (`var from = 1`, `long as = 2`, `int double(int x)`). They are read as the
  compiler reads them.

Where the tree is not what the compiler builds:

- The grammar takes more than the compiler: a file with a syntax error may parse here (any
  expression is a statement, `{` may start a line). An editor needs a tree for what is being
  typed; the compiler says what is wrong with it.
- A name of a number type is a `primitive_type` node wherever it stands, also where it is a
  variable (`var long = 1`) or a function (`double(5)`, where it is an `identifier`).
- `long[4]` standing alone is an `index_expression`, as it is to the compiler's parser: only the
  checker knows that `long` is a type there. With items or arguments after it (`int[3] { 1, 2, 3
  }`, `byte[16](0)`) it is an `array_expression`.
- `int[3][4]` nests as it is written: an `array_type` of 4 whose element is the `array_type` of 3.
- `read a ?? b as f { }`: the value of an `as` block is the borrow as written, so with an
  operator after it the tree groups `read a` first, where the compiler lends all of `a ?? b`.

## Colours

The captures are those of Zed's themes (<https://zed.dev/docs/extensions/languages>). A name in
PascalCase is captured as a type wherever it stands: types, variants, consts and statics are
written so and nothing else is (`sg fmt` holds the rule), and where such a name is used the grammar
cannot tell which of them it is. The TextMate grammar of `editors/vscode` does the same. A finer
class only where a name is declared (a variant, a const) would colour the declaration unlike its
uses, so none is given (choice 2500).

## The tree-sitter CLI

`package.json` pins `tree-sitter-cli` to an exact version and `package-lock.json` its hash. The
npm package is a small script that downloads the program itself from tree-sitter's release on
GitHub when it is installed, so `cli-checksums.json` keeps the hash of the program for each
system and `node verify-cli.js` compares it. CI runs no script of the package at all: after `npm
ci --ignore-scripts`, `node verify-cli.js --install` downloads the program itself and keeps it
only when its hash is the pinned one. After a change of the version (`npm install
--save-exact --save-dev tree-sitter-cli@x.y.z`), `node verify-cli.js --update` downloads the
release for each system, checks each file against the digest GitHub lists for it, and writes the
hashes; then `npx tree-sitter generate` again, since a new version may write `src/` differently.
