---
name: union
kind: keyword
summary: Declares a type whose value is one of its variants, each with values of its own; with fields instead, C's union.
see: match, is, enum, struct, new, unsafe, packed, f<T>
learn: ../docs/learn/book/05-structs-and-enums.md#unions
---

## Forms

| Form | What it is |
|---|---|
| `union Name { Circle(int radius)` / `Empty }` | a union of variants: one to a line, each with the values it carries |
| `Name.Empty`, `Name.Circle(2)` | a value of a variant, built with the union's name in front |
| `union Name : ICopyable, IFormattable` | a union that takes built-in interfaces |
| `T m(read this)`, `ref this`, `this` | a method, written after or between the variants |
| `new Name.Node(...)`, `Name* field` | a variant on the heap, for a union that holds itself |
| `union Option<T> { Some(T value)` / `None }`, `Option<int>` | a union written for any type, and written with a type: see `f<T>` |
| `Result<T, E>` | the union the language gives for a value or an error: `Ok(T value)`, `Error(E cause)` |
| `union Bits { uint word` / `float number }` | a union of fields, as C lays it out: one field to a line, as a struct is written |
| `Bits { number = 1.5 }` | a value, built with one field; the bytes it does not cover are zero |
| `bits.word = 3`, `unsafe bits.word` | a field written whole with no `unsafe`; read as its own type inside `unsafe` |
| `Address.fromBytes(bytes)` | a union of numbers read out of exactly as many bytes as it takes |
| `Memory.sizeOf<Bits>()`, `Memory.alignOf<Bits>()` | the size and the alignment C gives it |

## What it means

A union is one of several things at a time. Its body says how: lines that are variants, `Circle(int radius)` or
`Empty`, make a union that knows which variant it holds; lines that are fields, `uint word`, make C's union,
which does not. The two are not mixed in one union.

### A union of variants

A union lists its variants, one per line, with no commas. A value of it is always exactly one of them. A variant
carries values, written like the parameters of a function: `Rect(int width, int height)`, or nothing, `Empty`;
at least one variant carries values, since a list of names is an [`enum`](enum.md). A value is built with the
union's name in front, `Shape.Rect(3, 4)`, and every value the variant carries must be given.

`match` looks inside a union and must have an arm for every variant, so a variant added later shows each place
that has to handle it. `is` tests for one variant in a condition. In a pattern the variant is written without
the union's name: `Rect(w, h)`. `Result<T, E>`, which a function that can fail returns, is a union the language
gives, with `try` and `??` to open it.

A union takes the room of its largest variant plus a small tag that says which one it holds. It lives
where its variable is, with no allocation. So a union cannot hold itself directly: a variant that carries the
same union points to it, `Expr* left`, or holds it in a `List`. For the same reason, when one variant carries
much more than the others, every value pays for it; holding that payload behind a pointer, `Table* methods`,
keeps them all small.

A union has one owner and is moved like a struct, unless it is marked `ICopyable`. It is printed only when it is
`IFormattable`, and compared with `==` only when it is `IEquatable`. It may have methods, as a struct does, but no
fields beside its variants: a value every variant needs is written in each variant.

A union with type parameters after its name, `union Option<T>`, is written once for any type and laid out once
for each list of types it is written with: `Option<int>` and `Option<string>` are two types. A variant that
carries values says what the types are, `Option.Some(3)`; one that carries nothing is written with them,
`Option<int>.None`. The page of `f<T>` has the forms, the rules and the errors.

### A union of fields

A union of fields is a type whose fields all start where it starts, so a value of it holds one field at a time. As C lays
a union out, its alignment is that of its most aligned field, and its size that of its largest field, rounded
up to a multiple of the alignment: a `byte[3]` and a `ushort` take four bytes. It
is written as a struct is, one field to a line, and has methods, `public` and `: ICopyable` as a struct has. It
holds plain data only: numbers, `bool`, `char`, raw pointers, `CFunc`, and arrays, structs and unions of them.
A field has no default value, and a union has no bit fields.

A union is built with exactly one field, and the bytes that field does not cover are zero. Writing a field
needs no `unsafe`: it writes over the bytes of that field and leaves the rest as they were. Reading one is
inside `unsafe`, since the union does not know which field it holds: the bytes are read as the field's own
type, whichever field was written last. A union of fields with a tag beside it, in a struct, is how C keeps
one of several values; a union of variants keeps the tag itself and its `match` checks it, so a union of fields
is for a layout that C, a file or a device gives.

