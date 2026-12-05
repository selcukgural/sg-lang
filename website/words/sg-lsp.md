---
name: sg lsp
kind: command
summary: The language server an editor starts: the mistakes of a program as you type, fixes applied with one click, what the name under the cursor is and where it is declared, the places it is used and renaming it, what may be written at the cursor, the parameters of the call it is in, the names coloured by what they mean, the parts of a file that fold, the types of variables, the names of every program, lenses that run the program and its tests and count the places of names, the calls into a function and out of it, the types that say an interface, the outline of a file, and the file laid out as sg fmt lays it out.
see: sg, sg help, sg fmt, sg emit-c, sg test, use
learn: ../docs/learn/book/14-building.md#the-editor
---

## Forms

| Form | What it is |
|---|---|
| `sg lsp` | the language server, talking to the editor on its standard input and output |
| `sg lsp --stdio` | the same: the word some clients add, such as VS Code's library of language clients |
| `"sg.path": "/path/to/sg"` | the setting of the VS Code extension that names the `sg` it starts; empty, `sg` on the `PATH` |
| `"lsp": {"sg": {"binary": {...}}}` | the setting of Zed that names the `sg` its extension starts, by its `path` and `"arguments": ["lsp"]`; without it, `sg` on the `PATH` |
| `sg lsp --help` | prints this page |

## What it means

`sg lsp` is the language server of SG, in `sg` itself. An editor starts it with no other word, or with `--stdio`,
which names the only way it talks, and talks to it in
the Language Server Protocol: messages of JSON-RPC, each after a header `Content-Length: n` and an empty line,
on the server's standard input and output. A person does not run it; the editor does, for the files that end
in `.sg`. The extension for VS Code in the repository (`editors/vscode`) starts it, with the colours of SG,
and so does the one for Zed (`editors/zed`);
any editor that speaks the protocol can start it the same way.

As a file is written, the server shows what is wrong in the program the file belongs to, each error with its
notes and its hint, and a link to a second place when the error names one. It checks only; the program is not run. It checks 300
ms after the last change, so a burst of typing is checked once, and it reads what the editor holds and has not
saved in place of the file on the disk. A file belongs to the program of the nearest folder above it that has a
`main.sg`, looked for up to 32 folders. When a folder whose `sg.project` has a `package` line comes first, the
file is checked with that package: the files beside it and the modules they use, not the programs of its tests.
Without either, the file is a program of its own with its modules in the folders beside it, as `sg file.sg`
reads it. A file of the sources of the language's own module, in a folder named `std` that holds a file of each
name of the module, as `interpreter/src/std` of the repository of SG does, is checked with the whole module, as
`sg` reads it: what only the module may call is allowed there. The `test` blocks are checked too, so a file of tests needs no `main`.
A program of a folder is read with every module of the folder, also one that no file names yet, and with the
tests of the files of its modules, as `sg test` reads the folder: a file that is being written is checked before
anything uses it. A file that is a program of its own by where it lies, and that a program with a file open
reads as one of its modules, is checked in that program and not alone.
A file that has no path yet, one the editor calls `untitled:`, is not checked.

The first error of each function, method and `test` block is shown, as `sg` tells them: what a body means
depends on what is declared and on no other body, so none of them is there because of another. What follows an
error in the same body is shown once that one is put right, and an error in what is declared is shown alone.
A file whose syntax is wrong is read to its end: the first error of each declaration and of each method is shown,
and while there is one, only those. A line that went wrong is passed over with the lines written further right
than it, so what comes after is read as the next statement, member or declaration; a `(` or a `{` left open is
closed by the next line written no further right than the line that opened it. An error in another file of the
program is shown in that file, open in the editor or not. At most 1,000 errors are shown in a file and 10,000 in a
program; a file with more shows how many more at its start.

A hint whose code is certain is a fix: the editor offers it as a quick fix, and one click writes it. Those are a
conversion, `(int)seats`; `.clone()` of a text that is only borrowed; `_ = ` before a value dropped on purpose;
a missing `use`; and the hints of the syntax that name what to write, such as `count += 1` for `count++`, `&&`
for `and`, `5.0` for `5.` and `}}` for a `}` alone in a text with `{ }`; and the hints of the checker that name the
code for the place of the mistake, such as `read names` for a list given where a borrow goes, `count != 0` for a
number written as a condition, `x.isNaN()` for `x == double.NaN`, `await` before a call that is awaited where it
is written, and `readText` for `readAll`; and the hints whose code goes in another place: `Point : IEquatable` in
the definition of a type that lacks it, `ref` for the `read` of a parameter through which a value is changed, the
`from` a function that returns a borrow leaves out, and the async version of a call that holds the thread, `await
File.readTextAsync(read path)`. A hint that is an example, or that names two ways, stays a hint. A name that is not known, with one near
it, comes with that one as a quick fix too, `sg: did you mean `total`?`: a guess, which the editor never makes
on its own. The fixes are those of the text the editor holds: asked for while a change waits to be
checked, the server checks first and then answers. A request the editor takes back (`$/cancelRequest`) before
the server reaches it gets the error `-32800`, and one whose text has changed since it was asked gets `-32801`;
an editor asks again by itself.

