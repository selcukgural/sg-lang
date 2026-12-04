---
name: operators
kind: sign
summary: The order in which the operators of an expression are applied, from the tightest to the loosest, and how parentheses change it.
see: c ? a : b, x ?? y, x?.y, with, is, try, await, bool, int, a..b
learn: ../docs/learn/book/02-values.md#the-order-of-the-operators
---

## Forms

From the row that binds tightest to the one that binds loosest; the operators of one row bind alike, and group
from the left where the row does not say otherwise.

| Operators | What they are |
|---|---|
| `x.f` `x.m()` `f(x)` `x[i]` `x[a..b]` `x?.f` | after a value: a field, a call, an item, a range of items, a field of what may be `null` |
| `-x` `!x` `~x` `(int)x` `try` `await` `read` `ref` `new` `share` `weak` `atomic` `unsafe` | in front of a value; they group from the right |
| `x with { ... }` | a copy of a struct with fields changed |
| `*` `/` `%` | multiplying, dividing, the remainder |
| `+` `-` | adding, subtracting |
| `<<` `>>` | shifts |
| `&` | the bits both have |
| `^` | the bits one has |
| `\|` | the bits either has |
| `<` `<=` `>` `>=` `is` `is not` | comparing, testing for `null` or a variant |
| `==` `!=` | equal, not equal |
| `&&` | and |
| `\|\|` | or |
| `??` | the value on the right where the left has none; it groups from the right |
| `c ? a : b` | a value picked by a condition; it groups from the right |
| `(a + b) * c` | parentheses, in any row: what is inside is computed as one value |

## What it means

An expression with several operators is read by the table: an operator of a higher row takes its values before
one of a lower row, so `2 + 3 * 4` is `2 + (3 * 4)`. Operators of one row are taken in the order the row
groups: from the left, `10 - 4 - 3` is `(10 - 4) - 3`; from the right, `a ?? b ?? 3` is `a ?? (b ?? 3)`.
Parentheses come before everything, and they may always be written, also where the table would give the same:
nobody has to know the table by heart.

What is written after a value comes before what is written in front of it: `-n.abs()` is `-(n.abs())`,
`(int)d * 2` converts `d` alone, and `try load().first()` tries the whole chain. `with` stands between the two
kinds: tighter than any operator between two values, looser than one in front.

The order between two values is that of C and C#, with one difference: `&`, `^` and `|` bind tighter than a
comparison, so `flags & mask == 0` tests the masked value. In C the same line is `flags & (mask == 0)`. A shift
is looser than `+`, as in C: `1 << n + 1` is `1 << (n + 1)`.

Three things have no row. An assignment (`=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`) is a
statement, not an operator: it has no value, and stands once in a statement. A range, `a..b`, is not a value: at
the head of a `for` each bound takes everything tighter than a comparison (`for i in 0..n + 1`), and between the
brackets of an index a bound is any expression. And a comparison gives a `bool`, which `<` does not compare, so
comparisons do not chain.

The order decides how an expression is grouped, not when its parts run: the parts are computed from left to
right, and `&&`, `||`, `??` and `?:` compute their right side only when it is needed.

## Examples

### The rows, one against the next

```sg
void main() {
    print(2 + 3 * 4)
    print((2 + 3) * 4)
    print(10 - 4 - 3)
    print(10 - (4 - 3))
    print(1 << 2 + 1)
    print((1 << 2) + 1)

    int flags = 6
    print(flags & 4 == 4)
    print(6 & 3 << 1)
    print(1 | 2 ^ 3)
    print(true || false && false)
    print((true || false) && false)
}
```

```text
14
20
3
9
8
5
true
6
1
true
false
```

`*` before `+`, `+` before a shift, a shift before `&`, `&` before `^`, `^` before `|`, all of them before a
comparison, and `&&` before `||`. `6 & 3 << 1` is `6 & 6`, and `1 | 2 ^ 3` is `1 | 1`.

### In front of a value and after it

```sg
void main() {
    int total = 7
    print(-total.abs())
    print((-total).abs())
    print((int)2.6 * 2)
    print((int)(2.6 * 2))
    print(!(total > 5 && total < 10))
}
```

```text
-7
7
4
5
false
```

`.abs()` is taken before `-`, so the first line is `-(7)`. The cast takes `2.6` alone, and gives 2. `!` takes
the one value after it, so a whole condition is put in parentheses.

### `??` and `?:`

```sg
void main() {
    int? count = 5
    int? none = null
    int? other = null
    print(count ?? 0 + 1)
    print((count ?? 0) + 1)
    print(none ?? other ?? 3)

    bool ready = true
    print(ready ? 1 : 2 + 10)
    print((ready ? 1 : 2) + 10)
    print(false ? 1 : ready ? 2 : 3)
}
```

```text
5
6
3
1
11
2
```

The two loosest rows. `count ?? 0 + 1` is `count ?? (0 + 1)`: `count` has a value, 5, and nothing is added to
it. `??` groups from the right, so `other` is asked only where `none` is `null`. The last arm of `?:` takes `2 + 10` whole, and a chain of `?:` reads as `else if`.

## What the compiler refuses

### A chain of comparisons

```sg error
void main() {
    int low = 1
    int n = 5
    int high = 9
    print(low < n < high)
}
```

```text
error: operator `<` is not defined for `bool` and `int`
  --> example.sg:5:11
 5 |     print(low < n < high)
   |           ^^^^^^^^^^^^^^
  hint: compare twice: `low < n && n < high`
```

A row groups from the left, so this is `(low < n) < high`: a `bool` against an `int`.

### An assignment as a value

```sg error
void main() {
    int x = 1
    int y = 2
    x = y = 3
    print(x)
}
```

```text
error: expected end of line, found `=`
  --> example.sg:4:11
 4 |     x = y = 3
   |           ^
```

An assignment is a statement and gives no value, so there is nothing for the first `=` to take. Each variable
is given its value on a line of its own.
