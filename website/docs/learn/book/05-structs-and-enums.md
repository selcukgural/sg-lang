---
title: Structs, enums and unions
description: Your own types, the methods on them, the interfaces they take, built in and your own, and the match that looks inside them.
sidebar_position: 5
---

# Structs, enums and unions

A struct puts several values together under one name, and a tuple holds a few together without one. An enum is a value that is one of a list of names. A
union is a value that is one of several variants, and each variant can carry values of its own. Between them
they describe almost all the data of a program, and `match` is how a program looks inside them.

## Structs and their fields

```sg
struct Server : IFormattable {
    string host = "localhost"
    int port = 8080
    bool secure
}

void main() {
    var local = Server { secure = false }
    var remote = Server { host = "example.org", port = 443, secure = true }
    print(local)
    print(remote.host)
    remote.port = 8443
    print(remote.port)
}
```

It prints:

```text
Server { host = "localhost", port = 8080, secure = false }
example.org
8443
```

A field is written type first, one per line. A struct is built by naming its fields, `Server { port = 443, ... }`,
in any order. A field with a default value may be left out, and gets the default. A default is a value the
compiler can find on its own when it compiles the program (a number, a text, a const, a call it can run then),
`null`, or an empty collection.

A field without a default must be given. Every field gets a value when the struct is built, so there is never
memory that holds whatever happened to be there:

```sg error
struct Server {
    string host = "localhost"
    int port = 8080
    bool secure
}

void main() {
    var local = Server { port = 80 }
}
```

```text
error: `Server` is missing `secure`
  every field gets a value; there is no uninitialized memory
  --> example.sg:8:17
 8 |     var local = Server { port = 80 }
   |                 ^^^^^^^^^^^^^^^^^^^^
```

## A copy with some fields changed: `with`

```sg
struct Point : ICopyable, IFormattable {
    int x
    int y
}

struct Label : IFormattable {
    string text
    int size
}

void main() {
    var p = Point { x = 1, y = 2 }
    var q = p with { x = 5 }
    print(p)
    print(q)

    var title = Label { text = "Report", size = 12 }
    var big = title with { size = 24 }
    print(big)
}
```

It prints:

```text
Point { x = 1, y = 2 }
Point { x = 5, y = 2 }
Label { text = "Report", size = 24 }
```

`p with { x = 5 }` is a new value, with the fields you write changed and the others as they were. An `ICopyable`
value such as `Point` is copied, so `p` is still there. Any other value is moved into the new one: after
`title with { ... }`, `title` can no longer be used, and the compiler says so if you try. Nothing is copied that
you did not ask for.

## Methods

A method is written inside the body of its type. Its first parameter is `this`, and the way it is written says
what the method does with the value it is called on:

```sg
struct Counter : IFormattable {
    string name
    int count

    Counter create(string name) {
        return Counter { name = name, count = 0 }
    }

    int value(read this) {
        return this.count
    }

    void add(ref this, int by) {
        this.count += by
    }

    string finish(this) {
        return $"{this.name}: {this.count}".toString()
    }
}

void main() {
    var hits = Counter("hits")
    hits.add(2)
    hits.add(3)
    print(hits.value())
    var report = hits.finish()
    print(report)
}
```

It prints:

```text
5
hits: 5
```

- `read this` looks at the value and changes nothing.
- `ref this` may change it: `this.count += by`.
- `this` alone takes the value itself, so the method owns it and the caller's variable is moved. After
  `hits.finish()`, `hits` is gone. (On an `ICopyable` type the method gets a copy instead.)
- A function without `this` belongs to the type and is called on it: `Counter.create("hits")`. A function
  named `create` is the type's constructor, and `Counter("hits")` is short for `Counter.create("hits")`.

Fields are always reached through `this.`, so a field and a local variable never look alike.

The compiler holds callers to these promises. A value lent with `read` cannot be given to a method that takes
`ref this`:

