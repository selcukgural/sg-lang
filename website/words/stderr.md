---
name: Stderr
kind: value
summary: The standard error of the program as a StreamWriter: messages for a person, with their errors told.
see: printError, Stdout, Stdin, StreamWriter, try
library: ../docs/library/files.md#stdin-stdout-and-stderr
---

## Forms

| Form | What it is |
|---|---|
| `try Stderr.write(x)` | writes `x`, with no line break |
| `try Stderr.writeLine(x)` | writes `x` and then `\n` |
| `try Stderr.flush()` | sends on what is held so far |
| `Stderr.isTerminal()` | whether the standard error goes to a terminal, a `bool` |
| `f(ref Stderr)` | lends it to a function that takes a `ref StreamWriter` |

## What it means

`Stderr` is the standard error of the program, the place [`printError`](print-error.md) writes to, as a
`StreamWriter`; it has the methods of [`Stdout`](stdout.md), and every function and test has it as if the
program had lent it as a `ref` parameter. Each write gives a `Result<void, IoError>`, and `write` puts no line
break after what it writes.

What `print` and `Stdout` wrote goes out before `Stderr` writes, so on a terminal the two come in the order
they were written. In a test, what `Stderr` writes is shown under the test's `FAIL` line, as what `printError`
writes is, and dropped when the test passes.

`Stderr` is never moved, closed or given another value, and no variable or parameter may have its name. If
what reads it has gone, the program ends by the signal `SIGPIPE` on Linux and macOS; on Windows the write gives
the error.

## Examples

### A warning written in pieces

```sg file title="sizes/sizes.sg"
Result<void, IoError> main(List<string> args) {
    var wrong = 0
    for word in read args {
        if int.parse(word) is Error(_) {
            if wrong == 0 {
                try Stderr.write("not numbers:")
            }
            try Stderr.write($" {word}")
            wrong += 1
        }
    }
    if wrong > 0 {
        try Stderr.writeLine("")
    }
    print($"{args.length() - wrong} numbers")
    return Ok()
}
```

```text
$ cd sizes
$ sg sizes.sg 4 x 9 y
not numbers: x y
2 numbers
$ sg sizes.sg 4 x 9 y 2>/dev/null
2 numbers
```

### A log that goes where it is told

```sg
void log(ref StreamWriter to, read string what) {
    _ = to.writeLine($"[log] {what}")
}

void main() {
    log(ref Stderr, "starting")
    log(ref Stdout, "this one on the output")
}
```

```text
[log] this one on the output
```

The first line goes to the standard error, which the page does not show; `_ =` drops the error of a log line on
purpose.

## What the compiler refuses

### Closing it

```sg error
void main() {
    _ = Stderr.close()
}
```

```text
error: `Stderr` is the standard error of the program and stays open until it ends
```

### A parameter of its name

```sg error
void warn(ref StreamWriter Stderr) {
}

void main() {
}
```

```text
error: `Stderr` is the standard error of the program, so a parameter cannot have its name
```
