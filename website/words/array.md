---
name: T[N]
kind: type
summary: An array: a fixed number of items, kept where it is declared; an array of arrays as in C.
see: T[], List, const, packed, raw
learn: ../docs/learn/book/08-collections.md#arrays
library: ../docs/library/collections.md#tn
---

## Forms

| Form | What it is |
|---|---|
| `int[4] { 2, 3, 5, 7 }` | an array of its items, every one written |
| `int[5](7)` | one value in every item |
| `byte[16]` | every item zero: 0, `false` or `null` |
| `byte[BlockSize]` | the count an integer `const` holds |
| `xs[i]`, `xs[i] = v`, `xs[^1]` | one item, read or written |
| `int[2][3]` | an array of arrays: two items, each an `int[3]`, as in C |
| `int[2][3] { {1, 2, 3}, {4, 5, 6} }` | each row in braces of its own |
| `m[i][j]`, `m[i]` | an item, and a row |
| `read int[][3]` | rows of one length lent to a function, C's `int m[][3]` |

## What it means

An array has its count in its type, and lies where it is kept: in a variable, inside a struct, in a const. Nothing
of it is on the heap. Every index is checked; one the compiler knows to be wrong does not compile, and one that
depends on the data stops the program with a panic, never reading memory outside. `get(i)` gives `null` instead.

An array of items that can be copied is copied like a number; any other is moved. It has the methods of a list
that only look (`length`, `get`, `indexOf`, `contains`), and `sort` and `reverse`.

The item of an array may be an array, at any depth. The counts read as in C: `int[2][3]` is two rows of three,
and `m[i][j]` has `i` below 2 and `j` below 3. It is one block, row after row, the bytes C has for
`int m[2][3]`. A row is a value of its own: `var r = m[1]` copies it, `ref m[1]` lends it, and `m[1][..2]` is a
part of it. A function that takes rows of any number but one length takes `read T[][N]`; rows of different
lengths are a `List<List<T>>`.

## Examples

### An array

```sg
void main() {
    var primes = int[4] { 2, 3, 5, 7 }
    var zeros = byte[3]
    var sevens = int[5](7)
    print($"{primes} {zeros} {sevens} {primes.length()}")
    var copy = primes
    copy[0] = 100
    print($"{primes[0]} {copy[0]} {primes == copy}")
}
```

```text
[2, 3, 5, 7] [0, 0, 0] [7, 7, 7, 7, 7] 4
2 100 false
```

`copy` is a copy of `primes`, since `int` can be copied: changing it leaves `primes` as it was.

### An array of arrays

```sg
int total(read int[][3] rows) {
    var sum = 0
    for row in rows {
        for x in row {
            sum += x
        }
    }
    return sum
}

void main() {
    var m = int[2][3] { {1, 2, 3}, {4, 5, 6} }
    m[1][2] = 60
    print(m)
    print($"{m.length()} rows of {m[0].length()}")
    print(m[1])
    print(total(m[..]))
    var grid = double[3][3](0.5)
    grid[1][1] = 2.0
    print(grid)
}
```

```text
[[1, 2, 3], [4, 5, 60]]
2 rows of 3
[4, 5, 60]
75
[[0.5, 0.5, 0.5], [0.5, 2, 0.5], [0.5, 0.5, 0.5]]
```

`m[1]` is the second row, an `int[3]`. `m[..]` lends every row as a `read int[][3]`, which `total` walks row by
row. `double[3][3](0.5)` puts the value in every item of every row.

### A row in braces of its own

```sg error
void main() {
    var m = int[2][3] { 1, 2, 3, 4, 5, 6 }
}
```

```text
error: `int[2][3]` needs 2 item(s), 6 written
  --> example.sg:2:13
 2 |     var m = int[2][3] { 1, 2, 3, 4, 5, 6 }
   |             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  hint: each item is an `int[3]`, written in braces of its own: `int[2][3] { {1, 2, 3}, ... }`
```

C would read the six numbers into the two rows; SG asks for the rows, so that a missing number shows where it is
missing.