With the cursor on a name, the editor can ask what it is, and the server answers with the line of SG that tells
of it: `int half(int value)` for a function, `read string name` for a parameter, `Shape.Circle(int radius)`
for a variant, `alias Count = int`, `const int Limit`, `module tools`, and under it the `//` lines written right
above the declaration, with no empty line between, as text. Over a method or a function of a type of the
language (`text.length()`, `File.readText`), the answer is its line of the library: the signature, what it does,
and a link to its page. Where the cursor is on no name, the answer is the type of the smallest expression there. It can ask where the name is defined or where it is declared, which in SG
are one place, and gets the place of the name in its file: a file of the program, open or not, a file of a
module, or a file of a package, in its folder or in the cache; a function or a type of C, its line of the
`extern` block. And it can ask where the type of what is under the cursor is declared: the struct, the union or the
enum of a variable, of `this`, of an expression; the alias, when the variable was declared with one. A name the
language's own module declares (`Path.join`) is in a copy of its file, written once into the cache, in a folder
named by the SHA-256 of the texts, and made read only; an editor that opens it shows no mistake in it. A number,
a text and the other types of the language have no place to go to: such a request is answered with `null`.

The editor can ask for the outline of a file: what it declares outside every body, in the order it is written,
each from its first word to its last character, each type with its fields, variants and methods inside it.
VS Code shows it as the Outline view and the breadcrumbs.

The editor can ask for every place the name under the cursor is written with the meaning it has there: in each
file of the program, open or not, of its modules and packages, and in the language's own module; the declaration
is one of them unless the editor leaves it out. It can ask for those of the file alone, which it marks while the
cursor is on the name.

A name the program declares can be renamed: the server gives the edits of every place the program writes it, in
the files of the program and of its `local` packages, open or not. It checks the program again with the edits
made, and gives them only when nothing is wrong and every name of those files means what it meant; otherwise
the editor is told why, and nothing changes. So a new name that another name already has where it is used is
refused: `` `places` is already declared in this scope ``. A rename is made only from a check of the texts the
editor has now that found nothing wrong. A name of the language's own module or of a package of the cache, a
module, a word of the language, `this`, `_`, `main`, a name C knows (of an `extern` block, or a function written
`export`) and a method the language calls by its name (`format`, `equals`, `hash`, `compare`, `clone`,
`dispose`, `close`, `create`) are not renamed, and no method is renamed to one of those. A method an interface
of the program declares is renamed with the methods the types that have the interface write for it, from any
of them; an interface is renamed only to a name with its `I`, and a type never to one. A name written against
the naming rule has a quick fix that renames it as the rule writes it, everywhere the program writes it; and
when the file or the program has more such names, one that renames all of them, leaving out each whose new name
is taken. An editor that asks for the edit of an action only once it is chosen (`codeAction/resolve`) gets it
then; another gets each with the action, and no action whose rename cannot be made.

These are answered from the last check, so they are there while a function has a mistake: each body is read as
far as its first, and what stands before it is known. While the syntax is wrong, what could be read is checked
for them, the line that went wrong left out. While a declaration is wrong, the check tells of that alone, and the
program is checked again without the part it is in (a method, a field, a variant, the declaration), for what
the editor shows of the names. When a mistake is found before the check (a file of `embed` that is not there),
a name is answered from the last check that read, at the place it
has now, where its text and the letter on each side of it are as they were, and not answered where it touches
what has changed. The places of a name are answered so too; a rename is not.

The editor can ask what may be written at the cursor, as a name is typed and after a dot. The server checks the
text the editor holds again, with a name no program writes in the place of the word the cursor is in, and offers
what the check sees there; the line is closed first as an editor that closes what is opened would have closed it,
so `print(point.` reads. After a dot it offers the fields and the methods of the value in front, of another module
only those that are public; the variants and the functions of a type named there; the public names of a module; and
the members of a type of the language, from the rows of its page. Where a name stands alone, the variables and the
parameters seen there come first, the innermost first; then the names the file sees, those of its own module before
the others; then the functions, the types and the words of the language. After `use`, the modules: those of the
program, its packages, and the folders beside it that hold code. Nothing is offered in a comment, a text or a
number, right after the `.` of a number (`1.`, a fraction being written), nor where a name is being declared. Each
item is only the name, written over the part of the word before the cursor, with what it is (`int row`, `Seat
seat`) and the comment above its declaration or its line of the library. What the language makes for a struct, a
union or an enum of the program is offered by what it says it is (`clone` of an `IClonable` one, `fromValue` of an
enum with numbers), with the line of the library of every struct, union or enum; and `take` of a `T?`, `replace`,
and `makeUnique` of a `shared T`. After `where T :`, and after the `:` in the head of a type or of an interface,
it offers interfaces, those of the language and those of the program the file sees, and nothing else; the head
of an enum, which may write the type of its numbers there, is offered the rest too. A name in the value of a
`const` is not offered.

