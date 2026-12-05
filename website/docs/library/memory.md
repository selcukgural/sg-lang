---
title: Memory and C
description: Memory for raw memory, the address of the items of a list for C, CString and string.fromCString for text, and C for errno and the last error of the system.
sidebar_position: 13
---

# Memory and C

`Memory` makes room in raw memory, reads and writes it, and gives it back. `pointer()` gives C the address
of the items of a list, an array or a slice for the time of a call, `CString` is a text as C reads it, and `C`
holds the error a call of C left behind. They are built into the language. What the checker cannot follow is
written inside `unsafe`, which [Unsafe code](../learn/book/12-unsafe.md) explains, with the `raw T` pointer and
`extern` blocks that declare the functions of C.

A `raw T` points at plain data: numbers, `bool`, `char`, raw pointers, and arrays and structs of them, laid out
as C lays them out. The interpreter checks every item reached through one against the block it came from, and
panics outside it, after `Memory.free` and through `null`; compiled code checks none of that, and a `raw T` is a
`T*`.

## `Memory`

| Signature | What it does |
|---|---|
| `raw T Memory.allocate<T>(nint count)` | Room for `count` items, all zero, as C's `calloc` gives it |
| `raw T Memory.reallocate(raw T p, nint oldCount, nint newCount)` | Makes the block of `p`, which holds `oldCount` items, hold `newCount`: the first items kept, the new ones zero; gives where it is now (`unsafe`) |
| `void Memory.free(raw T p)` | Gives the block back, or memory C gave with `malloc` (`unsafe`) |
| `void Memory.copy(raw T source, raw T target, nint count)` | Copies `count` items, also when the two overlap (`unsafe`) |
| `read T[] Memory.view(raw T p, nint count)` | The `count` items at `p` as a slice, looked at where they lie (`unsafe`) |
| `ref T[] Memory.viewRef(raw T p, nint count)` | The same, written to: a buffer C wants filled (`unsafe`) |
| `T Memory.readUnaligned(raw T p)` | The item at `p`, at an address that need not be aligned for its type (`unsafe`) |
| `void Memory.writeUnaligned(raw T p, T value)` | Writes the item there the same way (`unsafe`) |
| `T Memory.readVolatile(T place)` | A place in raw memory read once, where it is written: a register of a device (`unsafe`) |
| `void Memory.writeVolatile(T place, T value)` | The place written once, where it is written (`unsafe`) |
| `raw void Memory.addressOf(ref T place)` | The address of a variable or a field, for the `void*` that C hands back to a callback (`unsafe`) |
| `nint Memory.sizeOf<T>()`, `nint Memory.alignOf<T>()` | The size and the alignment C has for a type of plain data |
| `nint Memory.offsetOf<T>(field)` | The byte a field of a struct or a union starts at; `header.length` goes through a field |
| `void Memory.zeroSecurely(ref T[] items)` | Writes zeros over a list, an array or a slice of plain data in a way the C compiler keeps, though nothing reads them again; for a key or a password, with no `unsafe` |

`p[i]` reads and writes an item (`p[i] = v`, `p[i].x += 1`), `p + n` and `p - n` move by items, and `(raw byte)p`
reads the same memory as another type, each inside `unsafe`. `p == null`, `p < q`, `p - q` (the count of items
between them) and `(nuint)p` need none. A `raw void` points at memory of no known type, so `reallocate`,
`copy`, `view` and the unaligned calls need a cast to say what lies there. A window of `view` borrows the
variable or the field that holds its pointer, so it does not outlive it; a count below 0, and `null` with
items, are panics. `reallocate` of `null` and 0 items makes a block, so a buffer can start as `null`. A volatile
access orders nothing between tasks; an `atomic T` does that. A raw pointer does not go to another task.

```sg
struct Point : ICopyable {
    int x
    int y
}

void main() {
    var points = Memory.allocate<Point>(2)
    unsafe {
        points[0].x = 3
        points[1].y = 4
        points = Memory.reallocate(points, 2, 3)
        points[2] = Point { x = 5, y = 6 }
    }
    var sum = 0
    for point in unsafe Memory.view(points, 3) {
        sum += point.x + point.y
    }
    print(sum)
    print($"{Memory.sizeOf<Point>()} {Memory.alignOf<Point>()} {Memory.offsetOf<Point>(y)}")
    unsafe Memory.free(points)
    var key = byte[4](7)
    Memory.zeroSecurely(ref key)
    print(key)
}
```

It prints:

```text
18
8 4 4
[0, 0, 0, 0]
```

## `pointer()` of `List<T>`, `T[N]` and `T[]`

| Signature | What it does |
|---|---|
| `raw T pointer(read this)` | The address of the items, for a function of C, as long as the call lasts |

`buffer.pointer()` is written only as an argument of a function of C, and only on items of plain data kept in
a variable: C is given the address for the time of the call, and a pointer kept after it could point at items
that have moved as the list grew. Memory that C keeps is made with `Memory.allocate<T>(count)`.

## `CString`

| Signature | What it does |
|---|---|
| `Result<CString, TextError> CString.from(read string text)` | The text with a zero byte after it, as C reads it; a zero byte inside is an error |
| `Result<string, TextError> string.fromCString(raw byte p)` | A copy of the text C ended with a zero byte, if it is UTF-8 (`unsafe`); a `read CString` is copied the same way, with no `unsafe` |

A function of C takes a text as `read CString`, its `const char*`, and gives one as `raw byte`. A `CString` is
made once and lent to as many calls as need it.

## `C`

| Signature | What it does |
|---|---|
| `int C.errno()` | What the last call of C left in `errno`, read right after it |
| `void C.setErrno(int code)` | What the next call of C finds in `errno` |
| `int C.lastError()` | The last error of the system: `errno` on Linux and macOS, `GetLastError()` on Windows |
| `void C.setLastError(int code)` | Sets it the same way |

None of them touches memory, so none is written inside `unsafe`. `IoError.fromErrno(code)` makes an
[`IoError`](./files.md#ioerror) of an `errno`, and `IoError.fromCode(code)` of the last error of the system.
C's `long` and `unsigned long` are `CLong` and `CULong`, 64 bits on Linux and macOS and 32 on Windows (see
[Numbers](./numbers.md)).

```sg
extern {
    nuint strlen(read CString text)
    raw byte strchr(read CString text, int c)
    CLong strtol(read CString text, raw raw byte end, int base)
    raw void memset(raw byte target, int value, nuint count)
}

Result<void, TextError> main() {
    var text = try CString.from("hello")
    print(unsafe strlen(read text))
    var rest = unsafe strchr(read text, 108)
    print(try unsafe string.fromCString(rest))
    var buffer = byte[4](0)
    _ = unsafe memset(buffer.pointer(), 65, 4)
    print(string.fromUtf8(read buffer) ?? "not text")
    C.setErrno(0)
    var big = try CString.from("99999999999999999999")
    var n = unsafe strtol(read big, null, 10)
    print($"{n == CLong.MaxValue} {C.errno() == 34}")
    print(CString.from("a\0b") is Error(_))
    return Ok()
}
```

It prints:

```text
5
llo
AAAA
true true
true
```

`strchr` gives a pointer into the text, which `string.fromCString` copies from there to the zero byte. A
number too large for a `CLong` makes `strtol` give the largest one and leave `ERANGE` (34) in `errno`.