```sg error
struct Counter {
    string name
    int count

    void add(ref this, int by) {
        this.count += by
    }
}

void show(read Counter counter) {
    counter.add(1)
}

void main() {
    var hits = Counter { name = "hits", count = 0 }
    show(read hits)
}
```

```text
error: `add` takes `ref this`, but this value is reached through a `read` borrow
  --> example.sg:11:5
 11 |     counter.add(1)
    |     ^^^^^^^
  hint: take the value as `ref` instead of `read`
```

What `read`, `ref` and moving mean in full is the subject of [Ownership and borrowing](./07-ownership.md).

## Built-in interfaces

A type says what it can do by naming interfaces after a colon: `struct Point : ICopyable, IFormattable`. Nothing is
there unless you ask for it, so you never pay for a copy, a comparison or a hash you did not want. The
compiler writes the code for each interface from the fields, unless you write a method of your own.

The name of an interface starts with `I` and a capital letter, and only an interface is named so: a struct
called `IShape` is an error, and its hint is `Shape`. Where you read a signature, the `I` tells an interface
from a type. `IoError` and `Id` are names like any other.

| Interface | What it gives | What it asks for |
|---|---|---|
| `ICopyable` | The value is copied where another would be moved | Every field is `ICopyable` (numbers, `bool`, `char`, other `ICopyable` types) |
| `IClonable` | `.clone()`, a copy that owns its own memory, and `makeUnique` on a `shared` value of it | Every field can be cloned (not a `raw T`, an `IDisposable` value or a borrow), or your own `T clone(read this)` |
| `IFormattable` | `print`, `$"{value}"` and the writers take it | Every field is `IFormattable`, or your own `void format(read this, ref Formatter f)` |
| `IEquatable` | `==` and `!=`, `indexOf` and `contains` on a list | Every field is `IEquatable`, or your own `bool equals(read this, read T other)` |
| `IHashable` | The type can be a key of a `HashMap` and an item of a `HashSet` | The type is `IEquatable` too, and every field is `IHashable` |
| `IComparable` | `<`, `<=`, `>`, `>=`, `sort` and `binarySearch` | Your own `int compare(read this, read T other)`: negative if this comes first, 0 if equal |

A text owns memory on the heap, so copying one means allocating, which SG never does behind your back. A struct
with a `string` field cannot be `ICopyable`, and the compiler says why:

```sg error
struct User : ICopyable {
    int id
    string name
}

void main() {
}
```

```text
error: `User` cannot be `ICopyable`: its field `name` is a `string`, and a `string` is not `ICopyable`
  a `string` owns memory on the heap; a copy would have to allocate, and that is written `.clone()`
  --> example.sg:3:5
 3 |     string name
   |     ^^^^^^
```

Here is one type with four of them, writing its own `format` and `compare`, and taking `==` and the hash from
its fields:

```sg
struct Version : ICopyable, IFormattable, IEquatable, IHashable, IComparable {
    int major
    int minor

    int compare(read this, read Version other) {
        if this.major != other.major {
            return this.major.compare(other.major)
        }
        return this.minor.compare(other.minor)
    }

    void format(read this, ref Formatter f) {
        f.write($"v{this.major}.{this.minor}")
    }
}

void main() {
    var old = Version { major = 1, minor = 9 }
    var next = Version { major = 2, minor = 0 }
    print($"{old} < {next}: {old < next}")
    print(old == Version { major = 1, minor = 9 })

    var versions = List<Version> { next, Version { major = 1, minor = 2 }, old }
    versions.sort()
    print(versions)

    var released = HashSet<Version>()
    print(released.add(old))
    print(released.contains(Version { major = 1, minor = 9 }))
}
```

It prints:

```text
v1.9 < v2.0: true
true
[v1.2, v1.9, v2.0]
true
true
```

`this.major.compare(other.major)` is used instead of `this.major - other.major`, which would overflow for numbers
far apart. A fractional number is not `IHashable`, so a struct with a `double` field cannot be either; and for
now an `IHashable` type takes its `equals` and its hash from its fields, not from methods you write.

