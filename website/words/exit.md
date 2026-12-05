---
name: exit
kind: keyword
summary: exit(code): ends the program at once with an exit code, a byte, after what was printed goes out.
see: printError, panic, return, byte, null-coalescing
learn: ../docs/learn/book/01-getting-started.md#exit-codes-and-the-standard-error
---

## Forms

| Form | What it is |
|---|---|
| `exit(0)` | ends the program, telling the system it went well |
| `exit(2)` | ends it with another code, which a script or a CI job reads |
| `exit((byte)code)` | a code kept in an `int`, converted |
| `int n = int.parse(text) ?? exit(2)` | where a value is needed: `exit` never gives one, so it stands for any |

## What it means

`exit(code)` ends the program where it is called. What `print` and `Stdout` wrote goes out first; nothing
after the call runs, and nothing is freed or disposed of: the system takes back the program's memory and
closes its files. A program that reaches the end of `main` ends with 0, and one whose `main` gives an error
ends with 1, so `exit` is for the other codes and for ending from deep inside the program.

The code is a `byte`. The system keeps eight bits of it, so a code of 256 would end as 0: a number that does
not fit is a compile error, and an `int` needs `(byte)`, which panics when the value does not fit (or is cut to
size in a release build). By the custom of Unix, 0 is success, 1 a failure, and 2 a command line used the wrong
way.

`exit` gives no value, so it may stand where a value of any type is needed: after `??`, in an arm of `?:` or of
a `match`. A function that ends in `exit` needs no `return` after it, and a line after it is a compile error,
since it never runs.

A writer that the program has not closed loses what its buffer holds, so the compiler refuses an `exit` while a
`StreamWriter` kept in a local variable is open: close it first. One kept in a field or a list is not followed.

In a test, `exit` fails the test: a test cannot end the run of the others, and `exit(0)` must not make a test
pass by ending before its `assert`.

`exit` is a function of the language: a function, a static or a const of the program cannot be named `exit`.

## Examples

### The code a script reads

```sg file title="check/check.sg"
void main(List<string> args) {
    if args.length() != 1 {
        printError("usage: check <number>")
        exit(2)
    }
    int n = int.parse(args[0]) ?? exit(2)
    if n < 0 {
        printError($"{n} is negative")
        exit(1)
    }
    print($"{n} is fine")
}
```

```text
$ cd check
$ sg check.sg 7; echo "exit code $?"
7 is fine
exit code 0
$ sg check.sg -3; echo "exit code $?"
-3 is negative
exit code 1
$ sg check.sg seven; echo "exit code $?"
exit code 2
$ sg check.sg; echo "exit code $?"
usage: check <number>
exit code 2
```

`int.parse` gives a `Result`, and `?? exit(2)` takes its value or ends the program: the line needs no `if`.

### A code kept in an `int`

```sg file title="count/count.sg"
void main(List<string> args) {
    var failures = args.length()
    if failures > 0 {
        printError($"{failures} failure(s)")
        exit((byte)failures)
    }
}
```

```text
$ cd count
$ sg count.sg a b c; echo "exit code $?"
3 failure(s)
exit code 3
```

## What stops the program

### `exit` in a test

```sg file title="early/early.sg"
test "ends early" {
    exit(0)
}
```

```text
$ cd early
$ sg test early.sg
FAIL  ends early
panic: `exit(0)` in a test: a test cannot end the program
  --> early.sg:2:5
 2 |     exit(0)
   |     ^^^^^^^
1 of 1 test(s) failed
```

## What the compiler refuses

### A code that does not fit in a `byte`

```sg error
void main() {
    exit(256)
}
```

```text
error: `256` does not fit in byte
  an exit code is a `byte`: the system keeps eight bits, so 256 would end as 0
  --> example.sg:2:10
 2 |     exit(256)
   |          ^^^
```

### An `int`

```sg error
void main() {
    int code = 3
    exit(code)
}
```

```text
error: expected `byte`, found `int`
  an exit code is a `byte`: the system keeps eight bits, so 256 would end as 0
  --> example.sg:3:10
 3 |     exit(code)
   |          ^^^^
  hint: convert with `(byte)code`; a value that does not fit panics, or is cut to size in a release build
```

### A line after it

```sg error
void main() {
    print("ending")
    exit(1)
    print("never")
}
```

```text
error: this line is never run: the `exit` before it ends the program
  --> example.sg:4:5
 4 |     print("never")
   |     ^^^^^^^^^^^^^^
  hint: take it away, with the lines after it in the block
```

### A writer still open

```sg error
Result<void, IoError> main() {
    var log = try File.create("log.txt")
    try log.writeLine("started")
    exit(0)
}
```

```text
error: `log` is not closed at this `exit`, so an error writing its buffer would be lost
  `exit` ends the program at once: a writer that is not closed loses what its buffer holds
  --> example.sg:4:5
 4 |     exit(0)
   |     ^^^^^^^
  it is opened here:
  --> example.sg:2:9
 2 |     var log = try File.create("log.txt")
   |         ^^^
  hint: `try log.close()`; to drop the error on purpose, `_ = log.close()`
```
