---
name: interface
kind: keyword
summary: What a type can do: eight of the language, named after the colon of a type, and those a program declares itself, which are types of values too.
see: struct, union, enum, where, f<T>, this, unsafe, HashSet
learn: ../docs/learn/book/05-structs-and-enums.md#built-in-interfaces
---

## Forms

| Form | What it is |
|---|---|
| `struct Name : ICopyable, IFormattable` | a struct that takes built-in interfaces |
| `enum Name : IFormattable`, `enum Name : byte, IComparable` | an enum that takes them; with numbers, the integer type comes first |
| `ICopyable` | the value is copied where another would be moved |
| `IClonable` | `.clone()` gives a copy that owns its own memory |
| `IFormattable` | `print` and `$"{value}"` write it; your own `void format(read this, ref Formatter f)` |
| `IEquatable` | `==`, `!=`, `contains` and `indexOf`; your own `bool equals(read this, read T other)` |
| `IHashable` | a key of a `HashMap`, an item of a `HashSet`; the type is `IEquatable` too |
| `IComparable` | `<`, `>`, `sort`, `binarySearch`; always your own `int compare(read this, read T other)`; another order is a function given to `sortBy` |
| `IDisposable` | your `void dispose(ref this)` runs where the last owner ends |
| `IClosable` | your `Result<void, E> close(this)` must be called before the value ends |
| `unsafe ISendable` | the writer's promise that a struct with raw pointers may go to another task: see `unsafe` |
| `interface IName { double area(read this) }` | an interface of the program: the signatures of the methods a type has that names it |
| `interface IName : IOther, IThird` | an interface over others: a type that names it has their methods too |
| `public interface IName` | one that other modules see |
| `struct Name : IName`, `union Name : IName`, `enum Name : IName` | a type that has it, and writes each of its methods |
| `where T : IName` | asks it of a type parameter: see `where` |
| `read IName`, `ref IName` | a value of any type that has the interface, lent to read or to change |
| `IName*` | a value of any type that has it, owned on the heap; `IName*?` when it may be missing |
| `interface IName : IFormattable` | an interface over one of the language: a type that names it has that one too |
| `Self` | in a signature of an interface, the type that has the interface |
| `IName` | the name of an interface: `I` and a capital letter, which no other type starts with |

## What it means

An interface says what a type can do. A type takes interfaces by naming them after a colon:
`struct Point : ICopyable, IFormattable`. Nothing is there unless the type asks for it, so a program never pays
for a copy, a comparison or a hash it did not want. A struct that is not `IFormattable` cannot be printed, one
that is not `IEquatable` cannot be compared with `==`, and the error says which interface to add.

