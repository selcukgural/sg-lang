---
name: (T, U)
kind: sign
summary: A tuple: two values or more held together without a struct, each read by its place or by its name.
see: var, struct, union, swap, T?, match
learn: ../docs/learn/book/05-structs-and-enums.md#tuples
---

## Forms

| Form | What it is |
|---|---|
| `(int, string)` | the type of a tuple: two items or more, each of its own type |
| `(int quotient, int remainder)` | the same with a name for each item; every item has one, or none has |
| `(a, b)`, `(1, "one", true)` | a tuple: a comma in parentheses makes one, and `(a)` is `a` |
| `pair.0`, `pair.1`, `pair.1.0` | an item of a tuple without names, by its place |
| `result.quotient` | an item of a tuple with names, by its name |
| `var (q, r) = divide(7, 2)` | new names for the items, one for each, at their places |
| `var (q, _) = ...`, `var ((a, b), c) = ...` | `_` passes an item over; parentheses take an inner tuple apart |
| `var (name, age) = read person` | names that borrow the items: the tuple keeps them |
| `match pair { (0, _) => ... }` | a pattern for each item, in a `match` |
| `pair is (0, name)` | the same after `is`; `name` borrows its item |
| `List<(string, int)>`, `HashMap<(int, int), T>`, `(int, int)?` | a tuple goes wherever a type goes |

## What it means

A tuple holds a few values together for a moment: what a function gives back when it has two things to say, a
key made of two numbers, a pair in a list. It is written with nothing declared first, `(int, string)`, and made
with a comma in parentheses, `(1, "one")`. When the values are held together for long, or have methods, a struct
names them better.

An item is read by its place, `pair.0`, `pair.1`. The items may also have names, written in the type:
`(int quotient, int remainder)`. Then each is read by its name, `result.quotient`, and its place is not written.
Either every item has a name or none has. A value has no names of its own: `(a / b, a % b)` takes them from the
type it is given to, and a tuple with names goes where one without names of the same types is taken, and back.
Two tuples whose items are named otherwise, `(int width, int height)` and `(int height, int width)`, do not go
into each other: their names say different things.

`var (q, r) = value` takes a tuple apart: each name is given the item at its place, and `_` passes one over. A
name that is the name of another item of the tuple is an error, so a swapped pair is not taken for the right
order. A tuple that may be `null` is tested first, or given a fallback: `var (a, b) = find() ?? (0, 0)`.

`match` and `is` test the items: `(0, _)` takes a tuple whose first item is `0`, `(Ok(n), null)` one whose first
item is `Ok` and whose second is `null`. A pattern for each item is written in their order, also when the items
have names; inside the parentheses a name alone takes the item and `_` passes it over. A `match` on a tuple takes
every value, as on a union, and two values are tested together by putting them in one: `match (a, b)`. `var (...)`
takes every value and names each item; a pattern that may not match, `var (0, y) = pair`, is written in a
`match` or after `is`.

A tuple owns its items as a struct owns its fields. An item can be moved out on its own, and the tuple is used
whole again after that item is given a value again; `read` and `ref` lend it. A tuple is copied when every item
is copyable, compared with `==` when every item is `IEquatable`, a key of a `HashMap` when every item is also
`IHashable`, cloned with `.clone()` when every item can be, and written as `(1, "one")`, the names left out. It has
no order: `<` is not defined on it. In compiled code a tuple is a plain struct of C, made once for each set of
item types; the names cost nothing.

A tuple is not a place to write to: `(a, b) = (b, a)` is refused, and two values are exchanged with `swap(ref a,
ref b)`. An item cannot be a borrow, and a function of C neither takes nor gives a tuple.

## Examples

### Two results of one function

```sg
(int quotient, int remainder) divide(int a, int b) {
    return (a / b, a % b)
}

void main() {
    var result = divide(17, 5)
    print(result.quotient)
    print(result.remainder)
    var (q, r) = divide(9, 4)
    print($"{q} rest {r}")
    print(result)
}
```

```text
3
2
2 rest 1
(3, 2)
```

The function names the items in its type, so the caller reads them by name. `var (q, r)` gives them names of the
caller's own. A tuple is written without its names.

### Items by their places

