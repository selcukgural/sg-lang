# Arrays of arrays against Zig and C

A product of matrices and a stencil of five points, each written in SG three ways and once in Zig and once in C,
at three sizes. The question is what an array of arrays, `double[N][N]`, costs against the same block in Zig and
in C, and against the two ways SG had before it: a list of rows, and one flat list read at `i * N + j`.

## The programs

`interpreter/bench/matrix.py` writes, builds and runs every program:

| Version | What it is | Built with |
|---|---|---|
| SG `double[N][N]` | an array of arrays on the stack of `main` | `sg build --release` (`-O2`) |
| SG `List<List<double>>` | N lists of N items | `sg build --release` |
| SG flat `List<double>` | one list of N * N items, read at `i * N + j` | `sg build --release` |
| Zig `[N][N]f64` | global arrays | `zig build-exe -O ReleaseFast`, Zig 0.17.1 |
| C `double[N][N]` | `static` arrays | `cc -std=c11 -O2 -ffp-contract=off`, Apple clang 21 |

The product multiplies two N by N matrices in the order i, k, j, the row of the result added to in the inner loop,
and sums every item of the result after each round, so that no compiler can leave work out. The stencil sets each
inner point to a quarter of its four neighbours, from one grid into the other and back. Every version does the
same work in the same order, and the script stops if two of them print a different sum. SG keeps every check it
has: [the checks left](method.md#the-checks-left) lists none in these loops, which the C compiler could prove.

## Results

Apple M3 Max, macOS 27, best of five runs, 29 November 2026:

| Case | N | SG `double[N][N]` | SG `List<List<double>>` | SG flat `List<double>` | Zig `[N][N]f64` | C `double[N][N]` |
|---|---|---|---|---|---|---|
| product | 64 | 84 ms | 445 ms | 80 ms | 238 ms | 93 ms |
| product | 256 | 135 ms | 385 ms | 96 ms | 207 ms | 99 ms |
| product | 512 | 136 ms | 375 ms | 95 ms | 195 ms | 95 ms |
| stencil | 64 | 186 ms | 274 ms | 49 ms | 92 ms | 45 ms |
| stencil | 256 | 52 ms | 233 ms | 50 ms | 81 ms | 49 ms |
| stencil | 512 | 53 ms | 250 ms | 54 ms | 86 ms | 53 ms |

## What the numbers say

- **An array of arrays** takes C's time in the stencil at 256 and 512, and is quicker than C in the product at 64.
- **The product at 256 and 512** is 1.4 times C. That is where the arrays lie, not the code SG writes: the same
  C with its three arrays on the stack instead of `static` takes 149 ms at 256, as SG does. The flat list, whose
  items are on the heap, takes C's time.
- **The stencil at 64** is 4.1 times C, from the place of `main`'s stack on macOS: plain C, run on a thread with
  a stack of 1 GB as SG's `main` is, takes 202 ms where it takes 62 ms on the first thread of the program. It is
  listed in [Slower than C](slower-than-c.md#compiled-code), to be mended on its own.
- **A list of rows** is 2.8 to 5 times C: each row is a block of its own, reached through the list.
- **Zig** is 1.6 to 2.6 times C here, since Zig 0.17.1 does not turn these loops into vector instructions: its
  LLVM IR holds no vector type, in each of four ordinary ways of writing them (global arrays, arrays in `main`,
  pointers given to a function, `for` over rows with captures). SG and C do.

## Run it again

From the `interpreter` folder, with `zig` and a C compiler on the `PATH`:

```sh
python3 bench/matrix.py             # every case, best of five
python3 bench/matrix.py --runs 1    # one run of each, for a quick look
```

The first run of a program just built is slower on macOS, which looks at a new program once; the best of five
leaves that out.
