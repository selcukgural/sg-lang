---
name: flags
kind: keyword
summary: Makes an enum whose value is a set of its variants, each a bit of an unsigned integer.
see: enum, distinct, operators, match, const, uint, byte
learn: ../docs/learn/book/05-structs-and-enums.md#sets-of-flags-flags-enum
---

## Forms

| Form | What it is |
|---|---|
| `flags enum Access : uint { Read` / `Write }` | an enum whose value is a set of its variants, at the top of a file |
| `public flags enum Mode : byte { ... }` | one other modules can name too |
| `Read`, `Hidden = 1 << 7`, `All = Read \| Write` | a flag: the next bit, a bit that is written, or flags above it under one name |
| `Access.Read \| Access.Write`, `a & b`, `a ^ b`, `~a` | the flags of either set, of both, of one alone, and those a set does not have |
| `a \|= Access.Exec`, `a &= ~Access.Write`, `a ^= b` | a set changed where it is |
| `a.has(Access.Write)`, `a.isEmpty()` | whether a set has every flag asked for, and whether it has none |
| `for flag in a { ... }` | each flag of the set, in the order the enum writes them |
| `Access.none()` | the set with no flag |
| `(uint)a`, `Access.fromValue(n)` | the bits of a set, and the set of a number or `null` |
| `a == b`, `a != b` | whether two sets have the same flags |

## What it means

The value of an enum is one of its variants. The value of a `flags enum` is a set of them: any number of its
flags, none of them too. Each flag is one bit of the unsigned integer type the enum names (`byte`, `ushort`,
`uint`, `ulong` or `nuint`), so a `byte` has room for eight flags and a `uint` for thirty-two. A set takes the
room of that integer and is copied as one.

A flag with nothing written is the bit after the highest bit of the flags above it, and the first is 1: three
flags are 1, 2 and 4. `= value` writes the bits. The value is a const of the enum's integer type, made of
numbers, consts, operators and the flags above it, each written by its name alone or by the enum's: `Hidden = 1 << 7`,
`All = Read | Write`, `All = Access.Read | Access.Write`. It is one bit that no flag above it is, or bits that flags above it are, which gives
several flags one name. A value of 0, the bits of another variant, a bit that no flag above is and a number
that does not fit the type are compile errors; so is a flag with nothing written when no bit is left.

`a | b` is the set of the flags of either, `a & b` of the flags of both, `a ^ b` of the flags of one alone, and
`~a` of the flags of the enum that `a` does not have: only bits that are flags, so every value is a set of
flags of the enum. `|=`, `&=` and `^=` change a set where it is, and `a &= ~Access.Write` takes a flag out.
Both sides are sets of the one enum: a number or the flags of another enum is an error. A side may be a set a
`T*` owns, as `boxed | Access.Write`, and `has` and `isEmpty` read through it too. Two sets are compared
with `==` and `!=`. A set has no arithmetic, no shifts and no order. The bit operators come before the
comparisons, so `a & b == c` compares `a & b` with `c`.

`a.has(b)` tells whether `a` has every flag of `b`; `b` may be several flags, `a.has(Access.Read |
Access.Write)`, and every set has the set with no flag. `a.isEmpty()` tells whether `a` has no flag, and
`Access.none()` is that set. A set is not a `bool`: `if a & Access.Write` is an error whose hint is `has`.

`for flag in a` gives each flag of the set, one bit each, in the order the enum declares them: a variant of
several bits is not given, its flags are. The loop goes over a copy of the set made as it starts, so a change of
`a` in the body is not seen, and nothing is made on the heap.

A set is written as its flags, in the order the enum declares them, with ` | ` between them: `Read | Write`. A
variant of several bits is written as the flags it is made of, and the set with no flag is written `none`.

`(uint)a` gives the bits of a set as a number, and a cast to another integer type follows that type's rules.
`Access.fromValue(n)` goes the other way and gives an `Access?`: the set whose bits `n` is, or `null` when a
bit of `n` is no flag. 0 is the set with no flag. The bits that are no flag are dropped first with the mask of
every flag: `Access.fromValue(n & (uint)~Access.none()) ?? Access.none()`. `(Access)n` is an error whose hint is `fromValue`, since not
every number is a set.

The language gives a `flags enum` what a set needs: it is `ICopyable`, `IEquatable`, `IHashable` and
`IFormattable` with nothing written, so a set is the key of a `HashMap` and an item of a `HashSet`, and it takes
no interface after its integer type. It may have methods of its own after its flags, as any enum; `has`,
`isEmpty`, `none` and `fromValue` are the language's and are not written again.

