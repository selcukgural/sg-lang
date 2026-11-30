---
title: Debugging a program
description: A compiled program in gdb, lldb or the debugger of Windows, on the lines of its own files.
sidebar_position: 15
---

# Debugging a program

A debug build is made for the debugger of its system: a breakpoint is set on a line of a `.sg` file, the
stack names the program's own files and lines, and the source is shown from where it lies. SG compiles
through C, and the C it writes says, before each statement, which line of SG it stands for, so the C compiler
writes the lines of SG into what the debugger reads.

```bash
sg build main.sg                 # a debug build: ./main, and what the debugger reads
```

- **Linux**: what gdb reads is inside the program.
- **macOS**: it is beside the program, in `main.dSYM`, which the C compiler makes; lldb finds it there. A
  program lldb starts from a folder macOS guards, such as `~/Documents` or `~/Desktop`, waits until the
  window that asks leave for it is answered.
- **Windows**: it is beside the program, in `main.pdb`, which the debugger of Visual Studio and WinDbg read.

A release build carries none of it, as Rust's carries none by default; a flag of C gives it:

```bash
sg build main.sg --release -- -g
```

## A session

```sg
int sum(read List<int> xs) {
    var total = 0
    for x in xs {
        total += x
    }
    return total
}

void main() {
    var xs = List<int>()
    xs.add(3)
    xs.add(4)
    print(sum(read xs))
}
```

It prints:

```text
7
```

In gdb, stopped on the line of `total += x`:

```text
$ sg build main.sg && gdb -q ./main
(gdb) break main.sg:4
Breakpoint 1 at 0xab48: file /home/me/sums/main.sg, line 4.
(gdb) run
Thread 2 "main" hit Breakpoint 1, f_sum (v_xs=0xfffff7d4e808) at /home/me/sums/main.sg:4
4	        total += x
(gdb) bt
#0  f_sum (v_xs=0xfffff7d4e808) at /home/me/sums/main.sg:4
#1  0x0000aaaaaaaaabf0 in f_main () at /home/me/sums/main.sg:13
#2  0x0000aaaaaaaaac50 in sg_main (argc=1, argv=0xfffffffffc88) at /home/me/sums/main.c:3190
#3  0x0000aaaaaaaa1b8c in sg_main_thread (given=0xfffffffffac8) at /tmp/sg-ffi-102-18eb82bbdd8a1e54-0/main.c:476
(gdb) info locals
v_x_4 = 0xffffb0000c70
sg_t2 = 0xfffff7d4e808
sg_t3 = 0
v_total_1 = 0
```

lldb says the same with its own words (`breakpoint set --file main.sg --line 4`, `thread backtrace`,
`frame variable`). The program runs on a thread of its own, the second, which has the stack of 1 GB that
`main` gets.

## What the names are

The debugger shows the names of the C, which keep the names of SG inside them:

| In SG | In the debugger | |
|---|---|---|
| a function `sum` | `f_sum` | |
| a function `area` of a module `shapes` | `f_6shapes_area` | the length of the module's name, then the name |
| a method `Point.length` | `f_Point_length` | |
| a parameter `xs` | `v_xs` | |
| a variable `total` | `v_total_1` | a number after it, since two blocks may each have a `total` |
| a field `x` | `m_x` | `print v_p.m_x` |
| what a statement computes on the way | `sg_t2`, `sg_t3` | the place in a list a `for` is at, for one |

They are not given the names of SG themselves, since those would meet the names of C and of its headers (a
variable `errno`, `stdout` or `int`). A `List<int>` is a struct of C with `ptr`, `len` and `cap`: `print
*v_xs->ptr@v_xs->len` in gdb shows its items, and `parray 2 v_xs->ptr` in lldb; the formatters of the next
section show them without that.

Frames that are the C's own, such as `sg_main` and `sg_main_thread`, which start the program, name the C
file: `main.c`, beside the program, or in the temporary folder it was compiled in. It was written into that
folder and is gone when the build ends, so the debugger cannot show it;
`sg emit-c main.sg > main.c` writes it where the debugger finds it. A function of the language's own module
is named by the name its messages give, `<built-in>/std/path.sg`: the debugger shows its lines but not its
text, which is inside `sg`.

## Values as SG writes them

