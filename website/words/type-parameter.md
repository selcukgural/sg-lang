---
name: f<T>
kind: sign
summary: A type parameter: a function or a struct written once for any type, compiled once for each list of types it is used with.
see: where, struct, interface, List, Func, T?, read, async
learn: ../docs/learn/book/04-functions.md#functions-for-any-type
---

## Forms

| Form | What it is |
|---|---|
| `T larger<T>(T a, T b)` | a function with a type parameter `T`, written after its name |
| `B second<A, B>(A first, B other)` | several type parameters, apart by commas |
| `List<T>`, `T?`, `T*`, `shared T`, `(T, int)`, `read T[]`, `Func<T, bool>` | a type parameter where a type is written, in the signature and in the body |
| `larger(1, 2)` | a call: the types are found from the arguments |
| `larger<long>(1, 2)`, `none<string>()` | a call with its types written, all of them |
| `shapes.larger<int>(1, 2)` | one of a module, by its full name |
| `T larger<T>(T a, T b) where T : Comparable` | what the function asks of the type: see `where` |
| `a.compare(read b)`, `a.equals(read b)`, `a.clone()` | what a `where` gives by name: with `Comparable`, `Equatable`, `Clonable` |
| `public async T later<T>(T value) where T : Sendable` | `public` and `async` as on any function |
| `struct Stack<T> { List<T> items }` | a struct with a type parameter, written after its name |
| `struct Pair<K, V> : Copyable where K : Hashable` | several, with what the struct says of itself and asks of them |
| `struct Window<from items, T>` | after the source of what the struct borrows |
| `Stack<int>`, `Pair<int, string>`, `List<Stack<int>>` | the struct with its types, where a type is written |
| `Stack<int> { items = List<int>() }`, `Stack<int>.create()` | a value built and a function of the struct called, the types written |
| `Pair { first = 1, second = "a" }`, `Pair.of(1, "a")` | the same with the types found, from the fields and from the arguments |
| `bool has(read this, read T item) where T : Equatable` | a method that asks more of a type than its struct does |

## What it means

A function with type parameters is written once and works for any types: `T larger<T>(T a, T b)` takes two
values of one type, whatever it is, and gives one back. `T` is a name the function chooses, written in
PascalCase as the name of a type is; it is seen in the signature and the body of that function, and cannot be
the name of a type the function sees.

Each call says what the type parameters are. The types are found from the arguments, in the order these are
written: the first argument that names a type parameter says what it is, and the arguments after it are held
to that. A number written in the program is an `int` there, and one with a fraction a `double`; nothing but
the arguments is looked at, not the type the value of the call goes to. Where the arguments do not say a type
parameter, or another type is meant, the types are written between `<` and `>` after the name, all of them:
`larger<long>(1, 2)`.

The compiler makes a copy of the function for each list of types it is called with in the whole program, and
compiles each copy as a function written by hand for those types: nothing of a type parameter is left when
the program runs, no call through a table and no value in a box. A program grows by one copy for each list of
types. A panic and a debugger name a copy by the function and its types, `larger<int>`.

Inside the function a value of a type parameter is a value whose type is not known. It is moved, lent with
`read` and `ref`, kept in a field or a collection, returned, and let go of where it ends: a type with a
`dispose` runs it there, and a `StreamWriter` is closed as one in a list is. It is moved as a `string` is, and
used once. Anything more is asked for with `where`: a copy, `.clone()`, `==`, `<`, a key of a `HashMap`, its
text, going to another task. What `==` and `<` are short for is called by name too, the other value lent:
`a.equals(read b)` gives a `bool`, and `a.compare(read b)` an `int` that is negative when `a` comes first and
0 when the two are equal, in one call where `<` would be asked twice. A copy of the function calls what its
type has by that name: a fractional number is put in its total order, where `NaN` equals itself and comes
first, a distinct type is compared as its base, and a type with `==` and no `equals` of its own (a `T?`, a
tuple, a collection) with `==`. The body is checked where the function is written, against what its `where`
says, so a function that passes the check works for every type a call may give it; a function that is never
called is checked too. A call is then held to the `where`, and the error of a type that lacks an interface is
at the call.

The type in the place of a type parameter is one a value has for itself: a number, `bool`, `char`, `string`,
a struct, a union, an enum, a distinct type, a tuple, an array, a collection, a `T*`, a `T?`, a `shared T`,
and a type made of these. A borrow (`read T`, `ref T`, a slice), a type that carries a borrow and a formatted
text are not, since the function may keep the value, return it or let go of it; nor is a `Task` or a program
that runs, which the code that started it waits for. A type that the function writes something around must
take it: `T?` of a type that may be `null` already is no type, and neither is `shared T` of a value that is on
the heap already; such a call is an error at the call.