The editor can ask for the parameters of the call the cursor is in, as `(` and `,` are typed. The server finds
the `(` the cursor is in from what is written before it, and counts the commas of the call itself, not those of
a call, a list or a text inside it; to know what is called, it checks the text again as for what may be written
there, so a call being written, with too few arguments yet, is known. The answer is the line that declares what
is called, a function, a method or a variant, with the comment above it; for a member of a type of the language,
each way its page writes it, with what it does and a link to the page. The parameter being written is the one
after as many commas: the editor marks it. A `this` is not a parameter there, since the call does not write it
in the parentheses. `print` and the other functions of the language show their line of the library too. A call
the language does for a type is shown as the type written: `File.exists(path)` with the line of `File`, even
though another function does the work. In brackets, in braces and in parentheses with no name in front,
nothing is shown; nor in the value of a `const`.

The editor can ask for the colours of the names of a file, which it shows over those of its grammar. The server
gives each name the last check knew, with what it is in the words of the protocol: a module is a `namespace`, an
alias a `type`, a struct a `struct`, a union or an enum an `enum` and its variant an `enumMember`, an interface of
the program an `interface`, a field a `property`, then `function`, `method`, `parameter`, and `variable` for a
variable, a `static` and a variable of C.
What is said of a name besides: `declaration` where it is declared, `readonly` for a const, `static` for a `static`
and a method that takes no `this`, and `defaultLibrary` for what the language has (`print`, `List.add`). The words
of the language, `this` among them, the numbers and the texts keep the colours of the grammar, and so do a type of
the language (`int`, `File`) and an interface of the language named after `:`. In a text changed since the check, each name is
placed where it is now, and one a change touches is left out until the next check.

The editor can ask which parts of a file fold. The server reads them from the tokens of the text it has, at once
while a check runs and with no check, so a file with a mistake folds too: what is between brackets that open and close on different lines, a
raw text over lines, lines of comments one after the other, and `use` lines one after the other. A part ends on
the line before its closing bracket when that bracket starts its line, so the `}` stays in sight.

The editor can ask for the types it shows where none is written. The server gives the type of each variable
declared with `var` right after the word, where SG writes a type (`var ‹int› count = 3`), and that of the
variable of a `for` loop after `for`; never after the name, where `:` tells what a type is, and no names of
parameters at a call, since SG has none. Only a type a program may write as it is shown is given: not the text
`$"..."` makes, an entry of a map, what goes over a text, or a type of the language whose name the program has
given a type of its own. A variable that borrows is shown with its word (`read string`). In a text changed since
the check, a type is placed where its name is now, and a name a change touches, or that no longer has `var` or
`for` before it, has none.

The editor can ask for the declarations of every program the server has checked, the programs of the files open,
by a few letters: those whose names hold them in their order, whatever their case, with no parameters and no
variables; a member named with its type (`Point.sum`), and the module of a file beside it. An empty query gives
what the programs and their `local` packages declare; a query that is not empty, what the language's own module
(the files of it a program reads) and the packages of the cache declare too. No more than 200 are given, a name
that starts with the letters first.

The editor can ask for the lenses of a file, what it shows above a line and does when it is clicked. Above `main`
one runs the program (`sg.run`), and above each test one runs that test and, above the first test of a file, one
runs every test of the program (`sg.test`, which runs `sg test <program> --only "name"`): each gives the
program, a folder or a file as `sg` reads it, and the folder it is run from. Only a file of the program has
them, not one of a package or of the language's own module. Above each declaration of the top of a file but
`main`, and above each method, one tells how many places write its name, its declaration left out
(`sg.showReferences`, with the file and the place of the name). The places are counted in the newest check that
found nothing wrong, since one that found a mistake may have stopped a body before a name; each lens is placed
where its name is now, and one whose name has changed is left out. The commands are the editor's: the extension
for VS Code runs the program in a terminal of the editor, in a workspace it trusts, and lists the places. An
editor that says it fetches the lenses again (`workspace/codeLens/refresh`) is told to after each check, since a
change of another file moves the counts; its answer needs nothing more.

The editor can ask for the calls of a function, a method or a function of C, from its name where it is declared
or written (`textDocument/prepareCallHierarchy`): the server gives it as an item, a method named with its type
(`Point.twice`), with its signature, the range of the whole declaration and that of its name. Asked for the
calls into an item (`callHierarchy/incomingCalls`), it gives each function, method or test that writes the name
in its body, once, with the places it writes it; a name taken as a `Func` counts as a call, and a place outside
every body, as the value of a `static`, is given under the declaration it is in. Asked for the calls out of one
(`callHierarchy/outgoingCalls`), it gives the functions and methods the body writes the names of, in the
program, its packages and the language's own module, in the order of their first calls; what no file declares,
as `print`, is left out. An item is found again by the place of its name, and the places are those of the text
the editor has now.

The editor can ask where the name under the cursor is made real (`textDocument/implementation`). From an interface
of the language after `:` in the head of a type (`struct Point : IEquatable`), the server goes to the structs,
unions and enums of the program and its packages that say it. From a method an interface asks for (`format`,
`equals`, `hash`, `compare`, `clone`, `dispose`, `close`), of a type that says that interface, or one the language
makes for it, it goes to the methods of that name of those types, or to the type where the language makes the
method. From an interface of the program, wherever it is named, it goes to the types that have it, by naming it
or an interface over it; and from a method it declares, to the methods those types write for it. From anything
else, nowhere.

