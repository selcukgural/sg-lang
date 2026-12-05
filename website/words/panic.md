---
name: panic
kind: keyword
summary: panic(message): stops the program for a bug, with the message and the place, and the exit code 1.
see: assert, exit, try, null-coalescing, TaskGroup
learn: ../docs/learn/book/06-null-and-errors.md#panic-and-assert
---

## Forms

| Form | What it is |
|---|---|
| `panic("message")` | stops the program, telling why and where |
| `panic($"no price for {code}")` | a message with values in it |
| `var x = found ?? panic("...")` | a missing value that would be a bug |
| `c ? a : panic("...")`, an arm of `match` | `panic` gives no value, so it stands for any |

## What it means

`panic` is for a case that can happen only through a bug in the program: a value the code has already checked,
an arm the program's own logic never reaches. It stops the whole process at once. The message goes to the
standard error after `panic:`, with the file, the line and the column of the call, and the exit code is 1.
What `print` wrote before goes out first.

Nothing catches a panic: it is not a value, and no code of the program sees it. An error that comes from
outside, a missing file, a bad line of input, a refused connection, is given back as a `Result` instead, so
the caller decides. The language panics the same way for the bugs it finds itself: an index out of range, an
integer that overflows, `x / 0`, a failed `assert`.

A panic does not unwind: no `dispose` runs, and what a writer still holds in its buffer is lost. A panic in a
task stops the process too, naming the task; only a task under a `TaskGroup` is ended alone, unwound, while
the program goes on (see [`TaskGroup`](../docs/library/tasks.md#taskgroup)).

The message is a `string`. `panic` gives no value, so it may stand where a value of any type is needed, and a
line after it is a compile error, since it never runs.

`panic` is a function of the language: a function, a static or a const of the program cannot be named `panic`.

## Examples

### A case that cannot happen

```sg panic
enum Suit : IFormattable {
    Hearts
    Spades
}

Suit suit(char c) {
    return c == 'H' ? Suit.Hearts : c == 'S' ? Suit.Spades : panic($"no suit `{c}`: the cards were checked when they were read")
}

void main() {
    print(suit('S'))
    print(suit('X'))
}
```

```text
Spades
panic: no suit `X`: the cards were checked when they were read
```

### A value that must be there

```sg panic
void main() {
    var prices = HashMap<string, int>()
    prices.add("tea", 4)
    int tea = prices.get("tea") ?? panic("the price of tea was set above")
    print(tea)
    int coffee = prices.get("coffee") ?? panic("no price for coffee")
    print(coffee)
}
```

```text
4
panic: no price for coffee
  --> example.sg:6:42
```

Where the data can really be missing, a `Result` or a `T?` given to the caller is better than a panic.

## What the compiler refuses

### A message that is not a text

```sg error
void main() {
    panic(3)
}
```

```text
error: `panic` needs a string, found `int`
  --> example.sg:2:11
 2 |     panic(3)
   |           ^
```

Write the number into a text: `panic($"{3}")`.

### No message

```sg error
void main() {
    panic()
}
```

```text
error: `panic` takes 1 argument, 0 given
  --> example.sg:2:5
 2 |     panic()
   |     ^^^^^^^
```

### A line after it

```sg error
void main() {
    panic("stop")
    print("never")
}
```

```text
error: this line is never run: the `panic` before it stops the program
  --> example.sg:3:5
 3 |     print("never")
   |     ^^^^^^^^^^^^^^
  hint: take it away, with the lines after it in the block
```
