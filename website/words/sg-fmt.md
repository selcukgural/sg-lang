---
name: sg fmt
kind: command
summary: Lays out the files of a program as the sg.format above them says: the space at the start of a line and between tokens, empty lines, comments at the ends of lines, and the use lines; and tells of each name written against the naming rule.
see: sg, sg lsp, sg build, use
learn: ../docs/learn/book/14-building.md#laying-out-the-files
---

## Forms

| Form | What it is |
|---|---|
| `sg fmt` | lays out every `.sg` file in this folder and the folders inside it, and names each one it changed |
| `sg fmt file.sg folder ...` | the same for these files and folders |
| `sg fmt --check [file.sg \| folder]...` | changes nothing: names each file it would change, tells of each name against the naming rule, and ends with 1 when there is either |
| `sg fmt -` | lays out what comes on the standard input and writes it to the standard output, as an editor asks |
| `sg fmt --stdin-path file.sg -` | the same, for the text of `file.sg`: the `sg.format` above it, and its program for `removeUnusedUses` |
| `sg fmt --settings layout.format ...` | takes the settings from this file, not from the `sg.format` above each file |
| `sg fmt --init` | writes an `sg.format` here with every setting at its default and what it does |
| `sg fmt --settings-used file.sg` | each setting `file.sg` is laid out with, and the line of `sg.format` it comes from |
| `sg fmt --help` | prints this page |

## What it means

`sg fmt` lays out the files of SG. The lines are the author's: a line end ends a statement in SG, so a line is
never split and two are never joined, and there is no width a line is held to. What it changes is the space at
the start of each line, the space between two tokens, the empty lines, the column of a comment at the end of a
line, the order of `use` lines that follow each other, and, when asked, a `use` that brings no name, which goes. What a token
is written as never changes: a text, a number and a comment are copied as they are, and a text between three
quotes that goes over lines moves with its first line, which leaves its value as it was.

The settings are in a file named `sg.format`: one setting a line, a name and a value, and `//` starts a comment.
A file takes the nearest `sg.format` in its folder or above it, but not above a folder with an `sg.project`, so
a package keeps its own layout. With no `sg.format`, or for a setting it does not write, the default holds,
which is the layout of the language's own files.

| Setting | Values | Default |
|---|---|---|
| `indent` | spaces at each step in, `1` to `8`, or `tabs` | `4` |
| `continuationIndent` | steps further in for a line that goes on with a statement, `0` to `4` | `1` |
| `blankLines` | the most empty lines in a row, `0` to `5` | `1` |
| `blankAfterOpen` | an empty line may follow `{` and come before `}` | `no` |
| `lineEnd` | `lf` or `crlf` | `lf` |
| `spaceAroundOperators` | `a + b` or `a+b` | `yes` |
| `spaceInParens` | `f( a )` or `f(a)` | `no` |
| `spaceInBrackets` | `xs[ i ]` or `xs[i]` | `no` |
| `spaceInBraces` | `Point { x = 1 }` or `Point {x = 1}` | `yes` |
| `commentGap` | the fewest spaces before a comment at the end of a line, `1` to `8` | `2` |
| `alignComments` | comments at the ends of lines that follow each other start in one column | `yes` |
| `sortUses` | `use` lines that follow each other in the order of their names | `yes` |
| `removeUnusedUses` | a `use` that brings no name goes; it checks the program of each file | `no` |

A line of `sg.format` that cannot be taken, a name that is not a setting, a value it does not take or a setting
written twice, is a warning with the file and the line, on the standard error; that setting keeps its default
(a setting written twice, its first value) and every other line is taken. Past 100 warnings the lines after are
not read, and one more warning says so. A file that cannot be read, one of more than 64 KB, or one that is not
UTF-8, gives the defaults and says so. A warning does not change the exit code.