```sg
void main() {
    var mixed = (1, ("two", 3.5), 'c')
    print(mixed.0)
    print(mixed.1.0)
    var counts = (0, 0)
    counts.0 += 1
    counts.1 = 9
    print(counts)
}
```

```text
1
two
(1, 9)
```

`mixed.1.0` reads the first item of the inner tuple. An item is changed where it is, as a field is.

### A key made of two numbers

```sg
void main() {
    var grid = HashMap<(int, int), string>()
    grid.add((0, 0), "start")
    grid.add((2, 3), "treasure")
    print(grid[(2, 3)])
    print(grid.contains((1, 1)))
    var seen = HashSet<(string, int)>()
    _ = seen.add(("a", 1))
    _ = seen.add(("a", 1))
    print(seen.length())
}
```

```text
treasure
false
1
```

A tuple of numbers and texts is `IEquatable` and `IHashable`, so it is a key and an item of a set with nothing more
written.

### A list of pairs

```sg
(string name, int score) best(read List<(string, int)> scores) {
    var top = scores[0].clone()
    for i in 1..scores.length() {
        if scores[i].1 > top.1 {
            top = scores[i].clone()
        }
    }
    return top
}

void main() {
    var scores = List<(string, int)>()
    scores.add(("ada", 31))
    scores.add(("grace", 47))
    scores.add(("linus", 29))
    var winner = best(read scores)
    print($"{winner.name}: {winner.score}")
    print(scores)
}
```

```text
grace: 47
[("ada", 31), ("grace", 47), ("linus", 29)]
```

`best` reads the list's tuples by place, and gives back one with names. A tuple of a `string` is not copied on its
own, so the item kept is a clone.

### Taking apart what owns memory

```sg
(List<int> evens, List<int> odds) split(read List<int> numbers) {
    var evens = List<int>()
    var odds = List<int>()
    for n in numbers {
        if n % 2 == 0 {
            evens.add(n)
        } else {
            odds.add(n)
        }
    }
    return (evens, odds)
}

void main() {
    var (evens, odds) = split(read List<int> { 1, 2, 3, 4, 5 })
    evens.add(6)
    print(evens)
    print(odds)
    var person = ("Ada", 36)
    var (name, age) = read person
    print($"{name} is {age}")
    print(person)
}
```

```text
[2, 4, 6]
[1, 3, 5]
Ada is 36
("Ada", 36)
```

The lists are moved out of the tuple into `evens` and `odds`, which own them. `read person` lends the items
instead, and `person` keeps them.

### A tuple that may be missing, and a `Result` of one

```sg
(int, int)? find(read List<int> xs, int wanted) {
    for i in 0..xs.length() {
        if xs[i] == wanted {
            return ((int)i, xs[i] * 10)
        }
    }
    return null
}

Result<(int, int), string> parse(read string text) {
    var parts = List<string>()
    for part in text.split(",") {
        parts.add(part.clone())
    }
    if parts.length() != 2 {
        return Error("two numbers, with a comma")
    }
    return Ok((int.parse(parts[0]) ?? 0, int.parse(parts[1]) ?? 0))
}

Result<void, string> run() {
    var (x, y) = try parse("4,5")
    print(x * y)
    return Ok()
}

void main() {
    var (at, value) = find(read List<int> { 4, 8, 15 }, 8) ?? (-1, 0)
    print($"{at} {value}")
    _ = run()
}
```

```text
1 80
20
```

### Testing the items

```sg
nint? find(read List<int> items, int wanted) {
    for i in 0..items.length() {
        if items[i] == wanted {
            return i
        }
    }
    return null
}

string describe((int, bool) pair) {
    return match pair {
        (0, _) => "zero"
        (1 or 2, true) => "small and true"
        (n, flag) => $"{n} and {flag}".toString()
    }
}

void main() {
    print(describe((0, false)))
    print(describe((2, true)))
    print(describe((7, false)))
    var items = List<int> { 3, 7 }
    for wanted in (List<int> { 7, 8 }) {
        match (find(read items, wanted), wanted) {
            (null, missing) => print($"{missing} is not there")
            (at, found) => print($"{found} is at {at}")
        }
    }
    var pair = (0, "zero")
    if pair is (0, name) {
        print(name)
    }
}
```