A set is no one variant, so `match` and `is` do not take it apart: a flag is asked for with `has`.

It goes where a value goes: a variable, a field, a const, a static, a parameter, an item of a collection. It
does not go into a signature of C, into plain data read out of bytes, into raw memory or into an `atomic`
value, where a bit that is no flag could come in: there it goes as `(uint)a` and comes back through
`fromValue`. In compiled code a set is its integer: `|` is one instruction, and `has` is an AND and a
comparison.

`flags` is a word only in front of `enum`; elsewhere it is a name. An enum with numbers (`enum Level : int`)
is the type for a value that is one of several, each with a number, and a
[distinct type](distinct.md) with consts is the type for bits that are only numbers.

## Examples

### A set of flags

```sg
flags enum Access : uint {
    Read
    Write
    Exec
}

void main() {
    var access = Access.Read | Access.Write
    print(access)
    print(access.has(Access.Write))
    print(access.has(Access.Exec))
    access |= Access.Exec
    access &= ~Access.Write
    print(access)
    print(~access)
    print(Access.none())
}
```

```text
Read | Write
true
false
Read | Exec
Write
none
```

`Read`, `Write` and `Exec` are the bits 1, 2 and 4. `access &= ~Access.Write` keeps every flag but `Write`.
`~access` is `Write`, the one flag of the enum that `access` does not have.

### Going over the flags

```sg
flags enum Access : uint {
    Read
    Write
    Exec
    All = Read | Write | Exec
}

void main() {
    var access = Access.Read | Access.Exec
    for flag in access {
        print($"{flag} {(uint)flag}")
    }
    var count = 0
    for flag in Access.All {
        if access.has(flag) {
            count += 1
        }
    }
    print(count)
}
```

```text
Read 1
Exec 4
2
```

`for` gives the flags of one bit that the set has, in the order of the enum. `All` is given as its three flags.

### The bits of the flags

```sg
const uint Top = 1 << 31

flags enum Open : uint {
    Read
    Write
    Create = 0x40
    Truncate
    Both = Read | Write
    Sync = Top
}

void main() {
    print((uint)Open.Write)
    print((uint)Open.Truncate)
    print((uint)Open.Both)
    print(Open.Both)
    print(Open.Both == Open.Read | Open.Write)
    print(~Open.none())
    print((uint)~Open.none())
}
```

```text
2
128
3
Read | Write
true
Read | Write | Create | Truncate | Sync
2147483843
```

`Truncate` has nothing written, so it is the bit after `Create`: 0x80. `Both` is a name for two flags; a set
is written by its flags, so it prints as `Read | Write` and is equal to it. `~Open.none()` is every flag of the
enum, and no other bit of the `uint`.

### Asking for flags

```sg
flags enum Style : byte {
    Bold
    Italic
    Underline
}

string describe(Style style) {
    if style.isEmpty() {
        return "plain"
    }
    if style.has(Style.Bold | Style.Italic) {
        return "bold and italic"
    }
    if !(style & (Style.Bold | Style.Italic)).isEmpty() {
        return "bold or italic"
    }
    return "neither"
}

void main() {
    print(describe(Style.none()))
    print(describe(Style.Bold | Style.Italic | Style.Underline))
    print(describe(Style.Italic))
    print(describe(Style.Underline))
    print(Style.Bold.has(Style.none()))
}
```

```text
plain
bold and italic
bold or italic
neither
true
```

`has` asks for every flag of its set. To ask for any of them, the sets are met with `&` and the result is
asked whether it is empty.

### To a number and back

```sg
flags enum Attributes : byte {
    ReadOnly
    Hidden
    System
    Archive = 0x20
}

string told(byte bits) {
    return match Attributes.fromValue(bits) {
        null => $"{bits:x2} has a bit that is no attribute".toString()
        var found => $"{bits:x2} is {found}".toString()
    }
}

void main() {
    var attributes = Attributes.Hidden | Attributes.Archive
    byte bits = (byte)attributes
    print(bits)
    print(told(bits))
    print(told(0x03))
    print(told(0x00))
    print(told(0x10))
    print((int)attributes + 1)
}
```

```text
34
22 is Hidden | Archive
03 is ReadOnly | Hidden
00 is none
10 has a bit that is no attribute
35
```

