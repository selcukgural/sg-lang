---
name: swap
kind: keyword
summary: swap(ref a, ref b): exchanges the values of two places of one type, of any type, with nothing copied.
see: ref, List, pointer, nullable
learn: ../docs/learn/book/07-ownership.md#what-the-borrow-check-refuses
---

## Forms

| Form | What it is |
|---|---|
| `swap(ref a, ref b)` | the value of `a` goes to `b` and the value of `b` to `a` |
| `swap(ref this.left, ref this.right)` | two fields, also through `ref this` |
| `swap(ref xs[i], ref xs[j])` | two items of a list or an array; the same item twice is left as it is |

## What it means

`swap` exchanges two values where they lie. It works on every type, a number, a text, a struct, a list, a
`T*` or a `T?`, and costs what the two values take in memory, written three times: nothing is copied with
`.clone()`, nothing is freed, and no `dispose` runs, since each value is still owned, only in the other place.
It gives nothing back.

Both places are lent as `ref`, so each is a variable, a field or an item that may be changed; both have the same
type, with no widening, and an `int` is not an `int?`. The usual borrow rules hold: the same variable twice is
an error, and so is a place beside a part of it. The two places are found first, from left to right, and the
values are exchanged after: an index out of range stops the program before either place is changed.

The same item of a list given twice, `swap(ref xs[i], ref xs[i])`, changes nothing, and is not an error: a
shuffle or a sort may exchange an item with itself. A function of the program given two items of one list as
`ref` stops the program in that case instead (see [`ref`](ref.md)). The same item written twice with a number,
`ref xs[1]` beside `ref xs[1]`, is a compile error.

A value that borrows (a struct with `<from source>`) carries its borrow to the other place: after the swap each
place counts as borrowing from both sources.

`swap` is a word of the language: a function, a static or a const cannot be named `swap`. A method of a type can.

## Examples

### Two variables

```sg
void main() {
    var low = 9
    var high = 2
    if low > high {
        swap(ref low, ref high)
    }
    print($"{low} {high}")
}
```

```text
2 9
```

### Owned values, with nothing copied

```sg
struct Buffers {
    List<byte> front
    List<byte> back

    void flip(ref this) {
        swap(ref this.front, ref this.back)
        this.back.clear()
    }
}

void main() {
    var b = Buffers { front = List<byte> { 1, 2 }, back = List<byte> { 3, 4, 5 } }
    b.flip()
    print($"{b.front} {b.back}")
}
```

```text
[3, 4, 5] []
```

The two lists change places, items and all: no item is copied, and the block of memory each list owns goes
with it.

### Reversing a list in place

```sg
void reverse(ref List<string> words) {
    var n = words.length()
    for i in 0..n / 2 {
        swap(ref words[i], ref words[n - 1 - i])
    }
}

void main() {
    var words = List<string> { "one".clone(), "two".clone(), "three".clone() }
    reverse(ref words)
    print(words)
}
```

```text
["three", "two", "one"]
```

With an odd count the middle item is left where it is, and `swap` is not even called for it; when it is, as in
a shuffle, it changes nothing.

## What the compiler refuses

### Two types

```sg error
void main() {
    var count = 1
    long total = 2
    swap(ref count, ref total)
}
```

```text
error: `swap` exchanges two values of one type, and these are `int` and `long`
  --> example.sg:4:21
 4 |     swap(ref count, ref total)
   |                     ^^^^^^^^^
  an `int`:
  --> example.sg:4:10
 4 |     swap(ref count, ref total)
   |          ^^^^^^^^^
```

### A place not lent as `ref`

```sg error
void main() {
    var a = 1
    var b = 2
    swap(a, ref b)
}
```

```text
error: `swap` is given two places, each lent as `ref`
  --> example.sg:4:10
 4 |     swap(a, ref b)
   |          ^
  hint: `ref a`
```

### Two windows

```sg error
void main() {
    var xs = List<int> { 1, 2, 3, 4 }
    swap(ref xs[0..2], ref xs[2..4])
}
```

```text
error: `swap` exchanges two values, and a window is a view of items, whose count may differ from the other's
  --> example.sg:3:10
 3 |     swap(ref xs[0..2], ref xs[2..4])
   |          ^^^^^^^^^^^^
  hint: exchange the items one by one: `for i in 0..a.length() { swap(ref a[i], ref b[i]) }`
```

### A function of its own

```sg error
void swap(ref int a, ref int b) {
}

void main() {
}
```

```text
error: `swap` is a built-in function and cannot be redefined
  --> example.sg:1:6
 1 | void swap(ref int a, ref int b) {
   |      ^^^^
```

## What stops the program

### An index out of range

```sg panic
void main() {
    var xs = List<int> { 1, 2, 3 }
    var far = xs.length()
    swap(ref xs[0], ref xs[far])
}
```

```text
panic: index 3 is out of range: the length is 3
  --> example.sg:4:25
 4 |     swap(ref xs[0], ref xs[far])
   |                         ^^^^^^^
  hint: `.get(i)` reads with `null` instead; before a write, compare the index with `.length()`
```

`xs[0]` is left as it was: both places are found before anything is exchanged.
