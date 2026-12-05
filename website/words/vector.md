---
name: vector
kind: keyword
summary: vector byte[16] holds the items of an array of numbers as one vector of C, aligned to its size, for the instructions of SIMD in a library of C.
see: array, extern, align, alias, packed
learn: ../docs/learn/book/11-c.md#vectors-for-the-instructions-of-simd
---

## Forms

| Form | What it is |
|---|---|
| `vector byte[16] v` | sixteen bytes as one vector of C |
| `vector float[4]`, `vector double[8]`, `vector int[2]` | 16, 64 and 8 bytes of other numbers |
| `vector byte[BlockSize]` | the count an integer `const` holds |
| `(vector byte[16])items` | the vector made from a `byte[16]` |
| `(byte[16])v` | the items of the vector, as an array |
| `alias Block = vector byte[16]`, `(Block)items`, `Block[4]` | a name for it, a cast with the name, an array of vectors |
| `vector byte[16] both(vector byte[16] a, vector byte[16] b)` in `extern` | a function of C that takes and gives vectors by value |

## What it means

`vector T[N]` holds the same N numbers as `T[N]`, as one vector of C: C keeps it in a register of SIMD, the
registers that the instructions working on several numbers at once read, and gives it to a function and back in
one. The items are integers of a size of their own (`byte` to `ulong`, `nint`, `nuint`), `float` or `double`,
or a distinct type of one of them (`vector Cents[4]`, cast to and from `Cents[4]`), and the vector is 8, 16, 32 or 64 bytes in all: one register, or two or four. It lies at a multiple of its size
wherever it is kept, on the heap too, and a struct that holds one is aligned so.

It has no operations of its own. It is made from its array by a cast and turned back into one by another; it is
copied as a value, kept in a field, a `List`, an array, a `T?` or a `shared` value, and given to functions and
returned. What is done with the numbers, an addition of sixteen bytes at once or a lookup in a table, is written
in a library of C with the instructions of the processor (`<arm_neon.h>`, `<immintrin.h>`), which SG calls with
the vector by value. A loop of SG that calls such a function for each block runs as fast as the same loop in C.

A function of a C file writes a vector with the same items and count: on Arm with the machine's type
(`uint8x16_t`, `float32x4_t`), or anywhere with a `vector_size` type of its own; C takes one for the other.
`__m128i` of x86 holds `long long` items, so it is a `vector long[2]`, or the file casts inside. `read`, `ref` and
`raw` of a vector reach a C file as an address of its own type. A library built from SG declares in its header the
vectors its `export` functions take (`sg_V4_float`).

On x86 a program is built for the first level of x86-64, with SSE2, so that it runs on every such processor. A
C file whose functions use SSSE3, SSE4 or AVX is built with a flag of C that names the level, `sg build main.sg --
-march=x86-64-v2` (or `-mssse3`), or marks those functions with `__attribute__((target("ssse3")))` and picks one
when it starts. Every Arm processor of 64 bits has NEON. Without AVX a vector of 32 or 64 bytes goes to a
function through memory, where code built with `-mavx` passes it in a register: a library of C built apart that
takes one by value is built with the same flags as the program.

A machine without SIMD runs a vector too: the C compiler makes plain code of it, and one of 32 or 64 bytes is then
costly. Code built for a kernel often takes the registers of SIMD away, and `sg build` refuses a program that holds
a vector with those flags of C.

`vector` is a word only right before the name of a type: a variable or a function may still be named `vector`.

## Examples

### Made from an array and turned back

```sg
void main() {
    var items = byte[16] { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 }
    vector byte[16] v = (vector byte[16])items
    var copy = v
    var back = (byte[16])copy
    print($"{back[0]} {back[15]}")
    print($"{Memory.sizeOf<vector byte[16]>()} {Memory.alignOf<vector byte[16]>()}")
    print($"{Memory.sizeOf<vector double[8]>()} {Memory.alignOf<vector double[8]>()}")
}
```

```text
1 16
16 16
64 64
```

