---
name: raw
kind: keyword
summary: An address of C, which owns nothing, may be null, and is not checked by the compiler.
see: unsafe, extern, export, T*, read, null
learn: ../docs/learn/book/12-unsafe.md#raw-memory
---

## Forms

| Form | What it is |
|---|---|
| `raw T` | the address of a `T`, C's `T*`: it owns nothing and may be `null` |
| `raw void` | the address of memory of no known type, C's `void*` |
| `raw raw byte` | the address of an address, C's `char**` |
| `Memory.allocate<T>(n)` | room for `n` items, all zero, as a `raw T` |
| `unsafe Memory.reallocate(p, old, new)` | the block of `p`, which holds `old` items, made to hold `new`, as a new `raw T` |
| `unsafe p[i]`, `unsafe (p + n)` | an item, and the address `n` items further |
| `unsafe f(ref p[i])`, `var node = unsafe ref p[i]` | a place in the memory lent, to a call or to a variable |
| `unsafe p[i].grow(4)` | a method called on an item, which it is lent |
| `unsafe (raw U)p` | the same address, read as another type |
| `(nuint)p`, `unsafe (raw T)n` | the address as a number, and a number as an address |
| `ref raw T` | in a function of C, a variable C writes an address into: C's `T**` |
| `unsafe Memory.view(p, n)` | the `n` items at `p` lent as a `read T[]`, with the checks of a slice |
| `unsafe Memory.viewRef(p, n)` | the same as a `ref T[]`, to change them |
| `Memory.sizeOf<T>()`, `Memory.offsetOf<T>(field)` | the bytes a `T` takes, and the byte a field of it starts at, as C has them |

## What it means

A `raw T` is an address, as C has it: compiled, it is a `T*` of C and costs what C costs. It owns nothing.
Nothing frees what it points at when it ends, nothing stops two copies of it, and nothing stops a use after the
memory is gone. Memory from `Memory.allocate` is given back with `Memory.free`; memory C gave is given back
the way C says, and `Memory.free` also takes what C's `malloc` gave.

`Memory.reallocate(p, oldCount, newCount)` makes a block hold another count of items, as C's `realloc` does:
the first items are kept, the new ones are zero, and it gives a new pointer, which may be the same address or
another. The old pointer and every pointer made from it reach nothing after it. It is told how many items the
block holds, so that it can zero the new ones and move a type aligned beyond 16 bytes, which `realloc` does
not keep aligned. `null` holds no items, so `Memory.reallocate(null, 0, n)` is `Memory.allocate`, and a count
of 0 leaves a block of no items, still given back with `Memory.free`. It also takes memory C gave with
`malloc`.

It differs from the other ways to reach a value. A `T*` owns its value, is freed where its owner ends, is
moved and not copied, and is never `null` unless it is a `T*?`. A borrow, `read T` or `ref T`, is followed by
the checker and does not outlive what it borrows. A `raw T` is copied freely, kept in a field, given back from
a function and compared with `null`; it is already nullable, so `raw T?` is not written.

A raw pointer points at plain data only: numbers, `bool`, `char`, raw pointers, and arrays and structs of them,
laid out as C lays them out. `Memory.sizeOf<T>()` gives the bytes a `T` takes, and `Memory.offsetOf<T>(field)`
the byte a field starts at (`header.length` goes through a field), for code that reads a struct out of bytes. A `string` or a `List` owns memory of its own, so it never lies in raw memory.

Making room, keeping a pointer, copying it, comparing two (`p == null`, `p < q`) and counting the items
between them (`q - p`) need no `unsafe`. What touches the memory does: an item, `p + n`, a cast, `Memory.free`,
`Memory.reallocate`, `Memory.view`. The page of [`unsafe`](unsafe.md) lists them all. A raw pointer has no fields of its own
(`p[0].x`, not `p.x`), no `+=`, and is not printed, since an address differs from one run to the next.