Two more interfaces, `IDisposable` and `IClosable`, run code when a value ends: closing a file, giving back what a
library of C made.

## Structs for any type

A queue of jobs and a queue of numbers are the same struct but for the type of what waits in them. A struct
written with a *type parameter* after its name is written once for any type, as a
[function](04-functions.md#functions-for-any-type) is:

```sg
struct Queue<T> {
    List<T> waiting
    int taken

    Queue<T> create() {
        return Queue<T> { waiting = List<T>(), taken = 0 }
    }

    void add(ref this, T item) {
        this.waiting.add(item)
    }

    // The next one in line, lent; `null` when none waits.
    read T? next(ref this) {
        if this.taken == (int)this.waiting.length() {
            return null
        }
        this.taken += 1
        return this.waiting[this.taken - 1]
    }

    bool has(read this, read T item) where T : IEquatable {
        for at in this.taken..(int)this.waiting.length() {
            if this.waiting[at] == item {
                return true
            }
        }
        return false
    }
}

void main() {
    var jobs = Queue<string>.create()
    jobs.add("build")
    jobs.add("test")
    print(jobs.next() ?? "none")
    print(jobs.has("test"))
    var numbers = Queue<int>.create()
    numbers.add(7)
    print(numbers.next() ?? 0)
    print(numbers.next() ?? 0)
}
```

```text
build
true
7
0
```

`Queue<T>` is not a type yet: `Queue<string>` and `Queue<int>` are, each a struct of its own, laid out for
its type as if it were written by hand. Where a type is written the struct has its types, also in its own
body, where they are its type parameters: `Queue<T>`. The fields and the methods see `T` as a type whose
values are moved, lent, kept and let go of, and nothing more unless a `where` asks for it. `has` compares
two values, so it asks for `IEquatable` in a `where` of its own, after its parameters: it is a method of the
queues whose type can be compared, and calling it on a queue of another type is an error at the call. A
`where` after the name of the struct asks of every type the struct is written with:
`struct Tree<T> where T : IComparable`.

The types can be left out where the values say them. A struct built field by field finds them from the
values of its fields, and a function of the struct from its arguments:

```sg
struct Pair<K, V> : ICopyable, IEquatable, IFormattable {
    K first
    V second

    Pair<K, V> of(K first, V second) {
        return Pair<K, V> { first = first, second = second }
    }

    bool sameFirst(read this, read Pair<K, V> other) where K : IEquatable {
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

`Pair { first = 2, second = 2.5 }` is a `Pair<int, double>`, and `Pair.of(1, "uno")` a `Pair<int, string>`.
Nothing but the fields and the arguments is looked at: `Pair<int, int> p = Pair { }` does not say the types,
and `Queue.create()`, which takes nothing, is written `Queue<string>.create()`.

What the struct says after its colon holds for the types that have it: a `Pair<int, double>` is `ICopyable`
because an `int` and a `double` are, and a `Pair<int, string>` is moved, as a `string` is. The same goes for
`IClonable`, `IEquatable`, `IHashable`, `IComparable` and `IFormattable`.

A method is compiled for the types it is called with, so a struct with twenty methods costs a program only
the ones it calls. A union of variants takes type parameters in the same way, `union Option<T>`: a variant
says the types by what it carries, `Option.Some(3)`, and one that carries nothing is written with them,
`Option<int>.None`. A method may have type parameters of its own after its name,
`List<U> map<U>(read this, Func<read T, U> change)`, called as a generic function is. An enum has none. The
reference page of `f<T>` lists every form and every error.

## Interfaces of your own

The interfaces above are the language's. A program declares its own with `interface`: the methods a type
must have, each written as its signature, without a body.

```sg
interface IShape {
    double area(read this)
    read string name(read this)
}

struct Square : IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }

    read string name(read this) {
        return "square"
    }
}