The byte 0x10 is no flag of `Attributes`, so `fromValue` gives `null` for it; a byte from a file is read this
way. `(int)attributes` is a cast of the `byte`, and what follows is arithmetic on an `int`.

### In a struct, a list and a map, with a method of its own

```sg
flags enum Access : byte {
    Read
    Write
    Exec

    bool readOnly(read this) {
        return this == Access.Read
    }
}

struct File : IFormattable {
    string name
    Access access
}

const Access Default = Access.Read | Access.Write

void main() {
    var files = List<File>()
    files.add(File { name = "notes.txt", access = Default })
    files.add(File { name = "run.sh", access = Default | Access.Exec })
    files.add(File { name = "license", access = Access.Read })
    var counts = HashMap<Access, int>()
    for file in read files {
        var count = counts.getOrAdd(file.access, 0)
        count += 1
        if file.access.readOnly() {
            print($"{file.name} is only read")
        }
    }
    print(files[1])
    print(counts.get(Access.Write | Access.Read) ?? 0)
    print(counts.get(Access.Exec) ?? 0)
}
```

```text
license is only read
File { name = "run.sh", access = Read | Write | Exec }
1
0
```

Two sets with the same flags are one key, in whatever order they were joined. A const of the enum is a set
found when the program is compiled.

### From another module

```text
disk/
  main.sg
  perm/
    mode.sg
```

```sg file title="disk/perm/mode.sg"
public flags enum Mode : ushort {
    Read
    Write
    Exec = 0x40

    public bool writable(read this) {
        return this.has(Mode.Write)
    }
}

public const Mode Default = Mode.Read | Mode.Write
```

```sg file title="disk/main.sg"
use perm

void main() {
    var mode = perm.Default | perm.Mode.Exec
    print(mode)
    print(mode.writable())
    print(perm.Mode.fromValue(0x41) ?? perm.Mode.none())
    print(perm.Mode.fromValue(4) is null)
}
```

```text
$ cd disk
$ sg main.sg
Read | Write | Exec
true
Read | Exec
true
```

A flag of another module is written with the module in front, and so are `none` and `fromValue`.

## What the compiler refuses

### A flag asked for with `&`

```sg error
flags enum Access : uint {
    Read
    Write
}

void main() {
    var access = Access.Read
    if access & Access.Write {
        print("writes")
    }
}
```

```text
error: expected `bool`, found `Access`
  --> example.sg:8:8
 8 |     if access & Access.Write {
   |        ^^^^^^^^^^^^^^^^^^^^^
  hint: a flag is asked for with `has`: `access.has(Access.Write)`
```

`access & Access.Write` is a set, and a condition is a `bool`. `access.has(Access.Write)` is the question.

### A number joined to a set

```sg error
flags enum Access : uint {
    Read
    Write
}

void main() {
    var access = Access.Read | 2
    print(access)
}
```

```text
error: operator `|` is not defined for `Access` and `int`
  `|` takes two sets of the flags of `Access`
  --> example.sg:7:18
 7 |     var access = Access.Read | 2
   |                  ^^^^^^^^^^^^^^^
  hint: the flags of a number, or `null` when a bit of it is no flag: `Access.fromValue(2)`
```

Not every number is a set of flags, so a number is no set. `Access.fromValue(2)` gives the set, or `null`.

### A cast from a number

```sg error
flags enum Access : uint {
    Read
    Write
}

void main() {
    uint bits = 7
    var access = (Access)bits
    print(access)
}
```

```text
error: a value is cast to a number type or to `char`, and `Access` is neither
  not every bit of a number is a flag
  --> example.sg:8:18
 8 |     var access = (Access)bits
   |                  ^^^^^^^^
  hint: the flags of a number, or `null` when a bit of it is no flag: `Access.fromValue(bits)`
```

The bit 4 of 7 is no flag of `Access`. `fromValue` gives a `null` for it that the program has to meet.

### `match` on a set

```sg error
flags enum Access : uint {
    Read
    Write
}

void main() {
    var access = Access.Read | Access.Write
    match access {
        Read => print("reads")
        Write => print("writes")
    }
}
```

```text
error: `match` takes one variant of an enum, and an `Access` is a set of its flags
  --> example.sg:8:11
 8 |     match access {
   |           ^^^^^^
  hint: a flag is asked for with `has`: `access.has(Access.Read)`
```

A set may be both `Read` and `Write`, or neither, so it is no one variant. Each flag is asked for with `has`.