Reading an item copies it out. To change an item where it lies, or hand it to a function that takes `read T`
or `ref T`, it is lent: `unsafe f(ref p[i])`, `unsafe f(read p[i].values[2])`, `unsafe p[i].grow(4)`, or `var
node = unsafe ref p[i]`, used with no `unsafe` after that line. The borrow borrows the variable that holds the
pointer, so it lives no longer than that variable, and the variable is not given another address while it is
used; several items of one pointer may be lent at once. That the memory is not given back while the borrow is
used is the program's promise. The pointer is a variable or a field, a field of a `packed` item and a bit field
are not lent, and a function gives a borrow back only through a `read raw T` parameter, whose pointer the caller
keeps.

`raw T` is how functions of C are declared: a parameter or a result of an `extern` function, `ref raw T` where
C writes an address back, and `raw sqlite3` for a type that C keeps to itself, declared as `struct sqlite3`
with no body in the `extern` block.

The interpreter checks each item against its block, and stops the program outside it, after `Memory.free`,
through a pointer from before `Memory.reallocate`, and through `null`; it also checks the old count
`Memory.reallocate` is told. Compiled code checks none of this. `Memory.view` and `Memory.viewRef` are the way back to
checked code: they lend the items as a slice, which the usual checks of an index guard in every build.

## Examples

### Room for numbers

```sg
void main() {
    raw int nothing = null
    var temperatures = Memory.allocate<int>(3)
    print(nothing == null)
    print(temperatures == null)
    unsafe {
        temperatures[0] = 18
        temperatures[1] = 21
        temperatures[2] = temperatures[0] + temperatures[1]
    }
    var copy = temperatures
    print(unsafe copy[2])
    unsafe Memory.free(temperatures)
}
```

```text
true
false
39
```

`copy` is a second address of the same block, not a second block, so it reads what `temperatures` wrote. The
block is freed once, by hand.

### What C gives back

```sg
extern {
    raw byte strchr(read CString text, int c)
    CLong strtol(read CString text, ref raw byte end, int base)
}

void main() {
    var name = CString.from("report.final.gif") ?? panic("a zero byte inside")
    var dot = unsafe strchr(read name, (int)'.')
    if dot != null {
        print(unsafe string.fromCString(dot) ?? "not UTF-8")
    }
    var none = unsafe strchr(read name, (int)'x')
    print(none == null)

    var line = CString.from("42 apples") ?? panic("a zero byte inside")
    raw byte rest = null
    var count = unsafe strtol(read line, ref rest, 10)
    print(count)
    print(unsafe string.fromCString(rest) ?? "not UTF-8")
}
```

```text
.final.gif
true
42
 apples
```

`strchr` gives an address inside the text, or `null` when the character is not there. `strtol` writes the
address where the number ended into `rest`, which it is lent as `ref raw byte`: C's `char**`.

### Memory of no known type

```sg
extern {
    raw void malloc(nuint size)
    raw void memset(raw void target, int value, nuint count)
}

void main() {
    var size = (nuint)(4 * Memory.sizeOf<uint>())
    var block = unsafe malloc(size)
    if block == null {
        panic("out of memory")
    }
    _ = unsafe memset(block, 0xff, size)
    var words = unsafe (raw uint)block
    var bytes = unsafe (raw byte)block
    print(unsafe words[3])
    print(unsafe bytes[0])
    unsafe Memory.free(words)
}
```

```text
4294967295
255
```

A `raw void` has no items; a cast says what lies there. `words` and `bytes` are the same address read as two
types, and `Memory.free` gives back what `malloc` gave.

### A checked slice over raw memory

```sg
void main() {
    var latencies = Memory.allocate<int>(5)
    var view = unsafe Memory.viewRef(latencies, 5)
    view[0] = 120
    view[1] = 45
    view[2] = 300
    view[3] = 45
    view[4] = 90
    view.sort()
    print(view)
    print(view.length())
    unsafe Memory.free(latencies)
}
```

```text
[45, 45, 90, 120, 300]
5
```

After the one `unsafe` that makes it, `view` is a `ref int[]` like any other: each index is checked against its
length, in compiled code too, and the methods of a slice work on it.

### A struct that holds one