struct Disc : IShape {
    double radius

    double area(read this) {
        return 3.0 * this.radius * this.radius
    }

    read string name(read this) {
        return "disc"
    }
}

void describe<T>(read T shape) where T : IShape {
    print($"a {shape.name()} of {shape.area()}")
}

void main() {
    describe(read Square { side = 2.0 })
    describe(read Disc { radius = 1.0 })
}
```

```text
a square of 4
a disc of 3
```

`Square` and `Disc` name `IShape` after their colon and write both methods, each as the interface declares
it: the same `this`, the same parameters and the same result. Leave one out, or give it another type, and the
error shows the signature to write. A type is an `IShape` only by naming it; methods of the right names are
not enough.

`describe` is written once for any type that has `IShape`. It is compiled for `Square` and again for `Disc`,
so `shape.area()` costs what a call of `Square.area` costs.

An interface of your own is the type of a value too. `read IShape` and `ref IShape` lend a value of any type
that has the interface, and `IShape*` owns one on the heap: the three forms every value has, with the rules
you know. A value goes into them where it is given, with nothing written.

```sg
interface IShape {
    double area(read this)
    read string name(read this)
}

struct Square : IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }

    read string name(read this) {
        return "square"
    }
}

struct Disc : IShape {
    double radius

    double area(read this) {
        return 3.0 * this.radius * this.radius
    }

    read string name(read this) {
        return "disc"
    }
}

void describe(read IShape shape) {
    print($"a {shape.name()} of {shape.area()}")
}

void main() {
    var square = Square { side = 2.0 }
    describe(read square)

    var shapes = List<IShape*>()
    shapes.add(new square)
    shapes.add(new Disc { radius = 1.0 })
    double total = 0.0
    for shape in read shapes {
        total += shape.area()
    }
    print(total)
}
```

```text
a square of 4
7
```

This `describe` is compiled once and takes any shape; the call finds the method of the type behind the value
while the program runs, at the cost of one call through a table. The list owns shapes of two types, which
no `List<T>` could. Which to write: a parameter takes the interface as a type, `read IShape`, and `where T :
IShape` is for a function that has to keep the type, to give it back or to hold a `List<T>` of it.

Through an interface a value has the methods the interface declares and nothing else: no fields, and it is
not printed or compared through it. When an `IShape*` ends, the value behind it ends as any value of its
type does.

An interface holds signatures and nothing else: no fields, no bodies, no functions without `this`. Its name
starts with `I` and a capital letter, as every interface's does. It can be over others,
`interface ISolid : IShape`, and a type that names `ISolid` then writes the methods of both; over one of the
language too, `interface IShape : IFormattable`, and the type that names it is `IFormattable` by that.
`Self` in a signature stands for the type that has the interface. The reference page of `interface` has every form and
every error.

## Tuples

A struct is declared before it is used. For a few values held together for a moment, such as what a function
gives back when it has two things to say, a tuple needs nothing declared: its type is the types of its items in
parentheses, and a comma in parentheses makes one.

```sg
(int quotient, int remainder) divide(int a, int b) {
    return (a / b, a % b)
}

void main() {
    var result = divide(17, 5)
    print(result.quotient)
    var (q, r) = divide(9, 4)
    print($"{q} rest {r}")

    var point = (3, "three")
    print(point.0)
    print(point)
}
```

It prints:

```text
3
2 rest 1
3
(3, "three")
```

The items of `(int quotient, int remainder)` have names, and each is read by its name. Those of `(3, "three")`
have none, and are read by their places, `point.0` and `point.1`. `var (q, r) = ...` gives the items names of
your own, in their order; `_` passes one over. A tuple is `ICopyable`, `IEquatable`, `IHashable`, `IClonable` and
`IFormattable` when each of its items is, so it is compared with `==`, made a key of a `HashMap` and printed with
nothing written for it. It has no order and no methods: when the values stay together, or need methods, a struct
names them.

## Enums

An enum lists names, one per line: its variants. A value of it is one of them, written with the enum's name in
front:

```sg
enum Light : ICopyable, IFormattable, IEquatable {
    Red
    Yellow
    Green
}