A struct with type parameters is written once too: `struct Stack<T>` holds values of one type, whatever it
is. Where a type is written the struct is written with its types, `Stack<int>`, and in its own body with its
type parameters, `Stack<T>`. Each list of types makes a struct of its own, laid out for those types as one
written by hand: a `Stack<int>` and a `Stack<string>` are two types, and nothing of `T` is left when the
program runs. A value is built with the types written, `Stack<int> { ... }`, or with none, and then they are
found from the values given to the fields, in the order these are written. A function of the struct is called
with the types written, `Stack<int>.create()`, or with them found from its arguments, `Pair.of(1, "a")`;
`Stack<int>(...)` calls its `create`. Nothing but the fields and the arguments is looked at.

The fields and the methods of the struct see its type parameters as types. A method is checked where it is
written, against the `where` of the struct, and may ask more with a `where` of its own, after its parameters:
`bool has(read this, read T item) where T : Equatable`. Such a method is a method of the structs whose types
have what it asks; a call of it on another one is an error at the call. A method is compiled for the types it
is called with, so one that nothing calls costs nothing.

An interface the struct is written with holds for the types that have it: `struct Pair<K, V> : Copyable` is
copied when `K` and `V` are, so a `Pair<int, int>` is copied and a `Pair<string, int>` moved; `Clonable`,
`Equatable`, `Hashable`, `Comparable` and `Formattable` likewise. A `compare`, an `equals`, a `format` or a
`clone` the struct writes for an interface sees its type parameters with that interface. An interface no type
could give the struct, as `Copyable` with a `T*` field, is an error where the struct is written. A generic
struct can be `Disposable`: its `dispose` runs where a value of it ends, whatever it holds. The text made for
a `Formattable` one names the struct without its types: `Pair { first = 1, second = 2 }`.

A struct and a function have type parameters. A union, an enum, an alias and a test have none, a method has
those of its struct and none of its own, and a struct laid out as C lays it out (`packed`, `align`, a union
of fields) is one type; `main`, an `export` function and a function of C are one function each, and take no
generic struct written with types. A struct that holds itself written with a larger type, as a `Grow<List<T>>`
in `Grow<T>`, has no last copy and is an error where it is written. Not in the language: an
interface of your own, a `where` that asks for a number (so no arithmetic on a `T`), a value made by the name
of a type parameter (`T()`, `T.MaxValue`), a cast to one, `raw T`, `atomic T` and `vector T[N]`, a number as a
parameter (`Buffer<N>`), and the name of a generic function as a `Func` value: it is many functions.

## Examples

### One function, several types

```sg
struct Version : Comparable, Formattable {
    int major
    int minor

    int compare(read this, read Version other) {
        if this.major != other.major {
            return this.major - other.major
        }
        return this.minor - other.minor
    }
}

T larger<T>(T a, T b) where T : Comparable {
    return a < b ? b : a
}

void main() {
    print(larger(3, 8))
    print(larger("pear", "apple"))
    print(larger(Version { major = 1, minor = 4 }, Version { major = 1, minor = 10 }))
}
```

```text
8
pear
Version { major = 1, minor = 10 }
```

### Values that are only moved

```sg
List<T> twoOf<T>(T first, T second) {
    var items = List<T>()
    items.add(first)
    items.add(second)
    return items
}

T? lastOf<T>(ref List<T> items) {
    return items.removeLast()
}

void main() {
    var names = twoOf("ada", "grace")
    print(names)
    print(lastOf(ref names) ?? "none")
    var boxes = twoOf(new 1, new 2)
    print(boxes.length())
}
```

```text
["ada", "grace"]
grace
2
```

### The types written in the call

```sg
T larger<T>(T a, T b) where T : Comparable {
    return a < b ? b : a
}

List<T> none<T>() {
    return List<T>()
}

void main() {
    long big = 5_000_000_000
    print(larger<long>(1, big))
    print(larger<double>(1, 2.5))
    var names = none<string>()
    names.add("first")
    print(names)
}
```

```text
5000000000
2.5
["first"]
```

### Several type parameters

```sg
(B, A) swapped<A, B>((A, B) pair) {
    var (first, second) = pair
    return (second, first)
}

B changed<A, B>(A value, Func<A, B> change) {
    return change(value)
}

string shown(int n) {
    return $"number {n}".toString()
}

void main() {
    print(swapped((1, "one")))
    print(changed(7, shown))
}
```

```text
("one", 1)
number 7
```