```sg
struct Canvas : IDisposable {
    raw byte cells
    nint width
    nint height

    Canvas create(nint width, nint height) {
        var cells = Memory.allocate<byte>(width * height)
        var all = unsafe Memory.viewRef(cells, width * height)
        for i in 0..all.length() {
            all[i] = (byte)'.'
        }
        return Canvas { cells = cells, width = width, height = height }
    }

    void plot(ref this, nint x, nint y) {
        if x < 0 || x >= this.width || y < 0 || y >= this.height {
            return
        }
        unsafe {
            this.cells[y * this.width + x] = (byte)'#'
        }
    }

    void show(read this) {
        var all = unsafe Memory.view(this.cells, this.width * this.height)
        for y in 0..this.height {
            var row = all[y * this.width..(y + 1) * this.width]
            print(string.fromUtf8(row) ?? "not UTF-8")
        }
    }

    void dispose(ref this) {
        unsafe Memory.free(this.cells)
    }
}

void main() {
    var canvas = Canvas(6, 3)
    for i in 0..6 {
        canvas.plot(i, i / 2)
    }
    canvas.plot(9, 9)
    canvas.show()
}
```

```text
##....
..##..
....##
```

The struct owns the block: `dispose` frees it once, when `canvas` ends, and `plot` checks a point before the
one write that is not checked. `show` reads through a view, so a row is a plain slice of bytes. `main` sees no
pointer.

### Items lent where they lie

```sg
struct Node : ICopyable {
    int count
    int[3] marks

    void grow(ref this, int by) {
        this.count += by
        this.marks[0] = this.count
    }
}

void bump(ref int n) {
    n += 1
}

void exchange(ref Node a, ref Node b) {
    var kept = a
    a = b
    b = kept
}

void main() {
    var nodes = Memory.allocate<Node>(3)
    unsafe {
        bump(ref nodes[0].count)
        nodes[1].grow(10)
        exchange(ref nodes[0], ref nodes[2])
    }
    var middle = unsafe ref nodes[1]
    middle.marks[2] = 7
    middle.count *= 2
    for i in 0..3 {
        var node = unsafe nodes[i]
        print($"{node.count} {node.marks}")
    }
    unsafe Memory.free(nodes)
}
```

```text
0 [0, 0, 0]
20 [10, 0, 7]
1 [0, 0, 0]
```

`bump` changes a field of the first node where it lies, and `grow` the second node, which it is lent as `ref
this`. `exchange` is lent two items of one pointer at once, and swaps them. `middle` is a borrow of the second
node, used with no `unsafe`; the loop reads copies.

### A buffer that grows

```sg
struct Numbers : IDisposable {
    raw int items
    nint count
    nint capacity

    Numbers create() {
        return Numbers { items = null, count = 0, capacity = 0 }
    }

    void add(ref this, int value) {
        if this.count == this.capacity {
            var larger = this.capacity == 0 ? 4 : this.capacity * 2
            this.items = unsafe Memory.reallocate(this.items, this.capacity, larger)
            this.capacity = larger
        }
        unsafe {
            this.items[this.count] = value
        }
        this.count += 1
    }

    void dispose(ref this) {
        unsafe Memory.free(this.items)
    }
}

void main() {
    var numbers = Numbers()
    for i in 0..10 {
        numbers.add((int)i * i)
    }
    var all = unsafe Memory.view(numbers.items, numbers.count)
    print($"{numbers.count} of {numbers.capacity}: {all[9]}, then {unsafe numbers.items[numbers.count]}")
}
```

```text
10 of 16: 81, then 0
```

The first `add` grows `null` to four items, and each full buffer doubles: 4, 8, 16. What was written is kept, and
the six items past the last one are zero, as `Memory.reallocate` leaves the new ones. The field takes the new
pointer at once, since the old one reaches nothing after the call.

## What stops the program

### A pointer from before `Memory.reallocate`

```sg panic
void main() {
    var numbers = Memory.allocate<int>(4)
    raw int kept = numbers
    numbers = unsafe Memory.reallocate(numbers, 4, 2)
    print(unsafe kept[0])
}
```