A field is written whole. Changing what lies inside it (`word.halves.low = 1`, `bits.bytes[0] = 1`) or
changing it in place (`bits.word += 1`) would read it first, so the field is read, changed as a copy and
written back. A field is never lent: `read bits.word` is an error whose hint copies it out, since the checker does not know
that the union holds that field. A method of the union itself is lent the whole value as usual.

A union of fields is not compared, hashed or ordered by them: `: IEquatable`, `: IHashable` and `: IComparable` are
errors, and so is `: IFormattable` without a `format` of its own. There is no `match` on it. Each of these
reads the field it holds inside `unsafe`.

`Bits.fromBytes(bytes)` reads a union out of exactly as many bytes as it takes, as they lie in memory, with no
`unsafe`, when every pattern of bits is a value of each field: numbers, and arrays, structs and unions of
them. A `bool`, a `char` or a raw pointer in it is an error there. For the bits of a `float` or a `double`,
`toBits()` and `float.fromBits(bits)` need neither a union nor `unsafe`.

In the interpreter a union of fields is its bytes, as in C. The interpreter stops a `char` read from bits that are no
character; compiled code reads what lies there.

## Examples

### Variants that carry values

```sg
union Reply : IFormattable {
    Found(string name, int age)
    Missing(string key)
    Busy
}

Reply lookup(read string key) {
    if key == "ada" {
        return Reply.Found("Ada", 36)
    }
    if key == "" {
        return Reply.Busy
    }
    return Reply.Missing(key.clone())
}

void main() {
    var keys = List<string> { "ada", "bob", "" }
    for key in read keys {
        match lookup(key) {
            Found(name, age) => print($"{name} is {age}")
            Missing(k) => print($"no one is called {k}")
            Busy => print("try later")
        }
    }
    print(lookup("ada"))
}
```

```text
Ada is 36
no one is called bob
try later
Found("Ada", 36)
```

Each arm names the values its variant carries. `Busy` carries none, and is written without parentheses.

### Methods

```sg
union Shape : IFormattable {
    Circle(int radius)
    Rect(int width, int height)
    Empty

    Shape square(int side) {
        return Shape.Rect(side, side)
    }

    int area(read this) {
        return match this {
            Circle(r) => 3 * r * r
            Rect(w, h) => w * h
            Empty => 0
        }
    }

    void grow(ref this, int by) {
        match this {
            Circle(r) => r += by
            Rect(w, h) => {
                w += by
                h += by
            }
            Empty => {}
        }
    }
}

void main() {
    var shapes = List<Shape> { Shape.Circle(2), Shape.square(3), Shape.Empty }
    for shape in ref shapes {
        shape.grow(1)
    }
    for shape in read shapes {
        print($"{shape}: {shape.area()}")
    }
}
```

```text
Circle(3): 27
Rect(4, 4): 16
Empty: 0
```

Methods follow the variants. `square` has no `this` and is called on the type. In `grow` the `match` is on a
`ref` borrow, so `r`, `w` and `h` borrow the values inside, and changing them changes the shape.

### `is`: one variant

```sg
union Reply : IFormattable {
    Found(string name, int age)
    Missing(string key)
    Busy
}

void main() {
    var reply = Reply.Found("Ada", 36)
    if reply is Found(name, age) && age > 30 {
        print($"{name}, over thirty")
    }
    if reply is not Busy {
        print(reply)
    }
}
```

```text
Ada, over thirty
Found("Ada", 36)
```

`is` only looks: `reply` is still there after it. The names it gives are seen in the block and along `&&`.

### A union that holds itself

```sg
union Json : IFormattable {
    Number(double value)
    Text(string value)
    Items(List<Json> items)
    Nothing
}

int depth(read Json value) {
    return match value {
        Items(items) => {
            var deepest = 0
            for item in items {
                deepest = deepest.max(depth(item))
            }
            deepest + 1
        }
        _ => 0
    }
}

void main() {
    var inner = Json.Items(List<Json> { Json.Text("a") })
    var outer = Json.Items(List<Json> { Json.Number(1), inner, Json.Nothing })
    print(outer)
    print(depth(read outer))
}
```

```text
Items([Number(1), Items([Text("a")]), Nothing])
2
```

A `List` keeps its items on the heap, so a `Json` that holds a list of `Json` still has a size. `inner` is
moved into the list. `_` takes every variant the arm above did not.

### Fields: one at a time

```sg
union Bits {
    uint word
    float number
    byte[4] bytes
}

void main() {
    var bits = Bits { number = 1.0 }
    print($"{unsafe bits.word:x8}")
    bits.word = 0x40490fdb
    print(unsafe bits.number)
    print(Memory.sizeOf<Bits>())
    print(Memory.alignOf<Bits>())
}
```

