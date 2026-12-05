---
name: distinct
kind: keyword
summary: Makes a number type under a name of its own, which mixes with no other number without a cast.
see: alias, struct, enum, public, int, long, double, operators
learn: ../docs/learn/book/05-structs-and-enums.md#distinct-types-distinct
---

## Forms

| Form | What it is |
|---|---|
| `distinct UserId = long` | a new type made of a number type, at the top of a file |
| `public distinct Meters = double` | one other modules can name too |
| `UserId id = 5`, `id + 1`, `id == 5` | a number written in the program takes the type |
| `id + other`, `id < other`, `-id` | the operators of its base, between two values of the one type |
| `(UserId)n`, `(long)id`, `(OrderId)id` | a cast, to the type and from it |
| `(UserId)(a + b)`, `(Meters)2.5`, `(stock.ItemId)n` | what is cast may be a value in parentheses |
| `UserId`, `UserId?`, `List<UserId>`, `HashMap<UserId, string>` | it goes wherever its base goes |
| `vector Cents[4]`, `(Cents[4])v` | a vector of it, made from its array and turned back into one |
| `distinct AdminId = UserId` | one more type, of the same base |

## What it means

`distinct Name = Type` makes a new type out of a number type: an integer type (`int`, `long`, `byte`, ...) or a
fractional one (`float`, `double`). It holds what its base holds and takes the same room, but it is a type of
its own: a `UserId` is not given where an `OrderId` or a `long` is taken, and the other way round. An id that is
taken for another id, or metres added to seconds, is then a compile error, not a wrong number.

A number written in the program takes the type where one is expected, with a `-` in front too: `UserId id =
5`, `id + 1`, `2 * distance`, `return 0`. It has to fit the base, as it would for the base. No other number
becomes a distinct type on its own, and a distinct type becomes no other: nothing widens into it or out of it.
A cast says the change where it is made, `(UserId)n` to the type and `(long)id` from it, and follows the rules
of a cast to and from the base, so `(Level)wide` panics when `wide` does not fit a `byte` under `Level`. A cast
between two distinct types is written the same way: `(OrderId)id`. A name in parentheses in front of `-` is a
value, so `(Cents)-5` subtracts 5 from the type and is an error, whose fix is `(Cents)(-5)`.

A distinct type has the operators of its base, between two values of the one type: `+`, `-`, `*`, `/`, `%`,
the comparisons, and for an integer the bit operators and the shifts. Arithmetic gives the type again, so
`Meters * Meters` is `Meters`: the language keeps no units. A comparison gives a `bool`. A sum that does not
fit panics as it does for the base, and the hint of the panic casts to the base, which has the methods that
give `null` or wrap around: `((byte)level).tryAdd((byte)by)`. A distinct integer is an integer where one of
any type goes: an index, an end of a slice, the count of a shift; and a range between two values of the type
counts values of it, `for slot in 0..last`.

It is written, compared, ordered and hashed as its base is: `print(id)` writes the number, `$"{m:F2}"` takes
the letters of the base, a distinct integer is the key of a `HashMap`, and a `match` on one has numbers and
ranges in its arms. It has none of the methods of its base and none of its members: `id.abs()` and
`UserId.MaxValue` are errors, written `((long)id).abs()` and `(UserId)long.MaxValue`. It has no methods of its
own either: a type with methods is a struct.

It goes wherever its base goes: a field, a parameter, a const, a static, an item of a collection, an `atomic`
value, a bit field, a packed struct, raw memory, a `vector` (`vector Cents[4]`, cast to and from `Cents[4]`),
and a signature of C, where it is the base itself. The header of a library names it as SG does,
`typedef int64_t UserId;`, and writes `UserId` where an `export` function takes or gives one. In compiled code
nothing is left of it but its base: no byte and no instruction more.

A distinct type is written at the top level of a file, one on a line, and is seen by every file of its
module. It stays in its module unless it is written `public distinct`, and a `public` function cannot show
one that is not `public`. It takes no type parameters. `distinct` is a word only at the top of a file, in
front of a name and `=`; elsewhere it is a name.

An `alias` is the other choice: a second name for the same type, which mixes freely. A struct of one field
keeps any type, a text too, under a name of its own, with methods, and is read through its field.

## Examples

### Two ids that cannot be taken for each other

```sg
distinct UserId = long
distinct OrderId = long

struct Order {
    OrderId id
    UserId buyer
}

string label(UserId user, OrderId order) {
    return $"user {user}, order {order}".toString()
}

void main() {
    UserId user = 42
    OrderId order = 1007
    var placed = Order { id = order, buyer = user }
    print(label(placed.buyer, placed.id))
    print(user == 42)
    print(order + 1)
}
```

