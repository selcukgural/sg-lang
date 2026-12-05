---
name: enum
kind: keyword
summary: Declares a type whose value is one of a list of names, which can stand for numbers or be flags.
see: union, match, is, flags, struct, interface
learn: ../docs/learn/book/05-structs-and-enums.md#enums
---

## Forms

| Form | What it is |
|---|---|
| `enum Name { A ... }` | a type with one name on each line, its variants |
| `Name.A` | a value, written with the enum's name in front |
| `enum Name : ICopyable, IFormattable` | an enum that takes built-in interfaces |
| `T m(read this)`, `ref this`, `this` | a method, written after or between the variants |
| `enum Name : byte { A = 1 ... }` | an enum with numbers: an integer type first, a number for each variant |
| `flags enum Name : uint { A ... }` | an enum whose value is a set of its variants: see `flags` |
| `(byte)value`, `Name.fromValue(n)` | the number of a variant; the variant of a number, or `null` |

## What it means

An enum lists its variants, one per line, with no commas, and a value of it is always exactly one of them. The
variants are names and carry nothing; a type whose variants carry values is a [`union`](union.md). An enum is
written with its name in front, `Light.Red`, and in a pattern without it: `Red`.

`match` on an enum must have an arm for every variant, so a variant added later shows each place that has to
handle it. `is` tests for one variant in a condition.

An enum has one owner and is moved like a struct, unless it is marked `ICopyable`. It is printed only when it is
`IFormattable`, and compared with `==` only when it is `IEquatable`. An enum may have methods, as a struct does,
but no fields.

An enum with numbers names its integer type first, `enum Block : byte`: any of `byte`, `sbyte`, `short`,
`ushort`, `int`, `uint`, `long`, `ulong` and `nint`. Each variant stands for a number: the one written, or one
more than the variant above, the first 0. Two variants with one number are an error, so a number names one
variant. A cast gives the number, and `fromValue` goes the other way.

A value that is several of its variants at once, a file both read and written, is a set of flags:
`flags enum Access : uint`, whose variants are bits, on the page of `flags`.

## Examples

### Plain variants

```sg
enum Light : ICopyable, IFormattable, IEquatable {
    Red
    Yellow
    Green
}

void main() {
    var light = Light.Red
    var before = light
    light = Light.Green
    print($"{before} then {light}")
    print(light == Light.Green)
}
```

```text
Red then Green
true
```

`ICopyable` makes `var before = light` a copy, so both can be used. A variant is printed by its name alone.

### Numbers

```sg
enum Block : byte, ICopyable, IFormattable {
    Extension = 0x21
    Image = 0x2C
    Trailer = 0x3B
}

enum Level : int, ICopyable, IComparable, IFormattable {
    Low = 10
    Middle
    High = 30
}

string describe(byte code) {
    return match Block.fromValue(code) {
        null => $"no block starts with {code:x2}".toString()
        var block => $"{block} starts with {(byte)block:x2}".toString()
    }
}

void main() {
    print(describe(0x2C))
    print(describe(0x00))
    print((int)Level.Middle)
    var levels = List<Level> { Level.High, Level.Low, Level.Middle }
    levels.sort()
    print(levels)
}
```

```text
Image starts with 2c
no block starts with 00
11
[Low, Middle, High]
```

`Middle` is one more than `Low`. A byte read from a file may be no variant at all, so `fromValue` gives a
`Block?`. `IComparable` orders the variants by their numbers.

## What the compiler refuses

### A variant that carries data

```sg error
enum Reply {
    Found(string name)
    Missing
}

void main() {
}
```

```text
error: an enum is a list of names, and `Found` carries data
  a type whose variants carry data is a union
  --> example.sg:2:5
 2 |     Found(string name)
   |     ^^^^^
  hint: `union Reply {`
```

A type whose variants carry values is a union: `union Reply { ... }`.

### A number from an enum without numbers

```sg error
enum Light {
    Red
    Green
}

void main() {
    print((int)Light.Green)
}
```

```text
error: a `Light` value cannot be converted to `int`
  the variants of `Light` have no numbers; an enum has them when it names their integer type: `enum Light : int`
  --> example.sg:7:11
 7 |     print((int)Light.Green)
   |           ^^^^^^^^^^^^^^^^
```

The order of the lines is not a number. With `enum Light : int`, each variant has a number that stays the same
when the lines are moved, so what a file or a protocol stored keeps its meaning.
