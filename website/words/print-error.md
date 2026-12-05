---
name: printError
kind: keyword
summary: printError(x): writes a value and a line break to the standard error, and gives nothing.
see: print, Stderr, exit, panic, sg test
learn: ../docs/learn/book/01-getting-started.md#exit-codes-and-the-standard-error
---

## Forms

| Form | What it is |
|---|---|
| `printError(x)` | writes `x` and then `\n` to the standard error |
| `printError($"...")` | several values on one line |
| `Stderr.write(x)` | writes `x` with no line break, and gives a `Result` |

## What it means

`printError` writes as [`print`](print.md) does, the same values in the same way, with a line break after
each, to the standard error instead of the standard output. The standard output is for what the program
makes, which another program may read: `program > out.txt`, `program | sort`. The standard error is for what
a person should read, a message or a warning, so that it does not mix into that output and still shows on the
terminal when the output goes to a file.

What `print` wrote before goes out first, so on a terminal the two come in the order they were written. A
line of `printError` is one write of the system, however long: lines that several programs add to one file do
not mix.

It gives nothing: there is no one left to tell that the standard error could not be written. If what reads it
has gone, the program ends by the signal `SIGPIPE` on Linux and macOS, as `print` does; on Windows the line is
lost. A program that must see such an error writes to `Stderr`, whose every write gives a `Result`.

In a test, what `printError` writes is kept, and shown under the test's `FAIL` line if the test fails; when
it passes, nothing of it is shown.

`printError` is a function of the language: a function, a static or a const of the program cannot be named
`printError`.

## Examples

### A message beside the output

```sg file title="greet/greet.sg"
void main(List<string> args) {
    if args.length() == 0 {
        printError("usage: greet <name>")
        exit(2)
    }
    print($"Hello, {args[0]}")
    printError("one greeting written")
}
```

```text
$ cd greet
$ sg greet.sg Ada
Hello, Ada
one greeting written
$ sg greet.sg Ada > out.txt
one greeting written
$ cat out.txt
Hello, Ada
$ sg greet.sg; echo "exit code $?"
usage: greet <name>
exit code 2
```

The output goes to the file and the message stays on the terminal. The usage line goes to the standard error
too, and the exit code tells a script that the program was called the wrong way.

### In a test

```sg file title="parse/parse.sg"
int? digit(char c) {
    if c < '0' || c > '9' {
        printError($"not a digit: {c}")
        return null
    }
    return (int)c - (int)'0'
}

test "a digit" {
    assert((digit('7') ?? -1) == 7)
}

test "a letter" {
    assert((digit('x') ?? -1) == 0)
}
```

```text
$ cd parse
$ sg test parse.sg
ok    a digit
FAIL  a letter
not a digit: x
panic: assert failed: (digit('x') ?? -1) == 0
  left:  -1
  right: 0
  --> parse.sg:14:5
 14 |     assert((digit('x') ?? -1) == 0)
    |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
1 of 2 test(s) failed
```

What the failing test wrote with `printError` is under its `FAIL` line; the passing test wrote nothing.

## What the compiler refuses

### A `Result`

```sg error
void main() {
    Result<int, IoError> found = Ok(1)
    printError(found)
}
```

```text
error: this is `Result<int, IoError>`: either a value or an error
  --> example.sg:3:16
 3 |     printError(found)
   |                ^^^^^
  hint: open it first with `try`, `??` or `match`
```

### A value from `printError`

```sg error
void main() {
    var written = printError("x")
}
```

```text
error: this call does not return a value
  --> example.sg:2:19
 2 |     var written = printError("x")
   |                   ^^^^^^^^^^^^^^^
  hint: call it on a line of its own: `printError("x")`
```