### A struct for any type

```sg
struct Stack<T> {
    List<T> items

    Stack<T> create() {
        return Stack<T> { items = List<T>() }
    }

    void push(ref this, T item) {
        this.items.add(item)
    }

    T? pop(ref this) {
        return this.items.removeLast()
    }

    int count(read this) {
        return (int)this.items.length()
    }
}

void main() {
    var numbers = Stack<int>.create()
    numbers.push(1)
    numbers.push(2)
    print(numbers.pop() ?? 0)
    print(numbers.count())
    var names = Stack<string>.create()
    names.push("ada")
    print(names.pop() ?? "none")
}
```

```text
2
1
ada
```

### An interface for the types that have it, and a method that asks more

```sg
struct Pair<K, V> : Copyable, Equatable, Formattable {
    K first
    V second

    Pair<K, V> of(K first, V second) {
        return Pair<K, V> { first = first, second = second }
    }

    bool sameFirst(read this, read Pair<K, V> other) where K : Equatable {
        return this.first == other.first
    }
}

void main() {
    var written = Pair<int, string> { first = 1, second = "one" }
    var found = Pair { first = 2, second = 2.5 }
    var called = Pair.of(1, "uno")
    print(written)
    print(found)
    var copy = found
    print(found == copy)
    print(written.sameFirst(read called))
}
```

```text
Pair { first = 1, second = "one" }
Pair { first = 2, second = 2.5 }
true
true
```

### A value let go of where the function ends

```sg
struct Guard : Disposable {
    string name

    void dispose(ref this) {
        print($"let go of {this.name}")
    }
}

T first<T>(T kept, T dropped) {
    return kept
}

void main() {
    var guard = first(Guard { name = "a" }, Guard { name = "b" })
    print($"kept {guard.name}")
}
```

```text
let go of b
kept a
let go of a
```

## What the compiler refuses

### More than the `where` asks for

```sg error
T sum<T>(T a, T b) {
    return a + b
}

void main() {
    print(sum(1, 2))
}
```

```text
error: operator `+` is not defined for `T` and `T`
  a value of `T` has what the `where` of `T` asks for: `==` with `Equatable`, `<` with `Comparable`; no `where` asks for arithmetic
  --> example.sg:2:12
 2 |     return a + b
   |            ^^^^^
```

### A value used twice

```sg error
List<T> twice<T>(T value) {
    var items = List<T>()
    items.add(value)
    items.add(value)
    return items
}

void main() {
    print(twice(1))
}
```

```text
error: `value` was moved and can no longer be used
  --> example.sg:4:15
 4 |     items.add(value)
   |               ^^^^^
  it was moved here:
  --> example.sg:3:15
 3 |     items.add(value)
   |               ^^^^^
```

### A type the arguments do not say

```sg error
List<T> none<T>() {
    return List<T>()
}

void main() {
    List<int> numbers = none()
    print(numbers)
}
```

```text
error: what `T` is in this call of `none` cannot be told from its arguments
  the types of a call are found from the types of its arguments alone, not from where its value goes
  --> example.sg:6:25
 6 |     List<int> numbers = none()
   |                         ^^^^
  hint: write them: `none<T>(...)`, with a type in the place of each name
```

### An argument of another type than the first one said

```sg error
T larger<T>(T a, T b) where T : Comparable {
    return a < b ? b : a
}

void main() {
    print(larger(1, 2.5))
}
```

```text
error: expected `int`, found `double`
  in this call `T` is `int`, as the arguments before this one say
  --> example.sg:6:21
 6 |     print(larger(1, 2.5))
   |                     ^^^
  hint: to have `T` be `double`, write the types of the call: `larger<double>(1, 2.5)`
```

### Some of the types written

```sg error
A first<A, B>(A a, B b) {
    return a
}

void main() {
    print(first<int>(1, "b"))
}
```

```text
error: `first<A, B>` takes 2 types, and 1 is written
  the types of a call are written all, or none of them: then they are found from the arguments
  --> example.sg:6:11
 6 |     print(first<int>(1, "b"))
   |           ^^^^^
```

### A borrow in the place of a type parameter

```sg error
T pass<T>(T value) {
    return value
}

void main() {
    var numbers = List<int> { 1 }
    var lent = pass<read List<int>>(read numbers)
    print(lent)
}
```

```text
error: `T` of `pass` cannot be `read List<int>`: it is a borrow
  the type in the place of a type parameter is one a value has for itself: the function may keep the value, return it or let go of it
  --> example.sg:7:21
 7 |     var lent = pass<read List<int>>(read numbers)
   |                     ^^^^^^^^^^^^^^
```