What is laid out how, whatever the settings: a block is one step in from the statement that opens it; what is
inside `(` or `[` left open at the end of a line is one step in from that line, and one more when the line that
closes it opens a block, so that the parameters of a function stand apart from its body. A line that goes on
with a statement, after a line that ends with an operator or that starts with `.`, is `continuationIndent`
steps further in, the same for every line that goes on. A comment that is the whole line is as far in as the
code around it. `=`, `=>` and the `?` and `:` of `c ? a : b` are always spaced; `-`, `!`, `~` and `^` before a
value, `.`, `..` and the signs of a type (`List<int>`, `int?`, `byte[16]`) never are: the `>` that closes a
type stands against the one before it, `List<List<int>>`, while the two `>` of a shift stay as they are. The
braces of an item of a list, `{ {"x", 10} }`, hold it tight. After a cast, `(long)count`, the space is the author's; `from` and `where` after the parameters of a function have a space in front of them. No empty line
starts or ends a file, and a file ends with one line end.

A `use` that brings no name stays unless `removeUnusedUses yes` is set; the editor shows it dimmed either way.
When it is set, such a `use` goes only when the program checks without an error, since what a `use` brings is
known only then; the program is the one `sg` would read the file in, with its `test` blocks and those of every
module of its folder, and a file of the language or of a package is left as it is. Checking the program of each
file is most of what a run over many files then costs (about ten times as long over the files of the
repository), so the first time it does, `sg fmt` says so on the standard error, once on the machine: a file in
the folder of the cache, the one packages are kept in, marks that it was said. The editor costs nothing more,
since it takes the check it made already to show errors.

`fmt` reads what it wrote again before it writes it: the tokens, the line ends and the comments must be those of
the file, but for the `use` lines that went, the order of those that were put in order and the line end at the
end, which is written whether the file had one or not. If they are not, that is a mistake in `sg fmt`; it is
told, and the file is left as it was. A file is written into a new file
beside it, with its permissions, which then takes its place, so a file is never half written; one that would not
change is not written. A file that does not parse is told with the place of the error, as `sg` tells it, and left
as it is, and the other files are laid out.

Folders are gone through with the folders inside them, but for those whose name starts with `.`, `target`, and
links, which are not followed; of what they hold, only files of the disk are read, so a pipe or a device named
`x.sg` is passed over, and one named on the command line cannot be read. A file of more than 16 MB is not read
either. The exit code is 0 when everything was laid out; 1 when a file could not be read,
parsed or written, or with `--check` when a file would change or a name is against the rule; and 2 for a word
`fmt` does not take.

The editor lays a file out through `sg lsp`, with the same settings: the whole file, or the lines picked. The
extension for VS Code makes `sg` the formatter of `.sg` files, so formatting on save works once the editor's
`editor.formatOnSave` is on. The extension for Zed lays out through `sg lsp` too, on each save once Zed's
`format_on_save` is on for the language `SG`.

`sg fmt` also tells of each name written against the naming rule of SG, on the standard error, with its file,
line and column and the name the rule writes:

| Named in | What |
|---|---|
| camelCase: `readLine`, `count` | functions, methods, parameters, variables, fields, and the names a pattern binds |
| PascalCase: `Point`, `MaxSize` | structs, unions, enums, variants, aliases, distinct types, consts and statics |
| `I` and PascalCase: `IShape` | interfaces |

`_` is a name only alone, for a value let go; it is not written inside a name or at its start. A word of
capitals is written as a word, `IoError` and `fromUtf8`, and `NaN` alone keeps its capitals; this one part of
the rule `sg fmt` does not look at, since names such as `pointXYZ` keep it.

One name is held by the compiler and not by `sg fmt`: only an interface starts with `I` and a capital letter,
and a type named so, or an interface named without it, is an error (see `interface`).

`sg fmt` never renames: a name is used in other files and other programs, so it says only what the name would
be. In an editor, `sg lsp` offers a quick fix that renames such a name everywhere the program writes it, or every
such name of the file or the program, and makes it only when the program still checks with the new names. `sg fmt` alone tells of the names and still lays the files out, and they do not change its exit code;
`sg fmt --check` ends with 1 for them, so a check in CI holds a program to the rule. The rule cannot be turned
off in `sg.format`. The names of an `extern` block, and the name of a function marked `export`, are C's and are
not looked at; the parameters of an exported function are. The compiler does not look at names at all: a
program is never refused for one. The editor shows each such name as a warning on it.