void main() {
    var light = Light.Red
    print(light)
    print(light == Light.Green)
}
```

It prints:

```text
Red
false
```

## Unions

A union lists its variants, one per line, and a variant carries values, named and typed like parameters, or
nothing. The union may have methods after them:

```sg
union Shape : IFormattable {
    Circle(int radius)
    Rect(int width, int height)
    Empty

    int area(read this) {
        return match this {
            Circle(r) => 3 * r * r
            Rect(w, h) => w * h
            Empty => 0
        }
    }
}

void main() {
    var shapes = List<Shape> { Shape.Circle(2), Shape.Rect(3, 4), Shape.Empty }
    for shape in read shapes {
        print($"{shape}: {shape.area()}")
    }
}
```

It prints:

```text
Circle(2): 12
Rect(3, 4): 12
Empty: 0
```

A variant is built with the union's name in front: `Shape.Circle(2)`, `Shape.Empty`. A `Shape` takes the room of
its largest variant plus a tag that says which one it holds, and it lives where the variable is, with no
allocation. This is what other languages do with a class hierarchy, Rust with an `enum` whose variants carry
data. The variants of an enum carry nothing and those of a union carry data, so each is written one way: an
enum with a variant that carries a value is an error whose hint is `union`. A union whose lines are fields
(`uint word`) is C's, which does not know what it holds; it is in [Working with C](11-c.md).

## Enums with numbers

An enum can stand for numbers, as the values of a file format or a protocol do. It names its integer type first,
and its variants carry nothing:

```sg
enum Block : byte, ICopyable, IFormattable {
    Extension = 0x21
    Image = 0x2C
    Trailer = 0x3B
}

enum Level : int, ICopyable, IComparable, IFormattable {
    High = 30
    Low = 10
    Middle
}

string describe(byte code) {
    return match Block.fromValue(code) {
        null => $"no block starts with {code:x2}".toString()
        var block => $"{block} starts with {(byte)block:x2}".toString()
    }
}

void main() {
    print((byte)Block.Image)
    print(describe(0x3B))
    print(describe(0x00))

    print((int)Level.Middle)
    print(Level.Low < Level.High)
    var levels = List<Level> { Level.High, Level.Middle, Level.Low }
    levels.sort()
    print(levels)
}
```

It prints:

```text
44
Trailer starts with 3b
no block starts with 00
11
true
[Low, Middle, High]
```

A variant without a number has one more than the variant above (`Middle` is 11). A cast, `(byte)block`, gives
the number. The other way can fail, so `Block.fromValue(b)` gives a `Block?`: the variant, or `null` for a byte
no variant has. `IComparable` on such an enum orders by the numbers, with no `compare` to write. An enum without
numbers has none to give: `(int)Shape.Empty` is a compile error, since the order of the lines is not a number.

## Distinct types: `distinct`

Two numbers that mean different things are still two numbers to the compiler: an id of a user is given where
an id of an order is taken, and nothing says so. `distinct Name = Type` makes a number type under a name of its
own, which mixes with no other number:

```sg
distinct UserId = long
distinct OrderId = long
distinct Cents = long

struct Order {
    OrderId id
    UserId buyer
    Cents total
}

Cents withTax(Cents price) {
    return price + price / 5
}

void cancel(OrderId order) {
    print($"order {order} cancelled")
}

void main() {
    var order = Order { id = 1007, buyer = 42, total = withTax(1500) }
    print(order.total)
    cancel(order.id)

    long paid = 2000
    Cents change = (Cents)paid - order.total
    print(change)
    print((long)change * 2)
}
```

It prints:

```text
1800
order 1007 cancelled
200
400
```

A number written in the program takes the type where one is expected: `1007`, `42`, `1500` and the `5` of
`price / 5`. Between two values of the one type a distinct type has the operators of its base, and the result
is of the type again. Any other number needs a cast, to the type or from it: `(Cents)paid`, `(long)change`. The
cast follows the rules of the base, so a value that does not fit panics as it would there. What is cast may be
a value in parentheses: `(Cents)(paid * 2)`.

Given the wrong id, the program does not compile:

```sg error
distinct UserId = long
distinct OrderId = long

