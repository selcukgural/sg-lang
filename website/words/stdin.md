---
name: Stdin
kind: value
summary: The standard input of the program as a StreamReader: read a line at a time, as lines, or whole.
see: Stdout, Stderr, StreamReader, string, try
library: ../docs/library/files.md#stdin-stdout-and-stderr
---

## Forms

| Form | What it is |
|---|---|
| `while try Stdin.readLine(ref line) { }` | the next line into `line`, `false` at the end of the input |
| `for item in Stdin.lines() { }` | each line as a text of its own, a `Result<string, IoError>` |
| `try Stdin.readText()` | all that is left of the input, as one text |
| `try Stdin.readBytes(ref buffer)` | the next bytes into a `ref byte[]`, how many as an `nint` |
| `Stdin.isTerminal()` | whether the input is typed on a terminal, a `bool` |
| `f(ref Stdin)` | lends it to a function that takes a `ref StreamReader` |
| `await Stdin.readLineAsync(ref line, token)` | the same in an async function |

## What it means

`Stdin` is the standard input of the program: what is typed on the terminal, or what comes through a pipe
(`cat log.txt | program`) or from a file (`program < log.txt`). It is a `StreamReader`, the type
`File.open(path)` gives, so a function that takes a `ref StreamReader` reads a file or the input by what it is
given. Every function and every test has it, as if the program had lent it as a `ref` parameter.

`readLine(ref line)` puts the next line into `line`, without its `\n` or `\r\n`, and gives a
`Result<bool, IoError>`: `true` while there was a line, `false` at the end. The same text is used for every
line, so a loop takes memory once. A line that is not UTF-8 is the error `InvalidText`, its place counted from
the start of the input; that line is used up and `line` is left empty, so the next call goes on with the next
line, and no loop meets the same error forever.

On a terminal, what the program printed goes out before it waits for a line, so a prompt shows. The input goes
only forward: it cannot `seek`. `Stdin` is never moved or given another value, and no variable or parameter may
have its name.

## Examples

### Counting lines

```sg file title="count/count.sg"
Result<void, IoError> main() {
    var lines = 0
    nint longest = 0
    var line = string.withCapacity(80)
    while try Stdin.readLine(ref line) {
        lines += 1
        if line.length() > longest {
            longest = line.length()
        }
    }
    print($"{lines} lines, the longest {longest} bytes")
    return Ok()
}
```

```text
$ cd count
$ printf 'one\ntwo\nthree\n' | sg count.sg
3 lines, the longest 5 bytes
$ sg count.sg < count.sg
13 lines, the longest 56 bytes
```

### Each line kept

```sg file title="sort/sort.sg"
Result<void, IoError> main() {
    var words = List<string>()
    for line in Stdin.lines() {
        words.add(try line)
    }
    words.sort()
    for word in read words {
        print(word)
    }
    return Ok()
}
```

```text
$ cd sort
$ printf 'pear\napple\nfig\n' | sg sort.sg
apple
fig
pear
```

`lines()` gives each line as a text of its own, so the program can keep it; `readLine` reuses one.

### A reader given as a parameter

```sg
Result<int, IoError> words(ref StreamReader from) {
    var count = 0
    var line = string.withCapacity(80)
    while try from.readLine(ref line) {
        for part in line.split(' ') {
            if part.length() > 0 {
                count += 1
            }
        }
    }
    return Ok(count)
}

Result<void, IoError> main() {
    try File.writeText("notes.txt", "one two\nthree\n")
    var file = try File.open("notes.txt")
    print(try words(ref file))
    print(try words(ref Stdin))
    return Ok()
}
```

```text
3
0
```

The same function counts the words of a file and of the input; here the input is empty.

## What the compiler refuses

### Seeking

```sg error
Result<void, IoError> main() {
    _ = try Stdin.seek(SeekFrom.Start(0))
    return Ok()
}
```

```text
error: `Stdin` is the input of the program, which goes only forward
  a file opened with `File.open(path)` can seek
```

### A variable of its name

```sg error
void main() {
    var Stdin = "typed"
}
```

```text
error: `Stdin` is the input of the program, so a variable cannot have its name
```