## Examples

### A file laid out

```sg file title="tidy/tools/tools.sg"
public int twice(int x) {
    return x * 2
}
```

```sg file title="tidy/notes/notes.sg"
public string note() {
    return "a note"
}
```

```sg file title="tidy/main.sg"
use tools
use notes

void main(){

  var total=0
    for i in 0..10 {
        total+=twice(i)+1 // twice each, and one
    }

  print( total ) // 100
}
```

```text
$ cd tidy
$ sg fmt --check; echo $?
main.sg
1
$ sg fmt
main.sg
$ sg fmt --check; echo $?
0
```

```sg nocheck title="tidy/main.sg, laid out"
use notes
use tools

void main() {
    var total = 0
    for i in 0..10 {
        total += twice(i) + 1  // twice each, and one
    }

    print(total)  // 100
}
```

`--check` names the file it would change and ends with 1, which is how a check before a commit or in CI fails.
`sg fmt` then lays it out: the `use` lines are in the order of their names; each line is as far in as its
block; the operators are spaced; the empty line after `{` went; and the comments at the ends of lines start two
spaces after the code. `use notes` brings no name: it stays, and the editor shows it dimmed; with
`removeUnusedUses yes` in an `sg.format` it would go. A second `sg fmt --check` finds nothing to change. The
files of the modules were laid out already.

### A layout of your own

```text title="tidy/sg.format"
indent 2
spaceAroundOperators no
alignComments no
```

```text
$ cd tidy
$ sg fmt
main.sg
notes/notes.sg
tools/tools.sg
$ sg fmt --settings-used main.sg | head -n 3
indent                2      sg.format:1
continuationIndent    1      default
blankLines            1      default
```

```sg nocheck title="tidy/main.sg, laid out again"
use notes
use tools

void main() {
  var total = 0
  for i in 0..10 {
    total += twice(i)+1  // twice each, and one
  }

  print(total)  // 100
}
```

The `sg.format` is above every file of the folder, so the modules are laid out with it too. Two spaces at each
step in, and no space around `+`; `=` and `+=` are spaced whatever the settings. With one comment at the end of
a line in a row, `alignComments` changes nothing here. `--settings-used` names where each setting comes from.
`sg fmt --init` writes an `sg.format` with all thirteen settings and their defaults, to change from there.

### As an editor asks

```text
$ printf 'void main(){\n  print(1+1)\n}\n' | sg fmt -
void main() {
    print(1 + 1)
}
```

The text comes on the standard input and the laid-out text goes to the standard output; nothing is written to a
file. Without `--stdin-path`, the text takes the `sg.format` of the current folder or above it, the defaults in
a folder with none, and no `use` goes. An editor that formats by running a program, as JetBrains' file
watchers do, runs `sg fmt --stdin-path {file} -`, so that the `sg.format` above the file is taken, and with
`removeUnusedUses yes` its `use` lines that bring nothing go.

## Mistakes it tells

### A setting written wrong

```text title="tidy/sg.format"
Indent 2
blankLines none
```

```text
$ cd tidy
$ sg fmt main.sg
warning: sg.format:1: there is no setting `Indent`: it is written `indent`
warning: sg.format:2: `none` is not a value of `blankLines`: the most empty lines in a row, 0 to 5; the default is kept
main.sg
```

Each line that cannot be taken is told with its line, and that setting keeps its default; the file is still
laid out, with every other line taken: here `indent` is the default again, so `main.sg` changes back to four
spaces. A file of settings is named from the current folder when it is inside it. A name is matched with its letters as written, so `Indent` is not
`indent`, and the warning says how it is written.

### A file that does not parse

```text
$ printf 'void main() {\n    print(\n}\n' > broken.sg
$ sg fmt broken.sg; echo $?
error: expected an expression, found `}`
  --> broken.sg:3:1
 3 | }
   | ^
1
```

A file is laid out only when it parses, since where a statement ends decides how far in a line is. The error is
told as `sg` tells it, the file is left as it was, and the exit code is 1; the other files named are still laid
out.