```text
user 42, order 1007
true
1008
```

`label` takes a `UserId` and then an `OrderId`: with the two the other way round, the call does not compile.
Both print as the numbers they are. `42` and `1007` take the type of the variable they are given to, and `1`
the type of `order`.

### A unit

```sg
distinct Meters = double
distinct Seconds = double

Meters lap(Meters track, int times) {
    return track * (Meters)times
}

void main() {
    Meters track = 400
    Meters run = lap(track, 5) + 195.5
    Seconds time = 512.25
    print(run)
    print(run > 2 * track)
    print(-run)
    double speed = (double)run / (double)time
    print($"{speed:F2} m/s")
}
```

```text
2195.5
true
-2195.5
4.29 m/s
```

`400`, `195.5` and `2` take the type `Meters`. `times` is an `int`, so it is cast before it multiplies. To
divide metres by seconds both are cast to `double`: no operator takes a `Meters` and a `Seconds`.

### To the base and back

```sg
distinct Cents = long
distinct Percent = int

Cents withTax(Cents price, Percent tax) {
    long more = (long)price * (long)tax / 100
    return price + (Cents)more
}

void main() {
    long given = long.parse("1999") ?? 0
    Cents price = (Cents)given
    Cents total = withTax(price, 20)
    print(total)
    print((Cents)(given * 2 + 1))
    print(((long)total).abs())
    print($"{(double)total / 100:F2}")
}
```

```text
2398
3999
2398
23.98
```

What `long.parse` gives is a `long`, made a `Cents` by a cast. A value in parentheses is cast whole:
`(Cents)(given * 2 + 1)`. A method of the base is called on the base, `((long)total).abs()`.

### An index, a range, a `match` and a key

```sg
distinct Slot = int
distinct Level = byte

string name(Level level) {
    return match level {
        0 => "off"
        1..=9 => "low"
        _ => "high"
    }
}

void main() {
    var levels = Level[4] { 0, 3, 12, 7 }
    Slot last = 4
    for slot in 0..last {
        print($"{slot}: {name(levels[slot])}")
    }
    var seen = HashSet<Level>()
    for level in levels {
        _ = seen.add(level)
    }
    print(seen.contains(12))
    Slot high = 1
    print(high << 3)
}
```

```text
0: off
1: low
2: high
3: low
true
8
```

`for slot in 0..last` counts `Slot`s, and `levels[slot]` takes one as its index. The arms of the `match` are
numbers and a range of the base, a `byte`, and `_` takes the rest. `Level` is the item of a `HashSet`, as a
`byte` is.

### In a signature of C, a packed struct and an atomic value

```sg
distinct Offset = long
distinct Ticks = ulong

extern {
    Offset llabs(Offset n)
}

packed struct Stamp {
    Offset from
    Ticks at
}

static atomic Ticks clock = atomic 0

void main() {
    Offset back = -12
    print(unsafe llabs(back))
    _ = clock.fetchAdd(5)
    var stamp = Stamp { from = back, at = clock.load() }
    print(stamp.at + 1)
    print($"{Memory.sizeOf<Offset>()} {Memory.sizeOf<Stamp>()}")
}
```

```text
12
6
8 16
```

C's `llabs` takes and gives a `long long`, which is what an `Offset` is in compiled code. The sizes are the
sizes of the bases: 8 bytes, and 16 for the two fields of the packed struct.

### From another module

```text
shop/
  main.sg
  stock/
    item.sg
```

```sg file title="shop/stock/item.sg"
public distinct ItemId = int
distinct Shelf = int

public struct Item : IFormattable {
    public ItemId id
    public string name
}

public ItemId next(ItemId id) {
    Shelf step = 1
    return id + (ItemId)step
}
```

```sg file title="shop/main.sg"
use stock

distinct ItemId = long

void main() {
    stock.ItemId first = 1
    var pen = Item { id = next(first), name = "pen".clone() }
    print(pen)
    ItemId mine = 500
    print(mine + (ItemId)pen.id)
    print((stock.ItemId)(mine - 497) == pen.id + 1)
}
```

```text
$ cd shop
$ sg main.sg
Item { id = 2, name = "pen" }
502
true
```

`stock.ItemId` and the program's own `ItemId` are two types, of two bases. A cast names the module too:
`(stock.ItemId)(mine - 497)`. `Shelf` stays inside `stock`.

## What stops the program

### A sum that does not fit the base

```sg panic
distinct Level = byte

Level raise(Level level, Level by) {
    return level + by
}

void main() {
    print(raise(200, 50))
    print(raise(200, 56))
}
```

