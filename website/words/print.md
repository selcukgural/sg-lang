---
name: print
kind: keyword
summary: print(x): writes a value and a line break to the standard output, and gives nothing.
see: printError, Stdout, interpolation, exit, string
learn: ../docs/learn/book/01-getting-started.md#a-first-program
---

## Forms

| Form | What it is |
|---|---|
| `print(x)` | writes `x` and then `\n` to the standard output |
| `print($"{a} and {b}")` | several values on one line, in a text with values in braces |
| `print("")` | an empty line |
| `Stdout.write(x)` | writes `x` with no line break, and gives a `Result` |

## What it means

`print` writes one value and ends the line: each call is a line of its own, and there is no form that stays on
the line. To write a line piece by piece, use `Stdout.write(x)` for the pieces and `Stdout.writeLine(x)` for
the last one (see [`Stdout`](stdout.md)). To put several values on one line, write them into a text:
`print($"{name}: {count}")`.

It takes one value of any type that can be written as text: a number, a `bool`, a `char`, a `string`, a
`$"..."`, a list, an array, a tuple, an enum, and a struct or a union that is `IFormattable`. A number is
written with the fewest digits that read back as the same number, so `3.0` prints `3`; a text inside a list is
written in quotes, with what is not seen written by its code. A `T?` and a `Result` are refused: they may hold
no value, and the hint says how to take it out first.

`print` gives nothing, so no line has to deal with an error. If the output cannot be written (a full disk),
the program stops with a message and the exit code 1. If what reads the output has gone (`program | head`),
the program ends quietly, as the tools of Unix do: by the signal `SIGPIPE` on Linux and macOS, with 0 on
Windows. A program that must see such an error writes to `Stdout`, whose every write gives a `Result`.

`print` writes where `Stdout` writes, in the order they are called. Before `printError` writes, before the
program waits for a line typed on a terminal, and when the program ends, what was printed goes out first, so
on a terminal everything comes in the order it was written. A line of `print` is written whole, so the lines
of two tasks never mix; which comes first is up to the tasks. In a test, what the test prints comes before its
`ok` or `FAIL` line.

`print` is a function of the language: a function, a static or a const of the program cannot be named
`print`. A method of a type can.

## Examples

### Values of each kind

```sg
enum Size : IFormattable {
    Small
    Large
}

struct Box : IFormattable {
    string label
    Size size
}

void main() {
    print("a text")
    print(42)
    print(2.5)
    print('x')
    print(1 < 2)
    print(List<string> { "red", "green" })
    print((7, "seven"))
    print(Box { label = "tools", size = Size.Large })
}
```

```text
a text
42
2.5
x
true
["red", "green"]
(7, "seven")
Box { label = "tools", size = Large }
```

### Several values on one line

```sg
void main() {
    var name = "Ada"
    var count = 3
    print($"{name} has {count} messages")
    print($"{count * 2,5}|{name,-5}|")
}
```

```text
Ada has 3 messages
    6|Ada  |
```

A width after a comma pads the value: on the left for a positive one, on the right for a negative one.

### A line written piece by piece

```sg
Result<void, IoError> main() {
    for i in 0..5 {
        try Stdout.write($"{i} ")
    }
    try Stdout.writeLine("done")
    print("next line")
    return Ok()
}
```

```text
0 1 2 3 4 done
next line
```

`Stdout` and `print` write to the same place, in the order they are called.

### A value that may be missing

```sg
void main() {
    var ages = List<int> { 31, 40 }
    int? third = ages.get(2)
    print(third ?? 0)
    if third is not null {
        print(third)
    }
}
```

```text
0
```

## What the compiler refuses

### A `T?`

```sg error
void main() {
    int? n = null
    print(n)
}
```

```text
error: this is `int?` and may be `null`; a `T?` alone is not written as text
  inside a list or a struct a missing value is written `null`
  --> example.sg:3:11
 3 |     print(n)
   |           ^
  hint: give a fallback, `n ?? ...`, or test it first: `if n is not null { ... }`
```

### A struct that is not `IFormattable`

```sg error
struct Point {
    int x
}

void main() {
    print(Point { x = 1 })
}
```

```text
error: `Point` cannot be written as text: it is not `IFormattable`
  --> example.sg:6:11
 6 |     print(Point { x = 1 })
   |           ^^^^^^^^^^^^^^^
  hint: add it to the definition: `Point : IFormattable`
```

### Two values

```sg error
void main() {
    print(1, 2)
}
```

```text
error: `print` takes 1 argument, 2 given
  --> example.sg:2:5
 2 |     print(1, 2)
   |     ^^^^^^^^^^^
```

Write them into one text: `print($"{1} {2}")`.

### A value from `print`

```sg error
void main() {
    var written = print("a")
}
```

```text
error: this call does not return a value
  --> example.sg:2:19
 2 |     var written = print("a")
   |                   ^^^^^^^^^^
  hint: call it on a line of its own: `print("a")`
```

### A function of its own

```sg error
void print(int x) {
}

void main() {
}
```

```text
error: `print` is a built-in function and cannot be redefined
  --> example.sg:1:6
 1 | void print(int x) {
   |      ^^^^^
```