```text
zero
small and true
7 and false
7 is at 1
8 is not there
zero
```

Each arm has a pattern for each item. `match (find(...), wanted)` makes a tuple of two values to test them
together; below the arm `(null, missing)`, `at` is not `null`, so it is written as a number. `is` lends the items
to the block of the `if`.

## What the compiler refuses

### An item read by its place when it has a name

```sg error
(int quotient, int remainder) divide(int a, int b) {
    return (a / b, a % b)
}

void main() {
    var result = divide(7, 2)
    print(result.0)
}
```

```text
error: the items of `(int quotient, int remainder)` have names, and the one at `.0` is `quotient`
  --> example.sg:7:18
 7 |     print(result.0)
   |                  ^
  hint: by its name: `.quotient`
```

### Names in the wrong order

```sg error
(int quotient, int remainder) divide(int a, int b) {
    return (a / b, a % b)
}

void main() {
    var (remainder, quotient) = divide(7, 2)
    print(remainder + quotient)
}
```

```text
error: `remainder` names the item at `.1` of `(int quotient, int remainder)`, and here it takes the item at `.0`, `quotient`
  the items are taken by their places, not by their names
  --> example.sg:6:10
 6 |     var (remainder, quotient) = divide(7, 2)
   |          ^^^^^^^^^
  hint: in the order of the tuple: `var (quotient, remainder) = divide(7, 2)`
```

### Items with other names

```sg error
void main() {
    (int width, int height) size = (3, 4)
    (int height, int width) turned = size
    print(turned)
}
```

```text
error: expected `(int height, int width)`, found `(int width, int height)`
  their items have the same types and other names: a name of an item says what the item is, and the two say it otherwise
  --> example.sg:3:38
 3 |     (int height, int width) turned = size
   |                                      ^^^^
  hint: take the items apart and put them together by their names: `var (a, b) = value`
```

### A tuple as the left side of `=`

```sg error
void main() {
    var a = 1
    var b = 2
    (a, b) = (b, a)
    print(a)
}
```

```text
error: the left side of an assignment must be a variable, a field or an item
  a tuple is a value, not a list of places: each place is given its value on its own line
  --> example.sg:4:5
 4 |     (a, b) = (b, a)
   |     ^^^^^^
  hint: to exchange two values: `swap(ref a, ref b)`; new names for the items of a tuple: `var (a, b) = ...`
```

### Types written in front of the names

```sg error
void main() {
    (int a, int b) = (1, 2)
    print(a + b)
}
```

```text
error: the items of a tuple are named with `var`, and take their types from it
  --> example.sg:2:5
 2 |     (int a, int b) = (1, 2)
   |     ^^^^^^^^^^^^^^
  hint: `var (a, b)`
```

### A tuple put in order

```sg error
void main() {
    print((1, 2) < (1, 3))
}
```

```text
error: `<` puts the values in order, and a tuple has no order
  a tuple is compared with `==` and `!=` only
  --> example.sg:2:11
 2 |     print((1, 2) < (1, 3))
   |           ^^^^^^^^^^^^^^^
  hint: compare the items one by one: `a.0 < b.0`
```

### A pattern that may not match, in `var`

```sg error
void main() {
    var pair = (0, 2)
    var (0, y) = pair
    print(y)
}
```

```text
error: `var (..)` names every item, and a value here would be a pattern that may not match
  a pattern that may not match is written in a `match` or after `is`
  --> example.sg:3:10
 3 |     var (0, y) = pair
   |          ^
  hint: `if pair is (0, y) { ... }`, or `match pair { (0, y) => ..., _ => ... }`
```

### A value no arm takes

```sg error
void main() {
    var pair = (1, true)
    match pair {
        (0, _) => print("zero")
        (_, true) => print("true")
    }
}
```

```text
error: this `match` does not handle `(int.MinValue..=-1, false)`
  --> example.sg:3:11
 3 |     match pair {
   |           ^^^^
  hint: add an arm for it, or `_ => ...` for everything else
```

### One item

```sg error
int twice((int) x) {
    return x * 2
}

void main() {
    print(twice(4))
}
```

```text
error: a tuple has two items or more
  --> example.sg:1:11
 1 | int twice((int) x) {
   |           ^^^^^
  hint: one value is written without parentheses: `int`
```