```text
3f800000
3.1415927
4
4
```

The three fields share four bytes. Writing `word` needs no `unsafe`; reading `number` after it reads those
bytes as a `float`.

### The bytes a field does not cover

```sg
union Wide {
    byte low
    long whole
    byte[8] bytes
}

void main() {
    var w = Wide { low = 0xff }
    print(unsafe w.bytes)
    w.whole = -1
    w.low = 0
    print(unsafe w.bytes)
}
```

```text
[255, 0, 0, 0, 0, 0, 0, 0]
[0, 255, 255, 255, 255, 255, 255, 255]
```

Built with `low`, the seven bytes after it are zero. Writing `low` later writes its one byte and leaves the
other seven as `whole` left them.

### Methods, a format, and `fromBytes`

```sg
union Address : ICopyable, IFormattable {
    uint whole
    byte[4] parts

    Address create(byte a, byte b, byte c, byte d) {
        return Address { parts = byte[4] { a, b, c, d } }
    }

    bool isPrivate(read this) {
        var p = unsafe this.parts
        return p[0] == 10 || (p[0] == 192 && p[1] == 168)
    }

    bool sameAs(read this, Address other) {
        return unsafe (this.whole == other.whole)
    }

    void format(read this, ref Formatter f) {
        var p = unsafe this.parts
        f.write($"{p[0]}.{p[1]}.{p[2]}.{p[3]}")
    }
}

void main() {
    var home = Address(192, 168, 1, 20)
    print($"{home} {home.isPrivate()}")
    var packet = List<byte> { 8, 8, 4, 4 }
    var dns = Address.fromBytes(read packet)
    print($"{dns} {dns.isPrivate()}")
    print(dns.sameAs(Address(8, 8, 4, 4)))
    print(dns.sameAs(home))
}
```

```text
192.168.1.20 true
8.8.4.4 false
true
false
```

An address is four bytes, or one `uint` to compare in one step. `fromBytes` takes the four bytes of a packet
with no `unsafe`, since every pattern of bits is a value of both fields. `unsafe` in front of a value marks
one expression, so the parentheses put both reads of `sameAs` inside it.

### A tag beside it

```sg
enum Kind {
    Integer
    Real
    Spot
}

struct Point : ICopyable {
    int x
    int y
}

union Payload {
    long integer
    double real
    Point spot
}

struct Value {
    Kind kind
    Payload data

    void moveRight(ref this) {
        if this.kind is Spot {
            var p = unsafe this.data.spot
            p.x += 1
            this.data.spot = p
        }
    }

    string describe(read this) {
        return match read this.kind {
            Integer => $"integer {unsafe this.data.integer}".toString()
            Real => $"real {unsafe this.data.real}".toString()
            Spot => $"spot {unsafe this.data.spot.x}, {unsafe this.data.spot.y}".toString()
        }
    }
}

void main() {
    var values = List<Value> {
        Value { kind = Kind.Integer, data = Payload { integer = 9000000000 } },
        Value { kind = Kind.Real, data = Payload { real = 0.25 } },
        Value { kind = Kind.Spot, data = Payload { spot = Point { x = 3, y = 4 } } },
    }
    values[2].moveRight()
    for value in read values {
        print(value.describe())
    }
    print(Memory.sizeOf<Payload>())
}
```

```text
integer 9000000000
real 0.25
spot 4, 4
8
```

The struct keeps the tag, and each read of the union trusts it. `moveRight` cannot write `this.data.spot.x`
alone: it reads the point, changes the copy and writes it back whole.

### In raw memory

```sg
union Cell {
    long integer
    double real
}

void main() {
    var cells = Memory.allocate<Cell>(3)
    unsafe {
        cells[0].integer = 40
        cells[0].integer = cells[0].integer + 2
        cells[1].real = 2.5
        cells[2] = Cell { real = cells[1].real * 4.0 }
    }
    var view = unsafe Memory.view(cells, 3)
    print(unsafe view[0].integer)
    print(unsafe view[2].real)
    print(Memory.sizeOf<Cell>() * view.length())
    unsafe Memory.free(cells)
}
```

```text
42
10
24
```

A union is plain data, so it lies in raw memory as any item does. Inside the `unsafe` block its fields are
read and written where they lie; through the view each read is still marked.

## What the compiler refuses

### A variant without its values

```sg error
union Shape {
    Circle(int radius)
    Empty
}

void main() {
    var shape = Shape.Circle
}
```