void cancel(OrderId order) {
    print($"order {order} cancelled")
}

void main() {
    UserId buyer = 42
    cancel(buyer)
}
```

```text
error: expected `OrderId`, found `UserId`
  --> example.sg:10:12
 10 |     cancel(buyer)
    |            ^^^^^
  hint: `OrderId` is a type of its own, which no other number becomes without a cast: `(OrderId)buyer`
```

A distinct type is made of an integer type or a fractional one, and nothing else: a text under a name of its
own is a struct of one field. It is written, compared, ordered and hashed as its base is, so it prints as the
number and is the key of a `HashMap`; an integer one is an index and counts a range, `for slot in 0..last`. It
has none of the methods of its base: `((long)change).abs()` calls one. In compiled code it is its base, with
nothing added, also in a signature of C. `sg help distinct` has the rest. An
[`alias`](09-modules.md#type-aliases-alias) is the other choice: a second name for the same type, which mixes
freely.

## Sets of flags: `flags enum`

The value of an enum is one of its variants. Some values are several of them at once: a file that may be read
and written, a text that is bold and italic. `flags enum` makes an enum whose value is a set of its variants,
each a bit of the unsigned integer type it names:

```sg
flags enum Access : byte {
    Read
    Write
    Exec
    All = Read | Write | Exec
}

struct File {
    string name
    Access access
}

void main() {
    var file = File { name = "run.sh", access = Access.Read | Access.Exec }
    print(file.access)
    if file.access.has(Access.Exec) && !file.access.has(Access.Write) {
        print($"{file.name} runs and is not written")
    }
    file.access |= Access.Write
    print(file.access == Access.All)
    file.access &= ~Access.Exec
    print(file.access)
    print((byte)file.access)
    print(Access.fromValue(5) ?? Access.none())
    print(Access.fromValue(8) is null)
}
```

It prints:

```text
Read | Exec
run.sh runs and is not written
true
Read | Write
3
Read | Exec
true
```

`Read`, `Write` and `Exec` are the bits 1, 2 and 4: a flag with nothing written is the bit after the flags
above it. `All` is a name for the three, written with the flags above it. `|` joins two sets, `&` keeps the
flags of both, `^` those of one alone, and `~` gives the flags of the enum that a set does not have, so
`&= ~Access.Exec` takes a flag out. `has` asks whether a set has every flag it is given, `isEmpty` whether it has
none, and `Access.none()` is the set with no flag. A set is written as its flags, and compared with `==`.

A cast gives the bits as a number. The other way a number may have a bit that is no flag, so
`Access.fromValue(n)` gives an `Access?`: the set, or `null`. A set is copied, compared, hashed and written with
nothing more said, and takes no interface. It is no one variant, so `match` does not take it: a flag is asked
for with `has`. The rest is on the page of `flags`.

## `match`

`match` looks at a value and runs the first arm whose pattern fits. It must cover every variant, so adding a
variant to a union or an enum shows you every place that has to handle it:

```sg error
union Shape {
    Circle(int radius)
    Rect(int width, int height)
    Empty
}

int sides(read Shape shape) {
    return match shape {
        Circle(_) => 0
        Rect(_, _) => 4
    }
}