### A value made by the name of a type parameter

```sg error
T fresh<T>() {
    return T()
}

void main() {
    print(fresh<int>())
}
```

```text
error: `T` is a type parameter, and a value of it is not made by its name
  what a type parameter is, each call says, and so how a value of it is made
  --> example.sg:2:12
 2 |     return T()
   |            ^
  hint: take the value as a parameter of the function
```

### `T?` of a type that may be `null` already

```sg error
T? kept<T>(T value, bool keep) {
    if keep {
        return value
    }
    return null
}

void main() {
    int? missing = null
    var twice = kept(missing, true)
}
```

```text
error: `kept` cannot be called with `T` as `int?`: `??` is not a type: a value is either there or `null`
  --> example.sg:10:17
 10 |     var twice = kept(missing, true)
    |                 ^^^^^^^^^^^^^^^^^^^
  in `kept`, here:
  --> example.sg:1:1
 1 | T? kept<T>(T value, bool keep) {
   | ^^
```

### The name of a type as a type parameter

```sg error
struct Point {
    int x
}

Point pass<Point>(Point value) {
    return value
}

void main() {
    print(pass(1))
}
```

```text
error: `Point` is the name of a type already, so a type parameter cannot have it
  --> example.sg:5:12
 5 | Point pass<Point>(Point value) {
   |            ^^^^^
  the type of that name:
  --> example.sg:1:8
 1 | struct Point {
   |        ^^^^^
  hint: another name, as `T` or `TPoint`
```

### A generic function as a value

```sg error
T pass<T>(T value) {
    return value
}

void main() {
    var kept = pass
    print(kept(1))
}
```

```text
error: `pass` is written once for any `T`, so its name alone is not the address of one function
  a generic function is compiled once for each list of types it is called with
  --> example.sg:6:16
 6 |     var kept = pass
   |                ^^^^
  hint: a function of your own that calls it for one type has an address: `int passInt(int a) { return pass(a) }`
```

### A type that lacks what the struct asks

```sg error
struct Box<T> where T : Copyable {
    T value
}

void main() {
    var box = Box<string> { value = "a" }
}
```

```text
error: `Box` asks for a `Copyable` type as `T`, and `string` is not `Copyable`
  --> example.sg:6:19
 6 |     var box = Box<string> { value = "a" }
   |                   ^^^^^^
  asked for here:
  --> example.sg:1:15
 1 | struct Box<T> where T : Copyable {
   |               ^^^^^^^^^^^^^^^^^^
```

### A method called on a struct whose type lacks what the method asks

```sg error
struct Box<T> {
    T value

    bool same(read this, read Box<T> other) where T : Equatable {
        return this.value == other.value
    }
}

struct Handle {
    int number
}

void main() {
    var a = Box<Handle> { value = Handle { number = 1 } }
    var b = Box<Handle> { value = Handle { number = 1 } }
    print(a.same(read b))
}
```

```text
error: `same` asks for an `Equatable` type as `T`, and `Handle` is not `Equatable`
  --> example.sg:16:11
 16 |     print(a.same(read b))
    |           ^^^^^^^^^^^^^^
  asked for here:
  --> example.sg:4:45
 4 |     bool same(read this, read Box<T> other) where T : Equatable {
   |                                             ^^^^^^^^^^^^^^^^^^^
```

### The types of a struct that its fields do not say

```sg error
struct Box<T> {
    T value
}

void main() {
    Box<int> box = Box { }
}
```

```text
error: what `T` is in this `Box` cannot be told from the values of its fields
  the types of a struct are found from the values given to its fields, not from where the struct goes
  --> example.sg:6:20
 6 |     Box<int> box = Box { }
   |                    ^^^
  hint: write them: `Box<T> { ... }`, with a type in the place of each name
```

### A function that calls itself with a larger type each time

```sg error
int deep<T>(T value, int more) {
    if more == 0 {
        return 0
    }
    var wrapped = List<T>()
    wrapped.add(value)
    return 1 + deep(wrapped, more - 1)
}

void main() {
    print(deep(1, 3))
}
```

```text
error: the copies of `deep` call for one another without end
  a generic function is compiled once for each list of types it is called with, and here each copy calls for another one, 64 deep so far: `deep<List<List<List<List<List<List<List<List<List<List<List<...`
  --> example.sg:11:11
 11 |     print(deep(1, 3))
    |           ^^^^^^^^^^
  the call that asks for one more:
  --> example.sg:7:16
 7 |     return 1 + deep(wrapped, more - 1)
   |                ^^^^^^^^^^^^^^^^^^^^^^^
```
