# How it is measured

Every number in these pages is taken by a script in this repository, so anyone can take it again. This page says how, on what, and by which rules.

## Fairness

No measurement is made, chosen or reported so that it favours SG. In particular:

- **The other languages are written as their own people write them.** Rust and Zig get the idiomatic
  program and the library people use for the job, in their fastest ordinary build (`--release`,
  `ReleaseFast`); nothing is slowed down, left unbuffered or written the long way. When a faster ordinary way
  is shown for Rust or Zig, it is taken and everything is measured again, also when SG loses by it.
- **The same work.** The same algorithm where one is named, the same input, the same output byte for byte,
  checked before anything is timed; a case where the programs do different work (a check one skips, a
  Unicode rule one ignores) is said beside the numbers or made the same.
- **Every case is published.** The cases are chosen before the numbers are seen, and none is dropped,
  changed or put out of sight because SG loses it; a case where SG loses stays in the table, and the
  difference goes into [Slower than C](slower-than-c.md) with what would fix it.
- **SG as it ships.** SG is measured in its release build with every check of safety it has by default, and
  once more with its arithmetic checked. Nothing is turned off, and nothing is tuned for a measurement alone (1543):
  a change counts only where it serves every program.
- **Said plainly.** The machine, the compilers and their versions, the build flags, how time, memory and
  size are taken, and what is left out (a shared library Zig loads) are written beside every table, and a
  difference that comes from the tools rather than the language (another C compiler, another LLVM) is
  named as such.

For the programs against C: the C is the ordinary program a C programmer writes, written by hand with no
checks; every program measured is shown, also where SG loses; and SG keeps every check it has by default.

## The rival and the yardstick

What SG is measured against is **Zig doing the same work, built with `-O ReleaseFast`** (choice 2389, 29
November 2026). Zig is a small language that works as near the machine as C and as SG do, so a program of Zig is
the nearest thing to what SG's own program could be. Built ReleaseFast, it runs with Zig's checks of safety off:
it pays for nothing while it runs, as C written by hand does.

So the distance to it shows what SG's safety costs, and where it costs nothing SG is to be as fast. A place where
SG is slower than Zig, or than C, is one of two things:

- a check safety needs, which the other program does not run (the bounds of a list, the count of a `shared`
  value): the price of the guarantee, named in the entry and not turned off;
- anything else: ours to mend, in the code SG writes or in its library.

[Slower than C](slower-than-c.md) says of each place which it is<!-- site: leave out -->, as the places are looked at again; nothing was measured again for it<!-- site: end -->.
Measurements taken from now on put a program of Zig beside SG's; the tables taken before against C or against Rust
stay as they were<!-- site: leave out --> and are not run again<!-- site: end -->. SG compiles through C, so C written by hand is still the ceiling of
what SG can reach. Where the program that exists is C (a port of a tool of C, as gifsicle), SG is measured against
that, and the cause of a difference is written beside it.

## Against C

`interpreter/bench/run.py` compiles each program of [`interpreter/bench/`](../interpreter/bench) three
ways: SG as a release build (overflow wraps), SG with overflow checked, and the C written by hand. All three
go through the C compiler `sg build` uses (`cc` on Linux and macOS, Clang on Windows) with `-O2`, without
fused multiply-add (SG's rule for fractional numbers). It prints the best of five runs of each.

The tables were taken on an Apple M3 Max with macOS and Apple clang 21 on arm64, and on Windows 11 on 64-bit
Arm in a virtual machine on the same Mac ([SG against C on Windows](against-c-windows.md) says how that one
was run).

## Against Rust and Zig

`trials/measure.py` checks that SG, Rust and Zig give the same output, byte for byte, then measures them.
The time is the best of five runs after one to warm up, the memory the most the program held (its peak
resident set), the size that of the program stripped, and the lines those that are neither blank nor only
a comment. SG is built with `sg build --release` and once more with its arithmetic checked (the C of
`sg emit-c` at `-O2`); Rust with `cargo build --release`; Zig twice (1542), `ReleaseFast` and
`ReleaseSafe`, which keeps its checks of bounds and overflow. `std/compression` builds Rust once more with
`flate2`'s feature `zlib-rs`, which people turn on for speed (1632). No LTO and no profile. The size of Zig's
`grep` leaves out PCRE2, which it loads as a shared library (about 650 KB).

Apple M3 Max, macOS, 20 November 2026; 100 MB of text from `trials/inputs/text.sg` (seed 1). SG is compiled by
the system's `cc` (Apple clang 21), Rust by its own LLVM (23.1), Zig 0.17.1 (LLVM too) with PCRE2 10.49.

The modules of `std` were measured on the same machine on 21 November 2026, with macOS 27.2, Apple clang
21.0, rustc 1.99.1 and Zig 0.17.1.

## The checks left

Every index and every range end of SG is checked in every build, and the C compiler takes away the checks it can
prove are never taken. Where SG is slower, the first question is often whether a check is left in the loop.
`interpreter/bench/checks_left.py` answers it: it builds the program as `sg build --release` does, with debug
information, and lists each check left in the machine code by its line of SG, with the kind of check, how many
copies are left (a function inlined in several places can leave one in each) and the functions they ended up in.
It does not say how hot a check is; a profiler says that. It says whether a change (an `assert`, a slice taken once
before the loop, a `for` over the items) took a check away <!-- site: leave out -->([choice 2308](../design/decisions/2026-11-29.md#checks-left))<!-- site: end -->.

```
$ python3 bench/checks_left.py ../trials/lox/sg
../trials/lox/sg/compiler.sg:124  range         1 copy   in errorAt
../trials/lox/sg/compiler.sg:177  index       15 copies  in declaration ×2, emitLoop ×3, ...
...
463 checks left on 166 lines (llvm-symbolizer)
```

It needs `objdump` and one of `llvm-symbolizer`, `atos` (on every Mac) or `addr2line`, and runs on Linux and
macOS; `CC=gcc` or `CC=clang` picks the C compiler, as for `sg build`. Windows keeps its debug information as PDB,
which these tools do not read. In its own build it keeps the call of each failing check apart: the C compiler
otherwise makes one call of the calls of several checks, which has no line. That step comes after the checks
are taken away, so the checks left are the same.

## Running them again

From the `interpreter` folder, on Linux, macOS or Windows:

```
python3 bench/run.py                  # every program against C
python3 bench/run.py fib nbody        # only these
python3 bench/run.py --runs 1 spawn   # one run instead of the best of five
python3 bench/checks_left.py prog.sg  # the bounds checks left in its release build, by line
python3 bench/checks_left.py --self-test
```

From the repository's root, with Rust, Zig 0.17, PCRE2 and a C compiler installed:

```
python3 trials/measure.py               # every trial: checked, then measured
python3 trials/measure.py grep          # one trial
python3 trials/measure.py std/json      # one module of std
python3 trials/measure.py --check       # only that the outputs are the same
```