```text
250
panic: overflow: 200 + 56 does not fit in byte
  --> example.sg:4:12
 4 |     return level + by
   |            ^^^^^^^^^^
  hint: `Level` has none of the methods of `byte`: `((byte)level).tryAdd((byte)by)` gives `null` instead, and `wrappingAdd` wraps around
```

A `Level` holds what a `byte` holds, 0 to 255. `tryAdd` and `wrappingAdd` are methods of `byte`, so the hint
casts both sides to it; what they give is a `byte?` and a `byte`, cast back where a `Level` is wanted:
`(Level)((byte)level).wrappingAdd((byte)by)`.

## What the compiler refuses

### One distinct type where another is taken

```sg error
distinct UserId = long
distinct OrderId = long

void cancel(OrderId order) {
    print($"order {order} cancelled")
}

void main() {
    UserId user = 42
    cancel(user)
}
```

```text
error: expected `OrderId`, found `UserId`
  --> example.sg:10:12
 10 |     cancel(user)
    |            ^^^^
  hint: `OrderId` is a type of its own, which no other number becomes without a cast: `(OrderId)user`
```

### A distinct type mixed with its base

```sg error
distinct Meters = double

void main() {
    Meters track = 400
    double extra = 12.5
    print(track + extra)
}
```

```text
error: `Meters` and `double` do not mix: `Meters` is a type of its own
  a distinct type takes a number written in the program, and no other number without a cast
  --> example.sg:6:11
 6 |     print(track + extra)
   |           ^^^^^^^^^^^^^
  hint: convert one side to the type of the other: `(Meters)extra`
```

`extra` is a `double` in a variable, not a number written in the program: `track + 12.5` compiles.

### A method of the base

```sg error
distinct Meters = double

void main() {
    Meters area = 16
    print(area.sqrt())
}
```

```text
error: type `Meters` has no method `sqrt`
  a distinct type has the operators of its base, `double`, and none of its methods
  --> example.sg:5:16
 5 |     print(area.sqrt())
   |                ^^^^
  hint: call it on the `double`: `((double)area).sqrt(...)`, and cast what it gives where a `Meters` is wanted
```

### Built by its name

```sg error
distinct UserId = long

void main() {
    var user = UserId(42)
    print(user)
}
```

```text
error: `UserId` is a distinct type, and a value becomes one with a cast
  --> example.sg:4:16
 4 |     var user = UserId(42)
   |                ^^^^^^^^^^
  hint: `(UserId)42`
```

### A distinct type of a text

```sg error
distinct Email = string

void main() {
    print("hello")
}
```

```text
error: a distinct type is made of a number type, and `string` is not one
  the whole and the fractional types are: `int`, `long`, `byte`, `double` and the others
  --> example.sg:1:18
 1 | distinct Email = string
   |                  ^^^^^^
  hint: a struct of one field keeps any type under a name of its own: `struct Email { string value }`
```

### A number that does not fit the base

```sg error
distinct Level = byte

void main() {
    Level level = 300
    print(level)
}
```

```text
error: `300` does not fit in byte
  --> example.sg:4:19
 4 |     Level level = 300
   |                   ^^^
```

### A member of the base

```sg error
distinct UserId = long

void main() {
    print(UserId.MaxValue)
}
```

```text
error: `UserId` is a distinct type, which has the operators of `long` and none of its members
  --> example.sg:4:11
 4 |     print(UserId.MaxValue)
   |           ^^^^^^
  hint: name `long` in front of the dot, and cast what it gives: `(UserId)...`
```

### A distinct type inside a function

```sg error
void main() {
    distinct Count = int
    Count n = 3
    print(n)
}
```

```text
error: there is no type named `distinct`
  a distinct type is written at the top of a file, outside every function: `distinct X = int`
  --> example.sg:2:5
 2 |     distinct Count = int
   |     ^^^^^^^^
```

Inside a function, `distinct` is a name, so the line reads as a variable `Count` of a type `distinct`.

### A public function that shows a private distinct type

A file added to `shop/stock/`:

```sg file title="shop/stock/plan.sg"
public Shelf top() {
    return 9
}
```

```text
$ cd shop
$ sg main.sg
error: `top` is public, but it shows `Shelf`, which is not
  --> stock/plan.sg:1:14
 1 | public Shelf top() {
   |              ^^^
  `Shelf` is defined here, without `public`:
  --> stock/item.sg:2:10
 2 | distinct Shelf = int
   |          ^^^^^
  hint: write `public` in front of `Shelf`, or take it off `top`
```
