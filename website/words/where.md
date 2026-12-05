---
name: where
kind: keyword
summary: Asks an interface of a type parameter of a function, a method, a struct or a union: what a value of the type can do there.
see: f<T>, interface, struct, List, HashMap, async, read
learn: ../docs/learn/book/04-functions.md#functions-for-any-type
---

## Forms

| Form | What it is |
|---|---|
| `T larger<T>(T a, T b) where T : IComparable` | after the parameters of a function, before its `{` |
| `where T : IHashable, IClonable` | several interfaces of one type parameter, apart by commas |
| `where K : IHashable where V : IClonable` | a `where` for each type parameter that is asked something |
| `read T pick<T>(read T a, read T b) from a, b where T : IComparable` | after `from`, when the function has one |
| `struct Tree<T> where T : IComparable {` | after the name of a struct or a union and its interfaces: asked of every `Tree<...>` |
| `bool has(read this, read T item) where T : IEquatable {` | after the parameters of a method: asked of the structs it is called on |
| `U pass<U>(read this, U item) where T : IEquatable where U : IClonable {` | of a type parameter of the method's own too |
| `where T : ICopyable` | a value of `T` is copied, and used again after it was given away |
| `where T : IClonable` | `.clone()`: a copy of the whole value |
| `where T : IEquatable` | `==` and `!=`, and `a.equals(read b)`; `contains` and `indexOf` of a `List<T>` |
| `where T : IHashable` | a key of a `HashMap`, an item of a `HashSet`; it is `IEquatable` too |
| `where T : IComparable` | `<`, `<=`, `>`, `>=`, and `a.compare(read b)`; `sort` and `binarySearch` of a `List<T>` |
| `where T : IFormattable` | `print` and `$"..."` write it |
| `where T : ISendable` | it goes to another task |

## What it means

`where` says what a function with type parameters asks of the types it is called with. Without it a value of
a type parameter is only moved, lent, kept and let go of; each interface a `where` names gives the body one
thing more to do with such a value, and holds every call to a type that can do it.

A `where` is written after the parameters of the function and its `from`, and before the `{` of its body. It
names one type parameter and, after a colon, the interfaces asked of it, apart by commas. A function with
several type parameters writes a `where` for each one that is asked something, each once; a `where` may start
a line of its own, written further in than the function. `where` is a word only there, and a name anywhere
else.

A struct with type parameters writes its `where` after its name and the interfaces it names, before its
`{`: what it asks holds in its fields and in every method, and a type written in the place of the type
parameter must have it, wherever the struct is written with types. A method of such a struct may ask more of
a type parameter of the struct in a `where` of its own, after its parameters: the method is one of the structs
whose types have it, and a call on another one is an error at the call. What the struct asks already is not
asked again by a method. A union with type parameters writes its `where` in the same place and by the same
rules. A method with type parameters of its own asks of them, and of those of its type, in the one `where`
list after its parameters.

The interfaces are the ones a type names after its colon: `ICopyable`, `IClonable`, `IEquatable`, `IHashable`,
`IComparable` and `IFormattable`, and `ISendable`, which a struct writes as `unsafe ISendable` and every type
without a borrow, a `shared checked` value, a task or a raw pointer is. `IHashable` holds `IEquatable`, as a key
is compared once its hash is found. `IDisposable` and `IClosable` are not asked for: a value of any type is let
go of where it ends.

A `where` asks for an interface of the program too, `where T : IShape`, alone or beside those of the language,
and with its module in front when it is of another module, `where T : shapes.IShape`. The body then calls the
methods the interface declares on a value of `T`, and those of every interface it is over. Only a struct, a
union or an enum that names the interface after its colon is given as that `T`: see `interface`.

What each one gives is the same for every type. `.clone()` of a value of a type parameter copies the whole
value: of a `T*` it gives a `T*` that owns a copy, and of a `shared T` one more owner, as the clone of a field
of that type does. `==` and `<` compare what the values hold, through a `T*` too. `IFormattable` writes the
value as `print` does, so a `T?` alone, which `print` does not write, is not `IFormattable`.

