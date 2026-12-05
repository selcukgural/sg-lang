---
title: What every type has
description: The methods the language gives a struct, a union, an enum, a T?, a bool, a shared T and any value, the variants of Result, and the functions of the language.
sidebar_position: 15
---

# What every type has

Some methods are not written by anyone: the language makes them for a struct, a union or an enum that asks for them, or
has them on every value of a kind. And a few functions belong to no type at all. They are here, each once.

## `struct`

What the language makes for a struct of yours, by what the struct says it is (`struct Label : IClonable,
IEquatable { ... }`):

| Signature | What it does |
|---|---|
| `T clone(read this)` | For an `IClonable` struct: a copy that owns its own memory, each field cloned, unless the struct writes its own `clone` |
| `bool equals(read this, read T other)` | For an `IEquatable` struct: field by field, what `==` is short for, unless the struct writes its own `equals` |
| `T T.fromBytes(read byte[] bytes)` | For a struct that every pattern of bits is a value of (numbers, arrays of them, such structs): the value those bytes are, with no `unsafe`; bytes of another length are a panic |

`compare` is not made for a struct: an `IComparable` struct writes its own `int compare(read this, read T
other)`, negative when this comes first.

```sg
struct Label : IClonable, IEquatable, IFormattable {
    string text
    int size
}

struct Pair : ICopyable, IFormattable {
    ushort first
    ushort second
}

void main() {
    var title = Label { text = "Ownership".clone(), size = 24 }
    var copy = title.clone()
    print($"{copy} {copy.equals(read title)} {copy == title}")
    var bytes = byte[4] { 1, 0, 2, 0 }
    print(Pair.fromBytes(read bytes))
}
```

It prints:

```text
Label { text = "Ownership", size = 24 } true true
Pair { first = 1, second = 2 }
```

## `union` and `enum`

| Signature | What it does |
|---|---|
| `T clone(read this)` | For an `IClonable` union: a copy that owns what its variant holds |
| `bool equals(read this, read T other)` | For an `IEquatable` union or enum: the same variant holding equal values, what `==` is short for |
| `int compare(read this, read T other)` | For an enum with numbers (`enum Level : int, IComparable`): by the numbers, with nothing to write |
| `T? T.fromValue(N value)` | For an enum with numbers: the variant that has the number, or `null`. For a `flags enum`: the set whose bits the number is, or `null` when a bit of it is no flag |
| `bool has(this, T flags)` | For a `flags enum`: whether the set has every flag of `flags` |
| `bool isEmpty(this)` | For a `flags enum`: whether the set has no flag |
| `T T.none()` | For a `flags enum`: the set with no flag |

```sg
enum Level : int, ICopyable, IComparable, IFormattable {
    Low = 1
    High = 5
}

flags enum Access : byte {
    Read
    Write
}

void main() {
    print(Level.fromValue(5) ?? Level.Low)
    print(Level.fromValue(2) is null)
    print(Level.Low.compare(read Level.High) < 0)
    var access = Access.fromValue(3) ?? Access.none()
    print($"{access}: {access.has(Access.Write)} {access.isEmpty()} {Access.fromValue(4) is null}")
}
```

It prints:

```text
High
true
true
Read | Write: true false true
```

## `T?`

| Signature | What it does |
|---|---|
| `T? take(ref this)` | Gives the value and leaves `null` in its place, of a variable or a field |

## Any value

| Signature | What it does |
|---|---|
| `T replace(ref this, T value)` | Puts `value` in the place, of a variable or a field, and gives the old one |

## A value of a type parameter

What a generic function calls by name on a value of one of its type parameters, each when the `where` of the
parameter asks for its interface. A copy of the function calls what its type has: a fractional number is
compared in its total order, a distinct type as its base, and a type with `==` and no `equals` of its own (a
`T?`, a tuple, a collection) with `==`. A value of a type parameter asked for an interface of the program has
the methods that interface declares as well: the reference page of `interface` has them.

| Signature | What it does |
|---|---|
| `T clone(read this)` | With `IClonable` or `ICopyable`: a copy of the whole value, made as the copy of a field of its type is |
| `bool equals(read this, read T other)` | With `IEquatable`: what `==` is short for |
| `int compare(read this, read T other)` | With `IComparable`: what `<` is short for, negative when this one comes first, 0 when they are equal |

## `bool`

What the methods of `bool` are short for, as on the other values of the language.

| Signature | What it does |
|---|---|
| `string toString(read this)` | `true` or `false`, as a new `string` |
| `bool equals(read this, bool other)` | What `==` is short for |

## `shared T`

A method of what a `shared T` points to is called through it as it is: `counter.fetchAdd(1)` of a `shared
atomic int` is the `atomic`'s. One more owner is written `share x`.

| Signature | What it does |
|---|---|
| `ref T makeUnique(ref this)` | For an `IClonable` value that is only read: the value itself when this is its only owner and nothing looks at it, otherwise a copy this owns alone from then on |

## `Result<T, E>`

A value or an error, as a function that can fail gives it.

| Variant | When |
|---|---|
| `Ok(T value)` | The value; `Ok()` alone in a `Result<void, E>` |
| `Error(E cause)` | What went wrong |

## Functions of the language

| Signature | What it does |
|---|---|
| `void print(x)` | Writes whatever a `$"..."` takes to the standard output, with a line end |
| `void printError(x)` | The same to the standard error |
| `void assert(bool condition)` | Stops the program, or fails the test, when the condition is false, with the condition as its message |
| `never panic(read string message)` | Stops the program with the message, for a case the code says cannot happen |
| `never exit(byte code)` | Ends the program with the code, 0 for success; a writer of the function still open there is a compile error |
| `bool same(shared T a, shared T b)` | Whether two owners point to one value; `==` compares what they hold |
| `void swap(ref T a, ref T b)` | Exchanges the values of two places of one type, with nothing copied |