The vector holds the sixteen bytes; the copy is a value of its own, and the cast back gives them as an array. A
vector of eight `double` is 64 bytes, at a multiple of 64.

### In a struct and a list, with a name

```sg
alias Quad = vector float[4]

struct Particle : ICopyable {
    byte kind
    Quad place
}

Quad moved(Quad place, float by) {
    var items = (float[4])place
    for i in 0..4 {
        items[i] += by
    }
    return (Quad)items
}

void main() {
    var swarm = List<Particle>()
    for k in 0..3 {
        swarm.add(Particle { kind = (byte)k, place = (Quad)float[4]((float)k) })
    }
    swarm[2].place = moved(swarm[2].place, 0.5)
    print((float[4])swarm[2].place)
    print($"{Memory.sizeOf<Particle>()} {Memory.alignOf<Particle>()}")
}
```

```text
[2.5, 2.5, 2.5, 2.5]
32 16
```

`Particle` starts its vector at byte 16, after fifteen empty bytes, and takes its alignment. The function of SG
works on the array and gives a vector back; a library of C would do the same with one instruction.

### Given to C by value

```c title="lanes/both.c"
#include <stdint.h>
#if defined(__aarch64__) || defined(_M_ARM64)
#include <arm_neon.h>
typedef uint8x16_t bytes16;
#else
typedef uint8_t bytes16 __attribute__((vector_size(16)));
#endif

bytes16 both(bytes16 a, bytes16 b) {
    return a & b;
}

int total(const bytes16* v) {
    int sum = 0;
    for (int i = 0; i < 16; i++) sum += (*v)[i];
    return sum;
}
```

```sg file title="lanes/main.sg"
extern "./both.c" {
    vector byte[16] both(vector byte[16] a, vector byte[16] b)
    int total(read vector byte[16] v)
}

void main() {
    var a = (vector byte[16])byte[16](0xf0)
    var b = (vector byte[16])byte[16](0x3c)
    var c = unsafe both(a, b)
    print(((byte[16])c)[0])
    print(unsafe total(read c))
}
```

```text
$ cd lanes
$ sg main.sg
48
768
$ sg build main.sg -o lanes
$ ./lanes
48
768
```

C takes the vectors in registers of SIMD and gives one back; lent with `read`, the file reads it through a
`const` pointer to its own type. The interpreter and the built program print the same.

## What the compiler refuses

### Items that are not numbers

```sg error
void main() {
    var v = (vector bool[16])bool[16]
    _ = v
}
```

```text
error: a `vector` holds numbers, and `bool` is not one
```

### A size no register has

```sg error
void main() {
    var v = (vector byte[12])byte[12]
    _ = v
}
```

```text
error: a `vector` is 8, 16, 32 or 64 bytes, and `vector byte[12]` is 12
```

The hint names `vector byte[16]`, the next size up.

### More than one count

```sg error
void main() {
    vector byte[16][4] rows = (vector byte[16][4])byte[16][4]
    _ = rows
}
```

```text
error: a `vector` is one count of numbers: whether more counts make an array of vectors or a vector of arrays would not show
```

An array of vectors is written with an alias, `alias Block = vector byte[16]`, then `Block[4]`.

### An operation

```sg error
void main() {
    var a = (vector int[4])int[4](1)
    var b = a + a
    _ = b
}
```

```text
error: operator `+` is not defined for `vector int[4]` and `vector int[4]`
```

An index, `==`, a method, a `for` and `print` are refused the same way, each with the cast to the array as a
hint: `((int[4])a)`.

### A cast from another array

```sg error
void main() {
    var v = (vector byte[16])int[4](1)
    _ = v
}
```

```text
error: a cast to `vector byte[16]` is made from a `byte[16]`, and this is an `int[4]`
```

A vector of other items is made from its own array: the bytes are the same numbers of C either way.

### In a packed struct

```sg error
packed struct Header {
    byte kind
    vector float[4] lanes
}

void main() {
}
```

```text
error: a `packed` struct holds no `vector float[4]`, which is aligned to its size, as every `vector`
```
