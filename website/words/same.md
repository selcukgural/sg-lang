---
name: same
kind: keyword
summary: same(a, b): whether two shared values point to one object, where == compares what they hold.
see: shared, share, weak, new
learn: ../docs/learn/book/07-ownership.md#several-owners-shared-t-and-weak-t
---

## Forms

| Form | What it is |
|---|---|
| `same(a, b)` | `true` when the two owners point to the same value, `false` when they point to two |
| `a == b` | whether the two values are equal, the same object or not; needs `IEquatable` |

## What it means

Two `shared` owners may point to one value, made once with `new shared` and given again with `share`, or to two
values that happen to be equal. `same` asks the first question, which is about where the values are; `==`
asks the second, which is about what they hold, on a `shared` value as on any other. C# asks the first with
`ReferenceEquals`, Rust with `Rc::ptr_eq`.

Both arguments are `shared` values of one type. They are only looked at: neither is moved, so no `read` is
needed in front of them, and no owner is added. A `T?` is tested for `null` first, and a `weak` look is turned
into an owner with `share w`, which may be `null`.

`same` costs a comparison of two addresses. It works on a type that is not `IEquatable` too, such as a node of a
graph whose roads point back to it, for which the compiler cannot make `==`.

`same` is a function of the language: a function, a static or a const of the program cannot be named `same`.

## Examples

### One value, or two equal ones

```sg
struct City : IEquatable {
    string name
}

void main() {
    var ankara = new shared City { name = "Ankara" }
    var capital = share ankara
    var other = new shared City { name = "Ankara" }
    print($"{same(ankara, capital)} {same(ankara, other)}")
    print($"{ankara == capital} {ankara == other}")
}
```

```text
true false
true true
```

### Finding a node in a graph

```sg
struct Node {
    string name
    List<shared Node> next
}

bool reaches(shared Node from, shared Node goal) {
    for n in read from.next {
        if same(n, goal) {
            return true
        }
    }
    return false
}

void main() {
    var end = new shared Node { name = "end", next = List<shared Node>() }
    var middle = new shared Node { name = "middle", next = List<shared Node> { share end } }
    var start = new shared Node { name = "start", next = List<shared Node> { share middle } }
    print(reaches(share start, share middle))
    print(reaches(share start, share end))
}
```

```text
true
false
```

`Node` is not `IEquatable`, so `==` is refused on it; `same` needs nothing of the type.

## What the compiler refuses

### A value that is not `shared`

```sg error
void main() {
    var a = List<int> { 1 }
    var b = List<int> { 1 }
    print(same(a, b))
}
```

```text
error: `same` tells whether two `shared` values point to one object, and this is `List<int>`
  --> example.sg:4:16
 4 |     print(same(a, b))
   |                ^
  hint: `==` compares what two values hold
```

### A `weak` look

```sg error
struct Node {
    int v
}

void main() {
    var a = new shared Node { v = 1 }
    var w = weak a
    print(same(a, w))
}
```

```text
error: a `weak` value may point to nothing any more; `same` compares two `shared` values
  --> example.sg:8:19
 8 |     print(same(a, w))
   |                   ^
  hint: `share w` gives a `shared` one, or `null` if it is gone
```

### `==` on a type that is not `IEquatable`

```sg error
struct Node {
    int v
}

void main() {
    var a = new shared Node { v = 1 }
    var b = new shared Node { v = 1 }
    print(a == b)
}
```

```text
error: `==` compares the values, and `Node` is not `IEquatable`
  `==` looks at what two `shared` values point to; `same` tells whether they point to one object
  --> example.sg:8:11
 8 |     print(a == b)
   |           ^^^^^^
  hint: `same(a, b)`, or add `IEquatable` to the definition: `Node : IEquatable`
```