By itself a debugger shows a value as the C has it: a `string` as a pointer and two numbers, a `HashMap` as
the slots that find its entries. The repository has a file for each debugger, in
[`interpreter/src/debug`](https://github.com/sg-language/sg-lang/tree/main/interpreter/src/debug), that
shows a value as SG writes it. The file is loaded by hand, in a session or in the file the debugger reads when
it starts:

| Debugger | File | Loaded with |
|---|---|---|
| gdb | `sg_gdb.py` | `source /path/to/sg_gdb.py`, typed in gdb or written in `~/.gdbinit`; or `gdb -iex "source /path/to/sg_gdb.py" ./main` |
| lldb | `sg_lldb.py` | `command script import /path/to/sg_lldb.py`, typed in lldb or written in `~/.lldbinit` |
| Visual Studio, `cppvsdbg` of VS Code | `sg.natvis` | added to the project, or named in `launch.json`: `"visualizerFile": "/path/to/sg.natvis"` |

```sg
struct Point : Copyable {
    int x
    int y
}

enum Shape {
    Dot
    Circle(int radius)
    Label(string text, Point at)
}

Result<int, string> half(int n) {
    if n % 2 != 0 {
        return Error("odd")
    }
    return Ok(n / 2)
}

void main() {
    var word = "dünya"
    var xs = List<int> { 3, 4 }
    var ages = HashMap<string, int>()
    ages.add("ada", 36)
    int? missing = null
    Point? spot = Point { x = 1, y = 2 }
    var shape = Shape.Label("hi", Point { x = 3, y = 4 })
    var odd = half(7)
    print(word)
    print(xs.length() + ages.length())
    print((missing ?? 0) + (spot ?? Point { x = 0, y = 0 }).x + (odd ?? 0))
    match shape {
        Dot => print("dot")
        Circle(radius) => print(radius)
        Label(text, at) => print(text.length() + at.x)
    }
}
```

It prints:

```text
dünya
3
1
5
```

Stopped on the line of `print(word)`, gdb by itself says of the variables:

```text
(gdb) info locals
v_word_1 = {ptr = 0xaaaaaaaae9a0 "dünya", len = 6, cap = 0}
v_xs_3 = {ptr = 0xffffb0000c70, len = 2, cap = 4}
v_ages_5 = {entries = 0xffffb0000c90, ctrl = 0xffffb0000d20 "\377\377\377\377\377,\377\377\377\377\377\377\377,\377\377", index = 0xffffb0000c40, len = 1, cap = 4, mask = 7, room = 6}
v_missing_6 = {has = false, value = 0}
v_spot_7 = {has = true, value = {m_x = 1, m_y = 2}}
v_shape_8 = {tag = 2 '\002', u = {v1 = {m_radius = -1431639664}, v2 = {m_text = {ptr = 0xaaaaaaaae990 "hi", len = 2, cap = 0}, m_at = {m_x = 3, m_y = 4}}}}
v_odd_9 = {tag = 1 '\001', u = {v0 = {m_value = -1431639672}, v1 = {m_cause = {ptr = 0xaaaaaaaae988 "odd", len = 3, cap = 0}}}}
sg_t10 = {ptr = 0x0, len = 0}
sg_t16 = 0
sg_t15 = {m_x = 0, m_y = 0}
```

And with the file:

```text
$ sg build main.sg && gdb -q -iex "source sg_gdb.py" ./main
(gdb) break main.sg:28
Breakpoint 1 at 0xd2b8: file /home/me/shapes/main.sg, line 28.
(gdb) run
Thread 2 "main" hit Breakpoint 1, f_main () at /home/me/shapes/main.sg:28
28	    print(word)
(gdb) info locals
v_word_1 = "dünya"
v_xs_3 = len=2 cap=4 = {3, 4}
v_ages_5 = len=1 = {["ada"] = 36}
v_missing_6 = null
v_spot_7 = {x = 1, y = 2}
v_shape_8 = tag 2 = {text = "hi", at = {x = 3, y = 4}}
v_odd_9 = Error("odd")
sg_t10 = ""
sg_t16 = 0
sg_t15 = {x = 0, y = 0}
```

| The line | What it says |
|---|---|
| `v_word_1 = "dünya"` | A text. Of a text longer than 200 bytes the first 200 are shown, and then its length in bytes: `"..."... len=104857600` |
| `v_xs_3 = len=2 cap=4 = {3, 4}` | A list: the items it has, the items it has room for, and the items |
| `v_ages_5 = len=1 = {["ada"] = 36}` | A map: each value under its key, in the order the entries were added. A set is shown as its keys |
| `v_missing_6 = null` | A `T?` that holds nothing |
| `v_spot_7 = {x = 1, y = 2}` | A `T?` that holds a value is shown as the value; a struct, with its fields by the names SG gives them |
| `v_shape_8 = tag 2 = {text = ...}` | An enum: the number of its variant, counted from 0 in the order they are written (`Label` is the third), and what that variant carries. The names of the variants are not in what the debugger reads |
| `v_odd_9 = Error("odd")` | A `Result`: `Ok(...)` or `Error(...)` |
| `sg_t10`, `sg_t16`, `sg_t15` | What the lines below compute on the way, before they have a value: they show what their memory happens to hold |

`sg-locals` lists the parameters and the variables without those last three:

```text
(gdb) sg-locals
v_word_1 = "dünya"
v_xs_3 = len=2 cap=4 = {3, 4}
v_ages_5 = len=1 = {["ada"] = 36}
v_missing_6 = null
v_spot_7 = {x = 1, y = 2}
v_shape_8 = tag 2 = {text = "hi", at = {x = 3, y = 4}}
v_odd_9 = Error("odd")
```

lldb shows the same, the items of a value on lines of their own, and a value of a map named by its key;
`sg-locals` is there too:

```text
(lldb) command script import sg_lldb.py
(lldb) breakpoint set --file main.sg --line 28
(lldb) run
(lldb) frame variable v_ages_5 v_shape_8
(sg_M6_string_int) v_ages_5 = len=1 {
  ["ada"] = 36
}
(E_Shape) v_shape_8 = tag 2 {
  text = "hi"
  at = (x = 3, y = 4)
}
```

Nothing of the program is called to show a value: it is read from memory, a bounded number of bytes and of
items, so a variable that does not have its value yet, or a pointer to nowhere, does not stop the debugger. A
value that cannot be what its type says (a length below zero, a text whose bytes cannot be read) is shown as
`<invalid>`.

What the C does not say, the files cannot show by themselves:

- **A `char` by itself** is a number, `v_letter_6 = 351`: the C gives a `char` and a `uint` one type. `sg-char
  v_letter_6` says `'ş' U+015F`. Inside a list, an array, a map or a `char?`, whose types name it, it is shown
  as a character.
- **A `shared` value** is a pointer in the C, as a borrowed one is: `sg-rc v_owner_50` says `owners=2 weak=0`,
  the counts in front of the value.
- **A value that was moved out** is told of an enum and of a `Result`, which say `moved`. A text that was moved
  still shows its text, and a list or a map that was moved shows as empty.
- **In an `async` function** the variables lie in its frame, which the debugger has as `sg_f`: `print *sg_f`.
- **The limits** are 200 bytes of a text and 1000 items of a list, an array, a slice, a map or a set; the lengths
  shown are the real ones. In gdb `set sg-max-text 4096` and `set sg-max-children 100000` change them, in lldb
  `script sg_lldb.MAX_TEXT = 4096` and `script sg_lldb.MAX_CHILDREN = 100000`. The debugger's own limit
  comes first (`set print elements` in gdb, `settings set target.max-children-count` in lldb). An item
  beyond them is read through the pointer: `print v_xs_3.ptr[5000]`.
- **As the C has it**: `print /r v_xs_3` in gdb, `frame variable --raw v_xs_3` in lldb.

`sg.natvis` has not been tried in a debugger yet, and covers only the language's own item types. natvis finds a
type by its whole name, so the file shows what has a name known beforehand: a text, and a list, a slice, an
optional value and a set of `int`, `string` and the other types of the language (`List<int>`, `string?`), and a
few maps of them. A list of a struct of the program, an enum and a `Result` are shown as the C has them.

## An optimised build

`sg build --release -- -g` debugs a program as it runs at full speed, with what that costs in any language
compiled by an optimiser: a value may be *optimised out*, a function may be inlined into its caller, and a line
that only computes may have no place of its own, its work folded into the next or done once before a loop. A
line that calls, such as a `print`, keeps its place. When a line cannot be stopped on, the debug build is the
one to use.

## What it keeps of your machine

A program built with what a debugger reads names the full path of each of its files, `/home/me/sums/main.sg`,
so that the debugger finds them however it was started. A debug build, or a release build given `-g`, keeps
that path; a release build without `-g` names no file of SG. A program given to others is built with
`--release`.