### Arithmetic and order

```sg error
flags enum Access : uint {
    Read
    Write
}

void main() {
    var access = Access.Read + Access.Write
    print(access)
}
```

```text
error: operator `+` is not defined for `Access` and `Access`
  an `Access` is a set of flags: it has `|`, `&`, `^`, `~`, `==` and `!=`, and neither arithmetic nor an order
  --> example.sg:7:18
 7 |     var access = Access.Read + Access.Write
   |                  ^^^^^^^^^^^^^^^^^^^^^^^^^^
```

`Access.Read | Access.Write` joins the two. A set has no order either: `<` is the same error, and a list of
sets is not sorted.

### A signed type, or none

```sg error
flags enum Access : int {
    Read
    Write
}

void main() {
}
```

```text
error: the flags of an enum are the bits of an unsigned integer, and `int` has a sign
  --> example.sg:1:21
 1 | flags enum Access : int {
   |                     ^^^
  hint: `uint`
```

The flags are the bits of an unsigned integer. A `flags enum` with no type after its name is told to name one.

### An interface

```sg error
flags enum Access : uint, IComparable {
    Read
    Write
}

void main() {
}
```

```text
error: a `flags enum` takes no interface, and `IComparable` is written
  it is `ICopyable`, `IEquatable`, `IHashable` and `IFormattable` as the language gives it, and a set has no order
  --> example.sg:1:27
 1 | flags enum Access : uint, IComparable {
   |                           ^^^^^^^^^^
```

Nothing is written after the integer type: a set is copied, compared with `==`, hashed and written already.

### A bit that no flag above is

```sg error
flags enum Access : uint {
    Read
    Write
    All = 7
}

void main() {
}
```

```text
error: `All` has the bit 0x4, which no flag above it is
  a variant of several bits joins flags written above it: `All = Read | Write`
  --> example.sg:4:5
 4 |     All = 7
   |     ^^^
```

7 is the bits 1, 2 and 4, and no flag above `All` is 4. With `Exec` written above it, `All = Read | Write |
Exec` is the name of the three.

### A flag written below

```sg error
flags enum Access : uint {
    All = Read | Write
    Read
    Write
}

void main() {
}
```

```text
error: `Read` is written below this flag of `Access`
  a flag is made of numbers, consts and the flags above it
  --> example.sg:2:11
 2 |     All = Read | Write
   |           ^^^^
```

The bits of a flag are found from the flags above it, so `All` comes after `Read` and `Write`.

### No flag at 0

```sg error
flags enum Access : uint {
    None = 0
    Read
}

void main() {
}
```

```text
error: `None` is 0, which is no flag
  a flag is a bit of the set
  --> example.sg:2:5
 2 |     None = 0
   |     ^^^^
  hint: the set with no flag in it is `Access.none()`
```

Every set has the set with no flag, so it is no flag to ask for. It is `Access.none()`, and it is written
`none`.

### More flags than bits

```sg error
flags enum Days : byte {
    Monday
    Tuesday
    Wednesday
    Thursday
    Friday
    Saturday
    Sunday
    Holiday
    Other
}

void main() {
}
```

```text
error: no bit of byte is left for this flag
  byte has 8 bits, and the flags above have the highest
  --> example.sg:10:5
 10 |     Other
    |     ^^^^^
```

A `byte` has eight bits. `flags enum Days : ushort` has room for sixteen flags.

### A function the language gives

```sg error
flags enum Access : uint {
    Read
    Write

    bool has(read this, Access other) {
        return true
    }
}

void main() {
}
```

```text
error: `Access` is a `flags enum`, and the language gives it `has`
  --> example.sg:5:10
 5 |     bool has(read this, Access other) {
   |          ^^^
```

`has`, `isEmpty`, `none` and `fromValue` mean the same for every `flags enum`, so no enum writes its own.

### In a signature of C

```sg error
flags enum Access : uint {
    Read
    Write
}

extern "c" {
    int chmod(read CString path, Access access)
}

void main() {
}
```

```text
error: the C function `chmod` cannot take an `Access`
  C takes integers, `float`, `double`, `bool`, `raw T`, plain structs, vectors, `ref T` and `read T` of plain data, and `read CString`
  --> example.sg:7:34
 7 |     int chmod(read CString path, Access access)
   |                                  ^^^^^^
```

C could give back a number with a bit that is no flag. The function takes a `uint`, the call gives it
`(uint)access`, and what comes back goes through `fromValue`.