The body of the function is checked against its `where` where it is written: what a `where` does not ask for
is an error there, and its hint is the `where` to write. A call is checked against the `where` too: a type
that lacks an interface is an error at the call, which shows the `where`, and for a type of the program the
interface to add to it. A function that calls another one with its own type parameter asks for what the
other one asks for.

## Examples

### Asking for an order

```sg
T least<T>(read List<T> items) where T : IComparable, ICopyable {
    var best = items[0]
    for item in read items {
        if item < best {
            best = item
        }
    }
    return best
}

void sorted<T>(ref List<T> items) where T : IComparable {
    items.sort()
}

void main() {
    print(least(read List<int> { 3, 1, 2 }))
    print(least(read List<double> { 2.5, 0.5 }))
    var words = List<string> { "pear", "apple" }
    sorted(ref words)
    print(words)
}
```

```text
1
0.5
["apple", "pear"]
```

### A `where` for each type parameter

```sg
HashMap<K, List<V>> grouped<K, V>(List<V> items, Func<read V, K> keyOf)
    where K : IHashable
    where V : IClonable {
    var groups = HashMap<K, List<V>>()
    for item in read items {
        var key = keyOf(item)
        groups.getOrAdd(read key, List<V>()).add(item.clone())
    }
    return groups
}

int lengthOf(read string word) {
    return (int)word.length()
}

void main() {
    var groups = grouped(List<string> { "tea", "milk", "jam" }, lengthOf)
    print(groups.get(3) is not null)
    print(groups.length())
}
```

```text
true
2
```

### A copy of the whole value

```sg
(T, T) both<T>(T value) where T : IClonable {
    var copy = value.clone()
    return (value, copy)
}

struct Name : IClonable, IFormattable {
    string text
}

void main() {
    print(both("text"))
    print(both(7))
    print(both(Name { text = "ada" }))
    print(both(List<int> { 1, 2 }))
    var (first, second) = both(new 4)
    print(first == second)
}
```

```text
("text", "text")
(7, 7)
(Name { text = "ada" }, Name { text = "ada" })
([1, 2], [1, 2])
true
```

### Written as text

```sg
string labelled<T>(read string label, read T value) where T : IFormattable {
    return $"{label}: {value}".toString()
}

void main() {
    print(labelled("count", read 3))
    print(labelled("names", read List<string> { "a", "b" }))
}
```

```text
count: 3
names: ["a", "b"]
```

### To another task and back

```sg
async T later<T>(T value) where T : ISendable {
    await Task.delay(1)
    return value
}

List<T> relayed<T>(List<T> items) where T : ISendable {
    var channel = Channel<T>(4)
    var sender = channel.sender()
    var out = List<T>()
    for item in items {
        _ = sender.send(item)
        var got = channel.receive()
        if got is not null {
            out.add(got)
        }
    }
    return out
}

void main() {
    print(later("from a task").wait())
    print(relayed(List<int> { 1, 2, 3 }))
}
```

```text
from a task
[1, 2, 3]
```

## What the compiler refuses

### What no `where` asks for

```sg error
bool alike<T>(read T a, read T b) {
    return a == b
}

void main() {
    print(alike(read 1, read 2))
}
```

```text
error: `==` compares the values, and `T` is not asked to be `IEquatable`
  --> example.sg:2:12
 2 |     return a == b
   |            ^^^^^^
  hint: ask for it after the parameters of the function: `where T : IEquatable`
```

### One interface more

```sg error
bool before<T>(read T a, read T b) where T : IEquatable {
    return a < b
}

void main() {
    print(before(read 1, read 2))
}
```

```text
error: `<` puts the values in order, and `T` is not asked to be `IComparable`
  --> example.sg:2:12
 2 |     return a < b
   |            ^^^^^
  hint: ask for it: `where T : IEquatable, IComparable`
```

### A type that lacks the interface

```sg error
struct Point {
    int x
}

T larger<T>(T a, T b) where T : IComparable {
    return a < b ? b : a
}

void main() {
    var point = larger(Point { x = 1 }, Point { x = 2 })
    print(point.x)
}
```