```text
error: `Circle` carries 1 value(s) and cannot be built without them
  --> example.sg:7:17
 7 |     var shape = Shape.Circle
   |                 ^^^^^^^^^^^^
  hint: `Shape.Circle(radius)`
```

### Variants and fields in one union

```sg error
union Shape {
    Circle(int radius)
    Rect(int width, int height)
    string label
}

void main() {
}
```

```text
error: a union holds variants or fields, not both
  a union of variants knows which one it holds; a union of fields is laid out as C lays it out, and each line of it is a field
  --> example.sg:4:12
 4 |     string label
   |            ^^^^^
  hint: a value every variant carries is written in each variant: `Name(string label)`
```

### Variants that carry nothing

```sg error
union Light {
    Red
    Green
}

void main() {
}
```

```text
error: a union holds variants that carry data, and no variant of `Light` carries any
  --> example.sg:1:7
 1 | union Light {
   |       ^^^^^
  hint: a list of names is an enum
```

### A union inside itself

```sg error
union Tree {
    Leaf(int value)
    Node(Tree left, Tree right)
}

void main() {
}
```

```text
error: union `Tree` contains itself, so it has no finite size
  --> example.sg:3:10
 3 |     Node(Tree left, Tree right)
   |          ^^^^
  hint: put it behind a pointer: `Tree* left`
```

`Node(Tree* left, Tree* right)` keeps each side on the heap, built with `new Tree.Leaf(1)`.

### A field read without `unsafe`

```sg error
union Bits {
    uint word
    float number
}

void main() {
    var bits = Bits { number = 1.0 }
    print(bits.word)
}
```

```text
error: a field of a union is read as its own type, whichever field was written last, so it is written inside `unsafe`
  --> example.sg:8:11
 8 |     print(bits.word)
   |           ^^^^^^^^^
  hint: `unsafe bits.word`, or `unsafe { ... }` around several statements
```

### A field changed in place

```sg error
union Bits {
    uint word
    float number
}

void main() {
    var bits = Bits { word = 1 }
    bits.word += 1
    print(unsafe bits.word)
}
```

```text
error: a field of a union is read inside `unsafe`, so it is not changed in place
  --> example.sg:8:5
 8 |     bits.word += 1
   |     ^^^^^^^^^
  hint: `bits.word = unsafe bits.word + ...`
```

### A part of a field written

```sg error
union Bits {
    uint word
    byte[4] bytes
}

void main() {
    var bits = Bits { word = 0 }
    bits.bytes[0] = 1
    print(unsafe bits.word)
}
```

```text
error: a field of a union is written whole: what lies inside it is not written on its own
  --> example.sg:8:5
 8 |     bits.bytes[0] = 1
   |     ^^^^^^^^^^
  hint: read it, change the copy and write it back: `var part = unsafe bits.bytes`, then `bits.bytes = part`
```

### A field lent

```sg error
union Bits {
    uint word
    float number
}

void show(read uint word) {
    print(word)
}

void main() {
    var bits = Bits { number = 1.0 }
    unsafe {
        show(read bits.word)
    }
}
```

```text
error: a field of a union is not lent: the checker does not know that the union holds it
  --> example.sg:13:19
 13 |         show(read bits.word)
    |                   ^^^^^^^^^
  hint: copy it out: `var part = unsafe bits.word`
```

### Built with two fields

```sg error
union Bits {
    uint word
    float number
}

void main() {
    var bits = Bits { word = 1, number = 2.0 }
    print(unsafe bits.word)
}
```

```text
error: a union is built with one of its fields, and this gives 2
  a union holds one field at a time: they all start where it starts
  --> example.sg:7:33
 7 |     var bits = Bits { word = 1, number = 2.0 }
   |                                 ^^^^^^
```

### A field that owns memory

```sg error
union Name {
    string text
    int code
}

void main() {
}
```

```text
error: a union holds plain data, and `string` is not
  plain data is numbers, `bool`, `char`, raw pointers, `CFunc`, and arrays, structs and unions of them: what C lays out
  --> example.sg:2:5
 2 |     string text
   |     ^^^^^^
```

Whichever field was written last, the bytes of a text would be read as a number, or a number as a text; and
nothing would know to free the text.

### Compared by its fields

```sg error
union Bits : IEquatable {
    uint word
    float number
}

void main() {
}
```

```text
error: union `Bits` cannot be `IEquatable`
  a union does not know which of its fields it holds, so it is not compared by them
  --> example.sg:1:14
 1 | union Bits : IEquatable {
   |              ^^^^^^^^^^
  hint: read the field it holds inside `unsafe` and compare that
```