void main() {
    print(sides(read Shape.Empty))
}
```

```text
error: this `match` does not handle `Empty`
  every variant of `Shape` needs an arm
  --> example.sg:8:18
 8 |     return match shape {
   |                  ^^^^^
  hint: add an arm for each, or `_ => ...` for everything else
```

A pattern names each value a variant carries, or skips it with `_`. An arm can add a condition with `when`;
numbers come in ranges that take both ends (`1..=9`); patterns join with `or`; `match` works on integers,
characters, texts and `bool` as well as on unions and enums; and `match` is a value when it is written where a value goes:

```sg
union Shape {
    Circle(int radius)
    Rect(int width, int height)
    Empty
}

string describe(read Shape shape) {
    return match shape {
        Circle(r) when r > 100 => "a big circle"
        Circle(_) => "a circle"
        Rect(w, h) when w == h => "a square"
        Rect(_, _) => "a rectangle"
        Empty => "nothing"
    }
}

string size(int n) {
    return match n {
        0 => "none"
        1..=9 => "a few"
        10 or 12 => "ten or a dozen"
        _ => "many"
    }
}

void main() {
    print(describe(read Shape.Circle(500)))
    print(describe(read Shape.Rect(3, 3)))
    print(describe(read Shape.Rect(3, 4)))
    print($"{size(0)}, {size(4)}, {size(12)}, {size(99)}")

    var command = "stop"
    match command {
        "go" => print("going")
        "stop" or "halt" => print("stopping")
        _ => print("what?")
    }
}
```

It prints:

```text
a big circle
a square
a rectangle
none, a few, ten or a dozen, many
stopping
```

An arm with `when` does not count as covering its variant, since the condition may be false: without the plain
`Circle(_)` arm, the compiler would say that `Circle` is not handled.

Patterns go inside each other, and a value written in a pattern must be equal for the arm to run. An arm can be
a block of statements:

```sg
enum Color {
    Red
    Green
    Blue
}

union Command {
    Paint(Color color)
    Move(int dx, int dy)
    Stop
}

void run(read Command command, ref int x) {
    match command {
        Paint(Red) => print("paint it red")
        Paint(_) => print("paint it another colour")
        Move(0, 0) => print("stay")
        Move(dx, _) => {
            x += dx
            print($"now at {x}")
        }
        Stop => print("stop")
    }
}

void main() {
    var x = 0
    var commands = List<Command> {
        Command.Paint(Color.Red),
        Command.Paint(Color.Blue),
        Command.Move(0, 0),
        Command.Move(5, 1),
        Command.Stop
    }
    for command in read commands {
        run(command, ref x)
    }
}
```

It prints:

```text
paint it red
paint it another colour
stay
now at 5
stop
```

An arm can also leave the function with `return`, in a `match` that gives a value too: in
`var percent = match code { ... }`, an arm `_ => return 0` ends the function for a code no other arm takes, and
`percent` is given a value only by the arms that stay.

A tuple is matched item by item, a pattern for each in their order, and two values are tested together by putting
them in one:

```sg
string crossing(bool walk, int seconds) {
    return match (walk, seconds) {
        (false, _) => "wait"
        (true, 0..=5) => "hurry"
        (true, left) => $"walk, {left} seconds".toString()
    }
}

void main() {
    print(crossing(false, 30))
    print(crossing(true, 3))
    print(crossing(true, 20))
}
```

It prints:

```text
wait
hurry
walk, 20 seconds
```

## `is`: one variant

When only one variant matters, `is` tests for it in a condition. The names it binds are seen in the block, and
along `&&`:

```sg
union Shape {
    Circle(int radius)
    Rect(int width, int height)
    Empty
}

void main() {
    var shape = Shape.Rect(3, 4)
    if shape is Rect(w, h) {
        print($"{w} by {h}")
    }
    if shape is not Empty {
        print("something is there")
    }
    if shape is Rect(w, _) && w > 2 {
        print("wide enough")
    }
}
```

It prints:

```text
3 by 4
something is there
wide enough
```

`is not` works the other way round: after `if r is not Ok(n) { return }`, the name `n` is seen in the rest of
the block, since the code only gets there when the pattern fit. The next chapter, [`null` and
errors](./06-null-and-errors.md), uses that with `Result`.