The language has eight interfaces, and a program declares its own with `interface`
([below](#an-interface-of-the-program)). An interface of the language is not the type of a value: a function
cannot take "any `IFormattable` value" as a `read IFormattable`. A function written for any type asks for an
interface with `where`, `void show<T>(read T value) where T : IFormattable`, and is compiled once for each
type it is called with. Each use is checked where the compiler sees the type, and costs a plain call of that
type's method when the program runs. An interface of the program is asked for the same way, and is also the
type of a value: `read IShape`, `ref IShape` and `IShape*`
([below](#an-interface-as-the-type-of-a-value)).

The name of every interface starts with `I` and a capital letter, and no other type's does: a struct, a
union, an enum, an alias, a distinct type or a type parameter named so is an error. A name after a colon or in a
signature is then known for what it is at a glance: with the `I` an interface, without it a type. `IoError`,
`Id` and `I2c` are names like any other, since a small letter or a digit follows their `I`. A type of C
declared in an `extern` block keeps the name C gave it.

For most interfaces the compiler writes the method from the fields, and each field must be of a type that
has the interface too: an `IFormattable` struct is written the way it is built, two `IEquatable` values are equal
when their fields are, and `.clone()` clones field by field. A type may write the method itself instead,
`format`, `equals` or `clone`, with the form the table shows. `IComparable` is always written, since an order
made from the order of the fields is rarely the one that is meant; an enum with numbers that writes none is
ordered by its numbers. An `IHashable` type takes its `equals` and its hash from its fields for now. The `equals`
the compiler writes is called by name too: `a.equals(read b)` is `a == b`. The hash it writes serves `HashMap`
and `HashSet` only and is not called by name, since the number it gives is no part of the language.

`ICopyable` has no method: it asks that every field is a number, a `bool`, a `char` or another `ICopyable` type.
A `string` or a `List` owns memory on the heap, and copying it means allocating, which is written `.clone()`.
`IDisposable` and `IClosable` are about the end of a value. `dispose` is never called by the program; it runs
once, where the last owner ends. `close` is called by the program, and a local or a parameter left unclosed
is a compile error, so the error that closing gives is never lost. Both are for structs for now.

A method of the right name does not take the interface: the name after the colon does. A `format` in a struct
that is not `IFormattable` is a method like any other, and `print` does not use it.

## An interface of the program

`interface IShape { ... }`, at the top level of a file, declares an interface of the program. It holds the
signatures of methods and nothing else: each is a method without its body, one on a line, and says how it takes
the value it is called on, `read this`, `ref this` or `this`. An interface has no fields, no bodies, no functions
of the type (a `create` is called on a type that is known) and no type parameters, and its methods have none of
their own. A method that is `async`, an iterator function and a default value of a parameter are not in an
interface yet.

A struct, a union or an enum has the interface by naming it after its colon, beside any of the language, and by
writing every method of it: with the same `this`, parameters of the same types lent the same way, the same
result, and a borrow it gives coming from the same place. The names of the parameters are the type's own. A
method that is missing, or written another way, is an error that shows the signature to write. A type does not
have an interface by having methods of the right names: it has to name it. Only a struct, a union and an enum
of the program have an interface of the program; a number, a `string` or a `List` cannot be given one.

`Self` in a signature is the type that has the interface: `bool same(read this, read Self other)` is written
`bool same(read this, read Point other)` in `Point`. `Self` is written only in an interface.

An interface is over others when it names them after its colon, `interface IStream : IReader, IWriter`. A type
that names `IStream` writes the methods of all three and goes wherever one of them is asked for. A method two
of them declare the same way is one method; declared in two ways, no type could have both, and the interface
that is over the two is an error.

An interface is over interfaces of the language the same way: `interface IShape : IFormattable, IEquatable`.
A type that names `IShape` has them with nothing more written: it is written by `print`, compared with `==`,
and where the interface is over `IDisposable` it writes `dispose`. A `where` that asks for `IShape` is given
what they give. `unsafe` is written by a type, not by an interface: `interface IJob : ISendable` asks every
type that names it to be one that goes to another task, and the compiler looks into each.

A function, a struct or a method asks for an interface of the program as for one of the language, with
`where T : IShape`, and calls its methods on a value of `T`. It is compiled once for each type it is used
with, and each call is a plain call of that type's method.

With `public` in front, other modules see the interface, and name it after a `use` or with its module in
front, `shapes.IShape`. `public` is not written on its methods. A method a type writes for a `public`
interface is `public` too, since a function of any module that asks for the interface calls it.

## An interface as the type of a value

An interface of the program is written where a type is, in the three forms every value has. `read IShape`
lends a value of any type that has the interface, to be read; `ref IShape` lends one to be changed; `IShape*`
owns one on the heap. Their rules are those of `read T`, `ref T` and `T*`: what is lent to change is lent
once, a borrow does not outlive what it borrows, and an owner is moved. What is written around a `T*` is
written around an `IShape*`: `IShape*?` for one that may be missing, `List<IShape*>`, a field of a struct,
what a function gives. The interface alone is no type, since a value of it may be of any size: `IShape shape`,
`List<IShape>` and `IShape[3]` are refused, and so is `shared IShape` for now.

A value goes into these forms where it is given, with nothing written. A `read Circle` goes where a
`read IShape` is asked for, a `ref Circle` where a `ref IShape` is, and a `Circle*` where an `IShape*` is,
which moves the owner: `shapes.add(new circle)`. A value of an interface goes the same way where one of an
interface under it is asked for, a `ref IStream` where a `ref IReader` goes. A value of a type that carries
a borrow is lent as the interface and is not owned as one.

A method is called as on any value, `shape.area()`, and what runs is the method of the type behind the
value. Through an interface a value has the methods the interface declares, and those of the interfaces it
is over: no fields, and no other method of its type. A method that takes `read this` is called through all
three forms, one that takes `ref this` through a `ref IShape` and an `IShape*` that can be changed, and one
that takes `this` only on an `IShape*`, which it uses up. A value is not written as text, compared or copied
through an interface yet, also when the interface is over `IFormattable`; a method of the interface that
gives the text does it for now.

When an `IShape*` ends, the value behind it ends as a value of its type does: its `dispose` runs, what it
owns is let go of, and its memory is freed. A local `ISink*` whose interface is over `IClosable` is closed
before it ends, as a local of an `IClosable` struct is; such an interface declares its `close(this)`. An
`IJob*` goes to another task when its interface is over `ISendable`, and any other owner of an interface stays
in its task.

An interface that names `Self` outside `this`, as `bool same(read this, read Self other)`, is asked of a type
parameter and is not the type of a value: behind an interface the type is not known, so two values could not
be told to be of one type. And the type in the place of a type parameter is not an interface: `List<IShape*>`
holds owners, and a `read IShape` is not given where a `read T` is asked for.

Which form: a parameter takes the interface as a type, `ref IReader`. `where T : IReader` is for code that
has to keep the type: to give back the same type, to hold a `List<T>`, or for a loop so hot that one call
through a table shows. In compiled code a value of an interface is two words, where the value lies and a
table of its type, and a call through it is one load and one call.

## Examples

### Asking for what a type can do

```sg
struct Point : IFormattable, IEquatable {
    int x
    int y
}

void main() {
    var a = Point { x = 3, y = 4 }
    var b = Point { x = 3, y = 4 }
    print(a)
    print(a == b)
    print(a != Point { x = 0, y = 0 })
}
```

```text
Point { x = 3, y = 4 }
true
true
```

The compiler writes both methods from the fields: `print` writes the value the way it is built, and `==`
compares `x` and `y`.

### Copied, or cloned

```sg
struct Size : ICopyable, IFormattable {
    int width
    int height
}

struct Order : IClonable, IFormattable {
    string customer
    List<string> items
}

void main() {
    var small = Size { width = 2, height = 3 }
    var big = small
    big.width = 20
    print($"{small} {big}")

    var first = Order { customer = "Ada", items = List<string> { "tea" } }
    var second = first.clone()
    second.items.add("cups")
    print(first)
    print(second)
}
```

```text
Size { width = 2, height = 3 } Size { width = 20, height = 3 }
Order { customer = "Ada", items = ["tea"] }
Order { customer = "Ada", items = ["tea", "cups"] }
```

`var big = small` copies a `Size`, so both can be used. An `Order` holds a text and a list, so it cannot be
`ICopyable`; `.clone()` makes a second order with its own text and its own list, and the line shows where the
allocation is.

### Methods of your own

```sg
struct Time : ICopyable, IFormattable, IEquatable, IHashable, IComparable {
    int hour
    int minute

    int compare(read this, read Time other) {
        if this.hour != other.hour {
            return this.hour.compare(other.hour)
        }
        return this.minute.compare(other.minute)
    }

    void format(read this, ref Formatter f) {
        f.write($"{this.hour:d2}:{this.minute:d2}")
    }
}

void main() {
    var trains = List<Time> { Time { hour = 14, minute = 5 }, Time { hour = 9, minute = 30 }, Time { hour = 9, minute = 5 } }
    trains.sort()
    print(trains)
    print(trains[0] < trains[1])

    var seen = HashSet<Time>()
    for t in read trains {
        _ = seen.add(t)
    }
    print(seen.contains(Time { hour = 9, minute = 30 }))
    print(seen.contains(Time { hour = 9, minute = 31 }))
}
```

```text
[09:05, 09:30, 14:05]
true
true
false
```

`compare` gives a negative number when this time comes first and 0 when the two are equal; `sort` and `<` call
it. `format` writes the time the way people read it, in the list too. `==` and the hash come from the fields.
`this.hour.compare(other.hour)` is used in place of a subtraction, which could overflow for numbers far apart.

### Equal in your own way, and an enum in the order of its numbers

```sg
struct Tag : IEquatable, IFormattable {
    string name

    bool equals(read this, read Tag other) {
        return this.name.toLower() == other.name.toLower()
    }
}

enum Level : byte, IComparable, IFormattable {
    Debug = 10
    Error = 40
    Info = 20
}

void main() {
    var tags = List<Tag> { Tag { name = "Draft" }, Tag { name = "urgent" } }
    print(tags.contains(read Tag { name = "URGENT" }))
    print(tags.indexOf(read Tag { name = "draft" }) ?? -1)

    var levels = List<Level> { Level.Error, Level.Debug, Level.Info }
    levels.sort()
    print(levels)
    print(Level.Info < Level.Error)
}
```

```text
true
0
[Debug, Info, Error]
true
```

`Tag` writes its own `equals`, which does not care about case; `==`, `contains` and `indexOf` all use it.
`Level` writes no `compare`, so it is put in the order of its numbers, not of its lines.

### When a value ends: `IDisposable` and `IClosable`

```sg
struct Lease : IDisposable {
    string room

    void dispose(ref this) {
        print($"{this.room} is free again")
    }
}

struct Report : IClosable {
    List<string> lines

    Result<void, string> close(this) {
        if this.lines.length() == 0 {
            return Error("the report is empty")
        }
        print($"sent {this.lines.length()} lines")
        return Ok()
    }
}

Result<void, string> main() {
    var lease = Lease { room = "B12" }
    var report = Report { lines = List<string>() }
    report.lines.add($"meeting in {lease.room}".toString())
    report.lines.add("bring the slides")
    try report.close()
    print("done")
    return Ok()
}
```

```text
sent 2 lines
done
B12 is free again
```

The program closes the report itself, and `try` hands on the error closing may give. Nothing calls `dispose`:
it runs when `lease` ends, at the end of `main`.

### An interface of your own

```sg
interface IShape {
    double area(read this)
    void grow(ref this, double by)
}

struct Square : IShape, IFormattable {
    double side

    double area(read this) {
        return this.side * this.side
    }

    void grow(ref this, double by) {
        this.side += by
    }
}

struct Circle : IShape {
    double radius

    double area(read this) {
        return 3.0 * this.radius * this.radius
    }

    void grow(ref this, double by) {
        this.radius += by
    }
}

double total<T>(read List<T> shapes) where T : IShape {
    double sum = 0.0
    for shape in read shapes {
        sum += shape.area()
    }
    return sum
}

void enlarge<T>(ref T shape) where T : IShape {
    shape.grow(1.0)
}

void main() {
    var squares = List<Square> { Square { side = 1.0 }, Square { side = 2.0 } }
    print(total(read squares))
    enlarge(ref squares[0])
    print(squares[0])

    var circle = Circle { radius = 1.0 }
    enlarge(ref circle)
    print(circle.area())
}
```

```text
5
Square { side = 2 }
12
```

`IShape` declares two methods, and `Square` and `Circle` write both. `total` and `enlarge` are written once
for any type that has `IShape`, and compiled for `Square` and for `Circle`: `shape.area()` in `total` is a
plain call of `Square.area`. `enlarge` takes its shape with `ref`, since `grow` takes `ref this`.

### An interface over others, and `Self`

```sg
interface INamed {
    read string name(read this)
}

interface IRanked : INamed {
    bool before(read this, read Self other)
}

struct Player : IRanked {
    string nick
    int points

    read string name(read this) {
        return read this.nick
    }

    bool before(read this, read Player other) {
        return this.points > other.points
    }
}

void greet<T>(read T who) where T : INamed {
    print($"hello, {who.name()}")
}

void first<T>(read T a, read T b) where T : IRanked {
    greet(read a)
    if a.before(read b) {
        print($"{a.name()} is ahead of {b.name()}")
    } else {
        print($"{b.name()} is ahead of {a.name()}")
    }
}

void main() {
    var ada = Player { nick = "ada", points = 40 }
    var bob = Player { nick = "bob", points = 55 }
    first(read ada, read bob)
}
```

```text
hello, ada
bob is ahead of ada
```

`Player` names only `IRanked` and writes `name` too, which `INamed` declares. A `T` that is asked to be
`IRanked` is given where an `INamed` is asked for. `Self` in `before` is the type that has the interface:
`Player` writes `read Player other`, and in `first` it is `T`, so `a` and `b` are of one type.

### A value of any type that has an interface

```sg
interface IShape {
    double area(read this)
    void grow(ref this, double by)
}

struct Square : IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }

    void grow(ref this, double by) {
        this.side += by
    }
}

struct Circle : IShape {
    double radius

    double area(read this) {
        return 3.0 * this.radius * this.radius
    }

    void grow(ref this, double by) {
        this.radius += by
    }
}

double twice(read IShape shape) {
    return shape.area() * 2.0
}

void enlarge(ref IShape shape) {
    shape.grow(1.0)
}

double total(read List<IShape*> shapes) {
    double sum = 0.0
    for shape in read shapes {
        sum += shape.area()
    }
    return sum
}

void main() {
    var square = Square { side = 2.0 }
    print(twice(read square))
    enlarge(ref square)
    print(square.area())

    var shapes = List<IShape*>()
    shapes.add(new square)
    shapes.add(new Circle { radius = 1.0 })
    print(total(read shapes))

    IShape* last = new Circle { radius = 2.0 }
    last.grow(1.0)
    print(last.area())
}
```

```text
8
9
12
27
```

`twice` and `enlarge` are compiled once, and take a `Square` or a `Circle`: `read square` goes where a
`read IShape` is asked for. The list owns two shapes of two types, and `shape.area()` in `total` runs the
`area` of the type behind each. `last.grow(1.0)` changes the circle through its owner.

### A wrapper over any reader, and a value under its interface

```sg
interface IReader {
    int next(ref this)
}

interface IWriter {
    void put(ref this, int value)
}

interface IStream : IReader, IWriter {
    int held(read this)
}

struct Counter : IReader {
    int at

    int next(ref this) {
        this.at += 1
        return this.at
    }
}

struct Pipe : IStream, IDisposable {
    int sum

    int next(ref this) {
        return this.sum
    }

    void put(ref this, int value) {
        this.sum += value
    }

    int held(read this) {
        return this.sum
    }

    void dispose(ref this) {
        print($"the pipe ends with {this.sum}")
    }
}

struct Doubler : IReader {
    IReader* inner

    int next(ref this) {
        return this.inner.next() * 2
    }
}

void copy(ref IReader source, ref IWriter target, int count) {
    for _ in 0..count {
        target.put(source.next())
    }
}

void main() {
    var counter = Counter { at = 0 }
    IStream* pipe = new Pipe { sum = 0 }
    copy(ref counter, ref pipe, 3)
    print(pipe.held())

    var doubled = Doubler { inner = new counter }
    copy(ref doubled, ref pipe, 2)
    print(pipe.held())

    IReader* reader = pipe
    print(reader.next())
}
```

```text
6
24
24
the pipe ends with 24
```

`copy` is written once for every source and every target. `Doubler` owns what it wraps through `IReader`, so
it wraps a `Counter` here and would wrap any other reader. A `Pipe` is an `IStream`, which is over `IReader`
and `IWriter`: `ref pipe` goes where a `ref IWriter` is asked for, and the `IStream*` is given to an
`IReader*` at the end. Where that last owner ends, the `dispose` of the `Pipe` behind it runs.

### An interface over interfaces of the language

```sg
interface INamed : IFormattable, IEquatable {
    read string name(read this)
}

struct City : INamed {
    string title
    int people

    read string name(read this) {
        return read this.title
    }

    void format(read this, ref Formatter f) {
        f.write($"{this.title} ({this.people})")
    }
}

void greet(read INamed who) {
    print($"hello, {who.name()}")
}

void main() {
    var a = City { title = "Oslo", people = 700000 }
    var b = City { title = "Oslo", people = 700000 }
    print(a)
    print(a == b)
    greet(read a)
}
```

```text
Oslo (700000)
true
hello, Oslo
```

`City` names only `INamed`, and is `IFormattable` and `IEquatable` by that: it writes `format`, and `==`
compares its fields.

## What the compiler refuses

### A method the interface declares is missing

```sg error
interface IShape {
    double area(read this)
    void grow(ref this, double by)
}

struct Square : IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }
}

void main() {
    print(Square { side = 2.0 }.area())
}
```

```text
error: `Square` is `IShape`, so it needs a `grow` method
  --> example.sg:6:17
 6 | struct Square : IShape {
   |                 ^^^^^^
  `IShape` declares it here:
  --> example.sg:3:10
 3 |     void grow(ref this, double by)
   |          ^^^^
  hint: `void grow(ref this, double by) { ... }`
```

### A method written another way

```sg error
interface IShape {
    double area(read this)
}

struct Square : IShape {
    int side

    int area(read this) {
        return this.side * this.side
    }
}

void main() {
    print(Square { side = 2 }.area())
}
```

```text
error: this is not the `area` that `IShape` asks for
  it gives `int`, and `IShape` declares `double`
  --> example.sg:8:9
 8 |     int area(read this) {
   |         ^^^^
  `IShape` declares it here:
  --> example.sg:2:12
 2 |     double area(read this)
   |            ^^^^
  hint: `double area(read this)`
```

The method is the one the interface declares when it takes `this` the same way, takes parameters of the same
types, lent the same way, and gives the same type. The note says which of them differs.

### A type that does not name the interface

```sg error
interface IShape {
    double area(read this)
}

struct Square {
    double side

    double area(read this) {
        return this.side * this.side
    }
}

double twice<T>(read T shape) where T : IShape {
    return shape.area() * 2.0
}

void main() {
    print(twice(read Square { side = 2.0 }))
}
```

```text
error: `twice` asks for an `IShape` type as `T`, and `Square` is not `IShape`
  a type has an interface of the program when it names it after its `:` and writes its methods
  --> example.sg:18:17
 18 |     print(twice(read Square { side = 2.0 }))
    |                 ^^^^^^^^^^^^^^^^^^^^^^^^^^
  asked for here:
  --> example.sg:13:31
 13 | double twice<T>(read T shape) where T : IShape {
    |                               ^^^^^^^^^^^^^^^^
  hint: `Square : IShape`, with `area`
```

`Square` has an `area` of the right form, and still is not an `IShape`: a type has an interface by naming it.

### An interface alone as a type

```sg error
interface IShape {
    double area(read this)
}

double twice(IShape shape) {
    return shape.area() * 2.0
}

void main() {
}
```

```text
error: `IShape` is an interface: a value of it is lent, `read IShape` or `ref IShape`, or owned on the heap, `IShape*`
  an interface says what a value can do, not how large it is, so a value of it is reached where it lies
  --> example.sg:5:14
 5 | double twice(IShape shape) {
   |              ^^^^^^
```

### A value of a type that does not name the interface

```sg error
interface IShape {
    double area(read this)
}

struct Square {
    double side

    double area(read this) {
        return this.side * this.side
    }
}

double twice(read IShape shape) {
    return shape.area() * 2.0
}

void main() {
    var square = Square { side = 2.0 }
    print(twice(read square))
}
```

```text
error: expected `read IShape`, found `read Square`
  `Square` is not `IShape`: a type has an interface by naming it after its `:`
  --> example.sg:19:17
 19 |     print(twice(read square))
    |                 ^^^^^^^^^^^
  hint: `Square : IShape`, with the methods `IShape` declares
```

### A method that takes `this`, through a borrow

```sg error
interface ISink {
    void put(ref this, int value)
    int finish(this)
}

int drain(ref ISink sink) {
    sink.put(1)
    return sink.finish()
}

void main() {
}
```

```text
error: `finish` takes `this` by value and uses it up, but this value is only borrowed
  a method that takes `this` uses the value up, so it is called on an `ISink*`, which owns it
  --> example.sg:8:12
 8 |     return sink.finish()
   |            ^^^^
  hint: make `finish` take `read this` if it only looks
```

`finish` uses the value up, so only its owner calls it: an `ISink*`.

### An owner of an interface given to another task

```sg error
interface IShape {
    double area(read this)
}

struct Square : IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }
}

double work(IShape* shape) {
    return shape.area()
}

void main() {
    IShape* shape = new Square { side = 2.0 }
    var task = Task.run(work, shape)
    print(task.wait())
}
```

```text
error: `work` takes an `IShape*` here, which holds an `IShape`, which cannot go to another task: the type behind an `IShape` is not known here, and `IShape` does not ask that it may go to another task: `interface IShape : ISendable`
  what goes to another task, comes back from one or is held by a `locked` value owns all it holds: no borrow, no `shared checked` value, no `Task`
  --> example.sg:19:31
 19 |     var task = Task.run(work, shape)
    |                               ^^^^^
```

`interface IShape : ISendable` asks every type that names it to be one that goes to another task, and then an
`IShape*` goes too.

### What an interface does not hold

```sg error
interface IShape {
    double side

    double area(read this) {
        return this.side * this.side
    }
}

void main() {
}
```

```text
error: an interface has no fields, and `side` is written as one
  an interface says what a type does, not what it holds: the signatures of its methods
  --> example.sg:2:12
 2 |     double side
   |            ^^^^
  hint: a method that gives the value: `double side(read this)`

error: `area` has a body, and an interface holds only the signature of a method
  each type that names the interface writes the method; what would be the same for all of them is a function that asks for the interface with `where`
  --> example.sg:4:28
 4 |     double area(read this) {
   |                            ^
  hint: `double area(read this)`
```

A body, a function without `this`, `public` on a method and type parameters are refused the same way, each
with its own message.

### An interface named without its `I`

```sg error
interface Shape {
    double area(read this)
}

void main() {
}
```

```text
error: the name of an interface starts with `I` and a capital letter, and `Shape` does not
  who reads `ref IShape` beside `ref Circle` sees which of the two is an interface
  --> example.sg:1:11
 1 | interface Shape {
   |           ^^^^^
  hint: `IShape`
```

### A name that is no interface

```sg error
struct Square : Printable {
    double side
}

void main() {
    print(Square { side = 2.0 }.side)
}
```

```text
error: there is no interface named `Printable`
  the interfaces of the language: `ICopyable`, `IClonable`, `IFormattable`, `IEquatable`, `IHashable`, `IComparable`, `IDisposable` and `IClosable`
  --> example.sg:1:17
 1 | struct Square : Printable {
   |                 ^^^^^^^^^
  hint: one of your own is declared at the top level of a file: `interface IPrintable { ... }`
```

A name close to one of the eight or to an interface of the program, such as `Formatable`, gets that one as
the hint, and so does a name written without its `I`: `Formattable` gets `IFormattable`.

### A type named as an interface

```sg error
struct IShape {
    double side
}

void main() {
    print(IShape { side = 2.0 }.side)
}
```

```text
error: `IShape` is named as an interface is: only the name of an interface starts with `I` and a capital letter
  --> example.sg:1:8
 1 | struct IShape {
   |        ^^^^^^
  hint: `Shape`
```

Only the name of an interface starts with `I` and a capital letter, so that the `I` can be trusted wherever
it is read. A name whose first word is a short form, `IPAddress`, is written as the naming rule writes a short
form, as a word: `IpAddress`.

### An interface of the language used as a type

```sg error
void show(read IFormattable value) {
    print(value)
}

void main() {
    show(read 3)
}
```

```text
error: there is no type named `IFormattable`
  `IFormattable` is an interface of the language, which is not the type of a value: it is written after the name of a struct, an enum or a union, `struct Label : IFormattable`, and asked of a type parameter
  --> example.sg:1:11
 1 | void show(read IFormattable value) {
   |           ^^^^^^^^^^^^^^^^^
  hint: `where T : IFormattable` after the parameters, and `T` where the type is written
```

An interface of the language says what a type can do; it is not a type a value has. A function takes the
type itself, or asks for the interface of a type parameter with `where`. An interface of the program is the
type of a value, and may be over one of the language: `interface IShown : IFormattable`, then `read IShown`.

### A field that does not have the interface

```sg error
struct Track : ICopyable {
    int seconds
    List<string> artists
}

void main() {
}
```

```text
error: `Track` cannot be `ICopyable`: its field `artists` is a `List<string>`, and a `List<string>` is not `ICopyable`
  a `List<string>` owns memory on the heap; a copy would have to allocate, and that is written `.clone()`
  --> example.sg:3:5
 3 |     List<string> artists
   |     ^^^^^^^^^^^^
```

### `IComparable` without `compare`

```sg error
struct Track : IComparable {
    string title
    int seconds
}

void main() {
}
```

```text
error: `Track` is `IComparable`, so it needs a `compare` method
  --> example.sg:1:8
 1 | struct Track : IComparable {
   |        ^^^^^
  hint: `int compare(read this, read Track other)`: negative if this one comes first, 0 if they are equal
```

### `IHashable` without `IEquatable`

```sg error
struct Track : IHashable {
    string title
    int seconds
}

void main() {
}
```

```text
error: `Track` is `IHashable`, so it must be `IEquatable` too: a key is found by its hash and then compared
  --> example.sg:1:8
 1 | struct Track : IHashable {
   |        ^^^^^
  hint: add it to the definition: `Track : IHashable, IEquatable`
```

### `==` on a type that did not ask for it

```sg error
struct Track {
    string title
    int seconds
}

void main() {
    var a = Track { title = "Intro", seconds = 60 }
    var b = Track { title = "Intro", seconds = 60 }
    print(a == b)
}
```

```text
error: `==` compares the values, and `Track` is not `IEquatable`
  --> example.sg:9:11
 9 |     print(a == b)
   |           ^^^^^^
  hint: add it to the definition: `Track : IEquatable`
```

### `ICopyable` and `IDisposable` together

```sg error
struct Handle : ICopyable, IDisposable {
    int number

    void dispose(ref this) {
        print("closed")
    }
}

void main() {
}
```

```text
error: `Handle` cannot be both `ICopyable` and `IDisposable`: each copy would be disposed of
  a copy of a value that gives something back when it ends would give it back twice
  --> example.sg:1:17
 1 | struct Handle : ICopyable, IDisposable {
   |                 ^^^^^^^^
```