```text
error: `larger` asks for an `IComparable` type as `T`, and `Point` is not `IComparable`
  --> example.sg:10:24
 10 |     var point = larger(Point { x = 1 }, Point { x = 2 })
    |                        ^^^^^^^^^^^^^^^
  asked for here:
  --> example.sg:5:23
 5 | T larger<T>(T a, T b) where T : IComparable {
   |                       ^^^^^^^^^^^^^^^^^^^^^
  hint: add `: IComparable` to the definition and write `int compare(read this, read Point other)`
```

### A function that asks for less than the one it calls

```sg error
T larger<T>(T a, T b) where T : IComparable {
    return a < b ? b : a
}

T largest<T>(T a, T b, T c) {
    return larger(larger(a, b), c)
}

void main() {
    print(largest(1, 2, 3))
}
```

```text
error: `larger` asks for an `IComparable` type as `T`, and `T` is not `IComparable`
  --> example.sg:6:26
 6 |     return larger(larger(a, b), c)
   |                          ^
  asked for here:
  --> example.sg:1:23
 1 | T larger<T>(T a, T b) where T : IComparable {
   |                       ^^^^^^^^^^^^^^^^^^^^^
  hint: ask for it after the parameters of the function: `where T : IComparable`
```

### A value that may not go to another task

```sg error
async T later<T>(T value) {
    return value
}

void main() {
    print(later(1).wait())
}
```

```text
error: the async function `later` returns a `T`, which cannot come back from a task: what `T` is, each call says, and its `where` does not ask that it may go to another task: `where T : ISendable`
  what goes to another task, comes back from one or is held by a `locked` value owns all it holds: no borrow, no `shared checked` value, no `Task`
  --> example.sg:1:7
 1 | async T later<T>(T value) {
   |       ^
```

### A name that is no interface

```sg error
T pass<T>(T value) where T : Comparible {
    return value
}

void main() {
    print(pass(1))
}
```

```text
error: there is no interface named `Comparible`
  --> example.sg:1:30
 1 | T pass<T>(T value) where T : Comparible {
   |                              ^^^^^^^^^^
  hint: `IComparable`
```

### `IDisposable`

```sg error
T pass<T>(T value) where T : IDisposable {
    return value
}

void main() {
    print(pass(1))
}
```

```text
error: a `where` does not ask for `IDisposable`
  a value of any type is let go of when it ends, whatever `T` is, so there is nothing to ask for
  --> example.sg:1:30
 1 | T pass<T>(T value) where T : IDisposable {
   |                              ^^^^^^^^^^
```

### A `where` of another name

```sg error
T pass<T>(T value) where U : ICopyable {
    return value
}

void main() {
    print(pass(1))
}
```

```text
error: `U` is not a type parameter of `pass`
  --> example.sg:1:26
 1 | T pass<T>(T value) where U : ICopyable {
   |                          ^
  hint: its type parameters: `T`
```

### Two `where` of one type parameter

```sg error
T pass<T>(T value) where T : ICopyable where T : IEquatable {
    return value
}

void main() {
    print(pass(1))
}
```

```text
error: `T` has a `where` already
  --> example.sg:1:46
 1 | T pass<T>(T value) where T : ICopyable where T : IEquatable {
   |                                              ^
  the other one:
  --> example.sg:1:20
 1 | T pass<T>(T value) where T : ICopyable where T : IEquatable {
   |                    ^^^^^^^^^^^^^^^^^^^
  hint: one `where` names every interface of a type parameter: `where T : IComparable, IHashable`
```

### `where` before `from`

```sg error
read T pick<T>(read T a, read T b) where T : IComparable from a, b {
    return a < b ? b : a
}

void main() {
    print(pick(read 1, read 2))
}
```

```text
error: what a returned borrow comes from is written before the `where`
  --> example.sg:1:58
 1 | read T pick<T>(read T a, read T b) where T : IComparable from a, b {
   |                                                          ^^^^
  hint: `pick(...) from ... where ...`
```