```text
panic: raw memory is read through a pointer from before `Memory.reallocate`, which gave a new one for what the block held
  the pointer `Memory.reallocate` gave reaches the items; a pointer from before reaches nothing, also when the block stayed where it was
  --> example.sg:5:11
 5 |     print(unsafe kept[0])
   |           ^^^^^^^^^^^^^^
```

The block may well have stayed where it was when it shrank, and `kept` still holds that address: the
interpreter stops it all the same, since only the pointer `Memory.reallocate` gave may reach the items. Compiled
code does not check it, so the read finds whatever lies there.

### Freed twice

```sg panic
void main() {
    var scores = Memory.allocate<int>(3)
    var other = scores
    unsafe Memory.free(scores)
    unsafe Memory.free(other)
}
```

```text
panic: `Memory.free` is given memory that was given back already
  --> example.sg:5:5
 5 |     unsafe Memory.free(other)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^
```

Copying a pointer copies the address, and nothing keeps track of which copy frees it. The interpreter stops
here; a compiled build frees the block twice, as C would.

### An index outside a view

```sg panic
void main() {
    var readings = Memory.allocate<int>(3)
    var view = unsafe Memory.viewRef(readings, 3)
    view[3] = 1
    unsafe Memory.free(readings)
}
```

```text
panic: index 3 is out of range: the length is 3
  --> example.sg:4:5
 4 |     view[3] = 1
   |     ^^^^^^^
```

Through a view the index is checked in every build, compiled ones too. `unsafe readings[3]` would be checked
only by the interpreter.

## What the compiler refuses

### A pointer to what owns memory

```sg error
void main() {
    var names = Memory.allocate<string>(3)
    unsafe Memory.free(names)
}
```

```text
error: a raw pointer points at plain data, and `string` is not
  plain data is numbers, `bool`, `char`, raw pointers, and arrays and structs of them: what owns nothing and can be copied byte by byte
  --> example.sg:2:33
 2 |     var names = Memory.allocate<string>(3)
   |                                 ^^^^^^
```

### A `?` on a raw pointer

```sg error
void main() {
    raw int? missing = null
    print(missing is null)
}
```

```text
error: a raw pointer can be `null` already, so it is not written with `?`
  --> example.sg:2:5
 2 |     raw int? missing = null
   |     ^^^^^^^^
  hint: write `raw int`, and compare it with `null` using `==` or `!=`
```

### A place lent from a pointer with no name

```sg error
void bump(ref int n) {
    n += 1
}

void main() {
    var numbers = Memory.allocate<int>(2)
    unsafe {
        bump(ref (numbers + 1)[0])
        Memory.free(numbers)
    }
}
```

```text
error: a place in raw memory is lent from a pointer held by a variable or a field, which the borrow borrows
  the borrow does not outlive the variable that holds its pointer
  --> example.sg:8:18
 8 |         bump(ref (numbers + 1)[0])
   |                  ^^^^^^^^^^^^^
  hint: `var at = numbers + 1` first, then lend `at[...]`
```

`bump(ref numbers[1])` lends the same item.

### A borrow that outlives its pointer

```sg error
ref int first(raw int p) {
    return unsafe ref p[0]
}

void main() {
    var numbers = Memory.allocate<int>(1)
    var slot = first(numbers)
    slot = 3
    unsafe Memory.free(numbers)
}
```

```text
error: this returns a borrow of `p`, and `p` is gone when the function returns
  --> example.sg:2:12
 2 |     return unsafe ref p[0]
   |            ^^^^^^^^^^^^^^^
  hint: take `p` as `read`, so that the caller keeps it
```

With `ref int first(read raw int p)`, called as `first(read numbers)`, the borrow lives as long as `numbers`.

### An item of `raw void`

```sg error
extern {
    raw void malloc(nuint size)
}

void main() {
    var block = unsafe malloc(16)
    var first = unsafe block[0]
    print(first)
    unsafe Memory.free(block)
}
```

```text
error: a `raw void` points at memory of no known type, so it has no items
  --> example.sg:7:24
 7 |     var first = unsafe block[0]
   |                        ^^^^^^^^
  hint: say what lies there with a cast: `unsafe ((raw byte)block)[0]`
```