The editor can ask for a file to be laid out, the whole of it or the lines picked, and the server answers with
what `sg fmt` would write, with the settings of the `sg.format` above the file: an edit for each run of lines
that changes, whole lines, and none for a line that stays, so the cursor and what the editor marks on the other
lines stay where they are. With `removeUnusedUses yes`, a `use` that brings no name goes when the last check
of the text found it, and stays when the text changed since; laying out checks nothing again. A text that does not parse is answered with an
error, and nothing changes. An `sg.format` open in the editor is read as it is written, and each line of it that
cannot be taken is shown as a warning on that line, up to 100 of them and one that says the rest is not read;
one of more than 64 KB is a single warning, as `sg fmt` reads none of it. A name written against the naming rule is a warning on the
name, with the name it would be, as `sg fmt` tells of it.

The packages of the program are read from the cache, as `sg add` and the lock left them. The server fetches
nothing: a package that is not in the cache is an error in the editor, and running the program, `sg main.sg`, fetches it.
A file of a package in the cache is the code of a library: opened in the editor it is no program, and nothing is
shown in it. What is wrong in such a file, as `unsafe` the program does not allow, is shown at the top of the
program's file, with the place in the package as a link.

It says it counts the columns of a line in UTF-16, as the protocol does by default; that each change sends the
whole text; that it wants to know when a file is opened, closed and saved; that it gives quick fixes; that
it lays out a file and lines of one, and makes the edit of a quick fix when it is chosen; that it tells what a
name is, where it is defined and declared (the same place) and where its type is; that it finds the places of a name, marks them, and
renames it, telling first what is renamed; that it offers what may be written at the cursor, asked again
after a `.`, with each item whole; that it shows the parameters of a call, asked after `(` and `,` and again
after `)`; that it colours the names of a whole file, with the kinds and what may be said of them, in that order;
that it tells the parts that fold; that it shows the types of variables; that it gives lenses, whole; that it shows the calls
into a function and out of it; that it goes to the implementation; and that it finds the names of every program. A
header line takes at most 8 KB and a message at most 64 MB; a `Content-Length` past that, or one too long for a
number, is told as a message too large. The exit code is 0 when the editor asked to
`shutdown` and then to `exit`, and 1 when the input ends before that or a message cannot be read, which is
written on the standard error after `sg lsp:`.

## Examples

### In VS Code

```json title="settings.json"
{
    "sg.path": "/home/ada/sg-lang/interpreter/target/release/sg"
}
```

