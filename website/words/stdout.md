---
name: Stdout
kind: value
summary: The standard output of the program as a StreamWriter: writes with no line break, and tells its errors.
see: print, Stderr, Stdin, StreamWriter, try
library: ../docs/library/files.md#stdin-stdout-and-stderr
---

## Forms

| Form | What it is |
|---|---|
| `try Stdout.write(x)` | writes `x`, with no line break |
| `try Stdout.writeLine(x)` | writes `x` and then `\n` |
| `try Stdout.writeBytes(bytes)` | writes the bytes of a `read byte[]` as they are |
| `try Stdout.flush()` | sends on what is held so far |
| `Stdout.isTerminal()` | whether the output goes to a terminal, a `bool` |
| `f(ref Stdout)` | lends it to a function that takes a `ref StreamWriter` |
| `await Stdout.writeAsync(x, token)` | the same in an async function; `writeLineAsync` and `flushAsync` too |

## What it means

`Stdout` is the standard output of the program, the place [`print`](print.md) writes to, as a `StreamWriter`:
the type `File.create(path)` gives. Every function and every test has it, as if the program had lent it as a
`ref` parameter.

It is there for two things `print` does not do. Each write gives a `Result<void, IoError>`, so a program can
see that its output failed, a full disk for one, and stop or say so; `try` passes the error on, and
`_ = Stdout.write(x)` drops it on purpose. And it is a writer like any other, so a function that takes a
`ref StreamWriter` writes to a file or to the output by what it is given: `ref Stdout`, or a file it opened.

`write` takes what `print` takes and writes it with no line break, so a line can be made of pieces; `writeLine`
ends one. What `Stdout` writes and what `print` writes go to the same place in the order they were called.
What is written is held in a block and sent on when the block is full, before the program reads a line typed
on a terminal, before `printError` or `Stderr` writes, and when the program ends; `flush` sends it at once. A
write from one task is sent whole, so two tasks never mix their pieces.

`Stdout` is never moved, closed or given another value, and no variable or parameter may have its name. If
what reads the output has gone (`program | head`), the program ends as with `print`: by the signal `SIGPIPE`
on Linux and macOS, with 0 on Windows.

## Examples

### A line in pieces

```sg
Result<void, IoError> main() {
    var words = List<string> { "one", "two", "three" }
    for i in 0..words.length() {
        if i > 0 {
            try Stdout.write(", ")
        }
        try Stdout.write(words[i])
    }
    try Stdout.writeLine(".")
    return Ok()
}
```

```text
one, two, three.
```

### One function for a file and for the output

```sg
Result<void, IoError> report(ref StreamWriter out, read List<int> scores) {
    for score in scores {
        try out.writeLine($"score {score}")
    }
    try out.writeLine($"{scores.length()} scores")
    return Ok()
}

Result<void, IoError> main() {
    var scores = List<int> { 7, 9 }
    try report(ref Stdout, read scores)
    var file = try File.create("report.txt")
    try report(ref file, read scores)
    try file.close()
    try Stdout.write(try File.readText("report.txt"))
    return Ok()
}
```

```text
score 7
score 9
2 scores
score 7
score 9
2 scores
```

The same lines go to the output and into the file: `report` does not know which it was given.

### A prompt on the line where the answer is typed

```sg
Result<void, IoError> main() {
    try Stdout.write("Your name: ")
    var name = string.withCapacity(40)
    if try Stdin.readLine(ref name) {
        print($"Hello, {name}")
    } else {
        print("")
        print("no input")
    }
    return Ok()
}
```

```text
Your name: 
no input
```

Before the program waits for a line typed on a terminal, what it wrote goes out, so the prompt shows. Run with
no input, as here, `readLine` gives `false` at once.

## What the compiler refuses

### A write whose error is not used

```sg error
void main() {
    Stdout.write("a")
}
```

```text
error: this `Result` is not used, so an error would be lost silently
  --> example.sg:2:5
 2 |     Stdout.write("a")
   |     ^^^^^^^^^^^^^^^^^
  hint: pass the error on with `try Stdout.write("a")`, or drop it on purpose with `_ = Stdout.write("a")`
```

### Closing it

```sg error
void main() {
    _ = Stdout.close()
}
```

```text
error: `Stdout` is the output of the program and stays open until it ends
```

### A variable of its name

```sg error
void main() {
    var Stdout = 1
}
```

```text
error: `Stdout` is the output of the program, so a variable cannot have its name
  --> example.sg:2:9
 2 |     var Stdout = 1
   |         ^^^^^^
```

### Given away

```sg error
void keep(StreamWriter w) {
    _ = w.close()
}

void main() {
    keep(Stdout)
}
```

```text
error: expected `StreamWriter`, found `ref StreamWriter`
  --> example.sg:6:10
 6 |     keep(Stdout)
   |          ^^^^^^
  hint: `ref StreamWriter` only borrows the value; `StreamWriter` needs to own it
```