The extension starts `sg lsp` from the `sg` on the `PATH`; `sg.path` names another, such as one built from the
repository. A folder that VS Code does not trust cannot set it, so a folder cannot choose the program the editor
runs, and its lenses run no program, since its code would run. How to install the extension is in [Install](../docs/learn/install.md#an-editor). Another editor is told
the same three things: the command `sg lsp`, the files `*.sg`, and the language `sg`.

### In Zed

```json
{
    "lsp": {
        "sg": {
            "binary": {
                "path": "/home/ada/sg-lang/interpreter/target/release/sg",
                "arguments": ["lsp"]
            }
        }
    },
    "languages": {
        "SG": { "format_on_save": "on" }
    }
}
```

The extension for Zed starts `sg lsp` from the `sg` on the `PATH` of the project too. With a `path` in its
settings Zed starts that program itself, with the arguments written beside it and no other, so `lsp` is written
there. Zed lays a file out through the server (`editor: format`); `format_on_save` does it on each save.

### A session, as an editor holds it

```text title="talk/frame.sh"
# Sends each line of the file as a message, with the header the protocol puts before it.
# An empty line waits a second, so that the server checks what it was given.
while IFS= read -r line; do
    if [ -z "$line" ]; then
        sleep 1
    else
        printf 'Content-Length: %d\r\n\r\n%s' "${#line}" "$line"
    fi
done < "$1"
```

```text title="talk/session.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    long seats = 120\n    print(half(seats))\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/codeAction","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"range":{"start":{"line":6,"character":0},"end":{"line":6,"character":0}},"context":{"diagnostics":[]}}}

{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","version":2},"contentChanges":[{"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    long seats = 120\n    print(half((int)seats))\n}\n"}]}}

{"jsonrpc":"2.0","id":3,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh session.txt | sg lsp > replies.txt; echo $?
0
$ grep -o '"capabilities":.*},"serverInfo"' replies.txt | sed 's/,"serverInfo"$//'
"capabilities":{"positionEncoding":"utf-16","textDocumentSync":{"openClose":true,"change":1,"save":true},"codeActionProvider":{"codeActionKinds":["quickfix"],"resolveProvider":true},"documentFormattingProvider":true,"documentRangeFormattingProvider":true,"hoverProvider":true,"definitionProvider":true,"declarationProvider":true,"implementationProvider":true,"callHierarchyProvider":true,"typeDefinitionProvider":true,"documentSymbolProvider":true,"referencesProvider":true,"documentHighlightProvider":true,"renameProvider":{"prepareProvider":true},"completionProvider":{"triggerCharacters":["."],"resolveProvider":false},"signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":[")"]},"semanticTokensProvider":{"legend":{"tokenTypes":["namespace","type","struct","enum","enumMember","property","function","method","parameter","variable","typeParameter","interface"],"tokenModifiers":["declaration","readonly","static","defaultLibrary"]},"full":true,"range":false},"foldingRangeProvider":true,"inlayHintProvider":true,"codeLensProvider":{"resolveProvider":false},"workspaceSymbolProvider":true}
$ tr -d '\r' < replies.txt | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,'
{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///home/ada/seats/main.sg","diagnostics":[{"range":{"start":{"line":6,"character":15},"end":{"line":6,"character":20}},"severity":1,"source":"sg","message":"expected `int`, found `long`\nhint: convert with `(int)seats`; a value that does not fit panics, or is cut to size in a release build"}]}}
{"jsonrpc":"2.0","id":2,"result":[{"title":"sg: convert with `(int)seats`; a value that does not fit panics, or is cut to size in a release build","kind":"quickfix","diagnostics":[{"range":{"start":{"line":6,"character":15},"end":{"line":6,"character":20}},"severity":1,"source":"sg","message":"expected `int`, found `long`\nhint: convert with `(int)seats`; a value that does not fit panics, or is cut to size in a release build"}],"isPreferred":true,"edit":{"changes":{"file:///home/ada/seats/main.sg":[{"range":{"start":{"line":6,"character":15},"end":{"line":6,"character":20}},"newText":"(int)seats"}]}}}]}
{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///home/ada/seats/main.sg","diagnostics":[]}}
{"jsonrpc":"2.0","id":3,"result":null}
```

This is what an editor and the server say while a file is opened, fixed and checked again. `frame.sh` writes the
messages of `session.txt` as the editor sends them, and the server's replies go to `replies.txt`; the last
command puts each reply on a line of its own, without its header. The file need not be on the disk: the
server reads the text the editor sent.

The reply to `initialize` (left out above, since it also names the version of `sg`) gives what the server
does. A second after the file is opened, it is checked, and the error comes as a diagnostic: lines and columns
count from 0, so line 6, columns 15 to 20, is `seats` on the seventh line. Asked for the actions on that line,
the server gives the hint as a quick fix whose edit writes `(int)seats` there; the editor applies it and sends
the new text, which is checked again and has no error, so the list of diagnostics is empty. (The empty line
after the request lets its reply come before the change: a request about a text that has changed since is
refused, with `-32801`.) After `shutdown`
and `exit` the server ends with 0.

### What the name under the cursor is

```text title="talk/look.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    int seats = 120\n    print(half(seats))\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":6,"character":11}}}
{"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":6,"character":11}}}
{"jsonrpc":"2.0","id":4,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":6,"character":16}}}
{"jsonrpc":"2.0","id":5,"method":"textDocument/typeDefinition","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":6,"character":16}}}

{"jsonrpc":"2.0","id":6,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh look.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,'
{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///home/ada/seats/main.sg","diagnostics":[]}}
{"jsonrpc":"2.0","id":2,"result":{"contents":{"kind":"markdown","value":"```sg\nint half(int value)\n```"},"range":{"start":{"line":6,"character":10},"end":{"line":6,"character":14}}}}
{"jsonrpc":"2.0","id":3,"result":{"uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":0,"character":4},"end":{"line":0,"character":8}}}}
{"jsonrpc":"2.0","id":4,"result":{"contents":{"kind":"markdown","value":"```sg\nint seats\n```"},"range":{"start":{"line":6,"character":15},"end":{"line":6,"character":20}}}}
{"jsonrpc":"2.0","id":5,"result":null}
{"jsonrpc":"2.0","id":6,"result":null}
```

The program is right, so the first reply is an empty list of diagnostics. The cursor is then put on the seventh
line, `print(half(seats))`, at column 11, inside `half`. Asked what is there (`hover`), the server answers with
the head of the function in a block of SG, and with the range of the name, columns 10 to 14, which the editor
marks. Asked where it is declared (`definition`), it answers with the file and the place of the name `half` on
the first line. At column 16 the cursor is on `seats`, a variable of `int`: the editor shows `int seats`. Asked
where the type of `seats` is declared (`typeDefinition`), the server answers `null`: `int` is the language's
own, and has no file to go to.

### Renaming a name

```text title="talk/rename.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    int seats = 120\n    int places = 3\n    print(half(seats) + places)\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/references","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":7,"character":16},"context":{"includeDeclaration":true}}}
{"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":7,"character":16},"newName":"places"}}
{"jsonrpc":"2.0","id":4,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":7,"character":16},"newName":"guests"}}
{"jsonrpc":"2.0","id":5,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":7,"character":4},"newName":"show"}}

{"jsonrpc":"2.0","id":6,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh rename.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,'
{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///home/ada/seats/main.sg","diagnostics":[]}}
{"jsonrpc":"2.0","id":2,"result":[{"uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":5,"character":8},"end":{"line":5,"character":13}}},{"uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":7,"character":15},"end":{"line":7,"character":20}}}]}
{"jsonrpc":"2.0","id":3,"error":{"code":-32803,"message":"after the rename the program would not check: `places` is already declared in this scope (/home/ada/seats/main.sg:7)"}}
{"jsonrpc":"2.0","id":4,"result":{"changes":{"file:///home/ada/seats/main.sg":[{"range":{"start":{"line":5,"character":8},"end":{"line":5,"character":13}},"newText":"guests"},{"range":{"start":{"line":7,"character":15},"end":{"line":7,"character":20}},"newText":"guests"}]}}}
{"jsonrpc":"2.0","id":5,"error":{"code":-32803,"message":"`print` is of the language"}}
{"jsonrpc":"2.0","id":6,"result":null}
```

The program is right, so the first reply is an empty list of diagnostics. The cursor is on `seats` in the last
line but one (line 7, counted from 0). Asked where the name is used (`references`), the server answers with its
two places: where it is declared, on line 5, and where it is read. Asked to rename it to `places`, it refuses:
checked with that name, the program declares `places` twice, and the error tells where. Renamed to `guests`, the
answer is the edit of each place, which the editor makes. `print` is not renamed, and the error says why: it is
the language's.

### What may be written there

```text title="talk/offer.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"struct Seat {\n    int row\n    // Counted from the aisle.\n    int number\n}\n\nvoid main() {\n    var seat = Seat { row = 3, number = 12 }\n    print(seat.n)\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":8,"character":16}}}

{"jsonrpc":"2.0","id":3,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh offer.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":{"isIncomplete":false,"items":[{"label":"row","kind":5,"detail":"int row","sortText":"0row","textEdit":{"range":{"start":{"line":8,"character":15},"end":{"line":8,"character":16}},"newText":"row"}},{"label":"number","kind":5,"detail":"int number","sortText":"0number","textEdit":{"range":{"start":{"line":8,"character":15},"end":{"line":8,"character":16}},"newText":"number"},"documentation":{"kind":"markdown","value":"Counted from the aisle\\."}},{"label":"replace","kind":2,"detail":"T replace(ref this, T value)","sortText":"1replace","textEdit":{"range":{"start":{"line":8,"character":15},"end":{"line":8,"character":16}},"newText":"replace"},"documentation":{"kind":"markdown","value":"Puts value in the place\\, of a variable or a field\\, and gives the old one\n\n[`T` in the library](https://sg-lang.org/library/types#any-value)"}}]}}
{"jsonrpc":"2.0","id":3,"result":null}
```

The file is being written: the last line but one is `print(seat.n)`, with the cursor after the `n` (line 8,
column 16, counted from 0), and it does not check yet, so the diagnostics are left out above. Asked what may be
written there (`completion`), the server answers with the two fields of `Seat`, each with what it is: `kind` 5 is
a field in the protocol's words; then `replace`, which the language has for every variable and field, with its
line of the library (`kind` 2, a method). The text of each is only the name, written over the `n` already typed (columns
15 to 16), and the editor shows the ones that start with it. The comment above `number` goes with it, as markdown,
so its `.` is escaped. `sortText` keeps the members of the value before the language's own, and the variables of
a name alone before the names of the program.

### The parameters of a call

```text title="talk/call.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"// The seats each guest gets, rounded down.\nint perGuest(int seats, int guests) {\n    return seats / guests\n}\n\nvoid main() {\n    print(perGuest(120, )\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":6,"character":24}}}

{"jsonrpc":"2.0","id":3,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh call.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":{"signatures":[{"label":"int perGuest(int seats, int guests)","parameters":[{"label":"int seats"},{"label":"int guests"}],"documentation":{"kind":"markdown","value":"The seats each guest gets\\, rounded down\\."}}],"activeSignature":0,"activeParameter":1}}
{"jsonrpc":"2.0","id":3,"result":null}
```

The last line but one is being written, `print(perGuest(120, )`, with the cursor before its `)` (line 6, column 24,
counted from 0), so the file does not check and the diagnostics are left out above. Asked for the parameters of
the call there (`signatureHelp`), the server answers with the head of `perGuest` and the comment above it, and with
its two parameters; `activeParameter` 1 is the second, `int guests`, after one comma of the call. This editor
said nothing of what it reads, so each parameter is named by its text; an editor that says it reads places
(`labelOffsetSupport`) gets where each one is in the label, in UTF-16 units: `[13, 22]` for `int seats`.

### The colours of the names, and the parts that fold

```text title="talk/colours.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"const int Seats = 120\n\n// The seats each guest gets.\nint perGuest(int seats, int guests) {\n    return seats / guests\n}\n\nvoid main() {\n    print(perGuest(Seats, 8))\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"}}}

{"jsonrpc":"2.0","id":3,"method":"textDocument/foldingRange","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"}}}

{"jsonrpc":"2.0","id":4,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh colours.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":{"data":[0,10,5,9,3,3,4,8,6,1,0,13,5,8,1,0,11,6,8,1,1,11,5,8,0,0,8,6,8,0,3,5,4,6,1,1,4,5,6,8,0,6,8,6,0,0,9,5,9,2]}}
{"jsonrpc":"2.0","id":3,"result":[{"startLine":3,"endLine":4},{"startLine":7,"endLine":8}]}
{"jsonrpc":"2.0","id":4,"result":null}
```

The colours come as five numbers a name: the line from the name before, the column from the name before when
on the same line (in UTF-16 units), the length, the kind and the bits of what is said of it. The kinds and the
bits are those the reply to `initialize` names, in its order: kind 9 is `variable`, 8 `parameter`, 6
`function`; bit 1 is `declaration`, 2 `readonly`, 8 `defaultLibrary`. So `0,10,5,9,3` is `Seats` on line 0,
column 10, a `variable` that is declared there and `readonly`, a const; `3,4,8,6,1` is `perGuest` three lines
down, a function declared; then its two parameters, declared and then used; `main`; `print`, a function of the
language (8); `perGuest` called; and `Seats` used, `readonly` (2). `int`, `const`, `return` and `120` are not
among them: the grammar of the editor colours those. The parts that fold are the two bodies, each from the line
of its `{` to the line before its `}`; one line of comment folds nothing.
The parts that fold are found from the text, with no check, and answered at once, so their reply can come
before that of a request asked just before them; the empty line between the two asks keeps the order here.

### The types of variables, and the names of every program

```text title="talk/types.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"struct Table {\n    int seats\n}\n\nvoid main() {\n    var tables = List<Table>()\n    tables.add(Table { seats = 8 })\n    for table in tables {\n        var half = table.seats / 2\n        print(half)\n    }\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"range":{"start":{"line":0,"character":0},"end":{"line":12,"character":0}}}}
{"jsonrpc":"2.0","id":3,"method":"workspace/symbol","params":{"query":"tab"}}

{"jsonrpc":"2.0","id":4,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh types.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":[{"position":{"line":5,"character":8},"label":"List<Table>","kind":1,"paddingRight":true},{"position":{"line":7,"character":8},"label":"Table","kind":1,"paddingRight":true},{"position":{"line":8,"character":12},"label":"int","kind":1,"paddingRight":true}]}
{"jsonrpc":"2.0","id":3,"result":[{"name":"Table","kind":23,"location":{"uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":0,"character":7},"end":{"line":0,"character":12}}}},{"name":"Table.seats","kind":8,"location":{"uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":1,"character":8},"end":{"line":1,"character":13}}}}]}
{"jsonrpc":"2.0","id":4,"result":null}
```

The types (`inlayHint`) are those of the three variables declared with `var` or `for`, each at the column where
its name starts, so that the editor shows it right after the word, where SG writes a type: `var List<Table>
tables`, `for Table table`, `var int half`. Kind 1 is a type, and `paddingRight` puts a space between it and the
name. A variable declared with its type, `int seats = 8`, has none, and neither has one whose type a program
could not write as it is shown, such as the text `$"..."` makes or what `text.split(',')` gives. A variable that
borrows is shown with its word, `var ‹read string› first = names[0]`.

The names of every program (`workspace/symbol`) are the declarations of the programs the server has checked,
here the one of the file open, whose names hold the letters asked for in their order, whatever their case: `tab`
finds the struct `Table` (kind 23) and its field, named with its type, `Table.seats` (kind 8); the variable
`tables` is not one, since no parameter and no variable is. An empty query lists what the program and its
`local` packages declare; a query that is not empty finds what the language's own module and the packages of the
cache declare too. A name that starts with what is asked comes first, the shorter first, and no more than 200
are given.

### Lenses that run and count

```text title="talk/lenses.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    print(half(120))\n}\n\ntest \"half of an even number\" {\n    assert(half(8) == 4)\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/codeLens","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"}}}

{"jsonrpc":"2.0","id":3,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh lenses.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":[{"range":{"start":{"line":0,"character":4},"end":{"line":0,"character":8}},"command":{"title":"2 references","command":"sg.showReferences","arguments":["file:///home/ada/seats/main.sg",{"line":0,"character":4}]}},{"range":{"start":{"line":4,"character":5},"end":{"line":4,"character":9}},"command":{"title":"▶ Run","command":"sg.run","arguments":[{"program":"/home/ada/seats/main.sg","folder":"/home/ada/seats"}]}},{"range":{"start":{"line":8,"character":5},"end":{"line":8,"character":29}},"command":{"title":"▶ Run all tests","command":"sg.test","arguments":[{"program":"/home/ada/seats/main.sg","folder":"/home/ada/seats"}]}},{"range":{"start":{"line":8,"character":5},"end":{"line":8,"character":29}},"command":{"title":"▶ Run test","command":"sg.test","arguments":[{"program":"/home/ada/seats/main.sg","folder":"/home/ada/seats","test":"half of an even number"}]}}]}
{"jsonrpc":"2.0","id":3,"result":null}
```

Four lenses, each with the range of the name it is above and the command the editor runs when it is clicked.
`half` is written twice besides its declaration, in `main` and in the test, so its lens says `2 references`, and
gives the place of its name for the editor to ask for them. `main` has `▶ Run`, and the test, the first of the
file, `▶ Run all tests` and `▶ Run test`, its name given as the test command takes it after `--only`. The file
is not in a folder with a `main.sg`, so it is a program of its own: the program is the file, and the folder it is
run from is the one it is in.

### The calls of a function

```text title="talk/calls.txt"
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg","languageId":"sg","version":1,"text":"int half(int value) {\n    return value / 2\n}\n\nvoid main() {\n    print(half(120))\n}\n\ntest \"half of an even number\" {\n    assert(half(8) == 4)\n}\n"}}}

{"jsonrpc":"2.0","id":2,"method":"textDocument/prepareCallHierarchy","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":5,"character":11}}}
{"jsonrpc":"2.0","id":3,"method":"callHierarchy/incomingCalls","params":{"item":{"name":"half","kind":12,"detail":"int half(int value)","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},"selectionRange":{"start":{"line":0,"character":4},"end":{"line":0,"character":8}}}}}
{"jsonrpc":"2.0","id":4,"method":"callHierarchy/outgoingCalls","params":{"item":{"name":"main","kind":12,"detail":"void main()","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":4,"character":0},"end":{"line":6,"character":1}},"selectionRange":{"start":{"line":4,"character":5},"end":{"line":4,"character":9}}}}}

{"jsonrpc":"2.0","id":5,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh calls.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep . | grep -v '"id":1,' | grep -v publishDiagnostics
{"jsonrpc":"2.0","id":2,"result":[{"name":"half","kind":12,"detail":"int half(int value)","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},"selectionRange":{"start":{"line":0,"character":4},"end":{"line":0,"character":8}}}]}
{"jsonrpc":"2.0","id":3,"result":[{"from":{"name":"main","kind":12,"detail":"void main()","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":4,"character":0},"end":{"line":6,"character":1}},"selectionRange":{"start":{"line":4,"character":5},"end":{"line":4,"character":9}}},"fromRanges":[{"start":{"line":5,"character":10},"end":{"line":5,"character":14}}]},{"from":{"name":"test \"half of an even number\"","kind":12,"detail":"test","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":8,"character":0},"end":{"line":10,"character":1}},"selectionRange":{"start":{"line":8,"character":5},"end":{"line":8,"character":29}}},"fromRanges":[{"start":{"line":9,"character":11},"end":{"line":9,"character":15}}]}]}
{"jsonrpc":"2.0","id":4,"result":[{"to":{"name":"half","kind":12,"detail":"int half(int value)","uri":"file:///home/ada/seats/main.sg","range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},"selectionRange":{"start":{"line":0,"character":4},"end":{"line":0,"character":8}}},"fromRanges":[{"start":{"line":5,"character":10},"end":{"line":5,"character":14}}]}]}
{"jsonrpc":"2.0","id":5,"result":null}
```

The cursor on `half` where `main` calls it gives the item of `half`: its signature, the range of the whole
function and that of its name. The editor sends the item back to ask who calls it: `main` and the test, each with
the place of the call in it, the test named as it is written. Asked what `main` calls, the server gives `half`
once, with the place of the call; `print`, which no file declares, is not given.

### What it does not serve

```text title="talk/ask.txt"
{"jsonrpc":"2.0","id":1,"method":"textDocument/prepareTypeHierarchy","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"},"position":{"line":0,"character":4}}}
{"jsonrpc":"2.0","id":2,"method":"textDocument/documentLink","params":{"textDocument":{"uri":"file:///home/ada/seats/main.sg"}}}
{"jsonrpc":"2.0","method":"$/setTrace","params":{"value":"off"}}
this is not JSON
{"jsonrpc":"2.0","id":3,"method":"shutdown"}
{"jsonrpc":"2.0","method":"exit"}
```

```text
$ cd talk
$ sh frame.sh ask.txt | sg lsp | tr -d '\r' | sed 's/Content-Length: [0-9]*$//' | grep .
{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"`textDocument/prepareTypeHierarchy` is not served"}}
{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"`textDocument/documentLink` is not served"}}
{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"the message is not JSON"}}
{"jsonrpc":"2.0","id":3,"result":null}
```

A request the server does not serve is answered with an error, so the editor does not wait for it; a
notification it does not know, such as `$/setTrace`, gets no answer, as the protocol has it. A body that is not
JSON is answered with `-32700`, and the server goes on reading.

## Mistakes it tells

### A message without its header

```text
$ printf '{"jsonrpc":"2.0","id":1,"method":"initialize"}\r\n\r\n' | sg lsp; echo $?
sg lsp: a message without a Content-Length
1
$ cd talk
$ head -n 1 session.txt > first.txt
$ sh frame.sh first.txt | sg lsp > /dev/null; echo $?
1
```

The first line is read as a header, and a message has no body without `Content-Length`. A message that cannot
be read ends the server with 1, and what was wrong is written on the standard error. The input ending before
`shutdown` and `exit`, as when an editor is killed, ends it with 1 too, and says nothing.

### A length too large

```text
$ printf 'Content-Length: 99999999999999999999999\r\n\r\n{}' | sg lsp; echo $?
sg lsp: a message whose Content-Length, 99999999999999999999999, is more than 67108864 bytes
1
```

The length is read before the body, so a message larger than the server takes ends it before it waits for the
bytes. A length that is not a number at all is told as one: `` sg lsp: a Content-Length that is not a number of
bytes: `ten` ``.

### A word after `lsp`

```text
$ sg lsp --stdio --tcp > /dev/null 2>&1; echo $?
2
```

`sg lsp` talks only on its standard input and output, so it takes no word but `--stdio`, which says so and
which clients such as VS Code's add on their own. Any other word is a usage error: the usage of every command
is printed, and the server does not start.
