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
| an `async` function `worker` | `a_poll_worker` | its parameters and variables lie in its frame, `sg_f` |
| a test | `t_0`, `t_1` | in the order they are written |
| a parameter `xs` | `v_xs` | |
| a variable `total` | `v_total_1` | a number after it, since two blocks may each have a `total` |
| a field `x` | `m_x` | `print v_p.m_x` |
| a variant `Shape.Label` | `T_Shape_Label` | what the `tag` of an enum holds, in a debug build |
| what a statement computes on the way | `sg_t2`, `sg_t3` | the place in a list a `for` is at, for one; a build compiled by clang (on macOS, or with `CC=clang`) does not show them |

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
struct Point : ICopyable {
    int x
    int y
}

union Shape {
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
v_word_1 = {ptr = 0xaaaaaaaaea40 "dünya", len = 6, cap = 0}
v_xs_3 = {ptr = 0xffffb0000c70, len = 2, cap = 4}
v_ages_5 = {entries = 0xffffb0000c90, ctrl = 0xffffb0000d20 "\377\377\377\034\377\377\377\377\377\377\377\034\377\377\377\377", index = 0xffffb0000c40, len = 1, cap = 4, mask = 7, room = 6}
v_missing_6 = {has = false, value = 0}
v_spot_7 = {has = true, value = {m_x = 1, m_y = 2}}
v_shape_8 = {tag = T_Shape_Label, u = {v1 = {m_radius = -1431639504}, v2 = {m_text = {ptr = 0xaaaaaaaaea30 "hi", len = 2, cap = 0}, m_at = {m_x = 3, m_y = 4}}}}
v_odd_9 = {tag = sg_Error, u = {v0 = {m_value = -1431639512}, v1 = {m_cause = {ptr = 0xaaaaaaaaea28 "odd", len = 3, cap = 0}}}}
sg_t10 = {ptr = 0x0, len = 0}
sg_t16 = 0
sg_t15 = {m_x = 0, m_y = 0}
```

The variant an enum is, `T_Shape_Label`, and what a `Result` is, `sg_Error`, are named there by the debug
build itself. And with the file:

```text
$ sg build main.sg && gdb -q -iex "source sg_gdb.py" ./main
(gdb) break main.sg:28
Breakpoint 1 at 0xd34c: file /home/me/shapes/main.sg, line 28.
(gdb) run
Thread 2 "main" hit Breakpoint 1, f_main () at /home/me/shapes/main.sg:28
28	    print(word)
(gdb) info locals
v_word_1 = "dünya"
v_xs_3 = len=2 cap=4 = {3, 4}
v_ages_5 = len=1 = {["ada"] = 36}
v_missing_6 = null
v_spot_7 = {x = 1, y = 2}
v_shape_8 = Label = {text = "hi", at = {x = 3, y = 4}}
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
| `v_shape_8 = Label = {text = ...}` | An enum: the variant it is, and what that variant carries |
| `v_odd_9 = Error("odd")` | A `Result`: `Ok(...)` or `Error(...)` |
| `sg_t10`, `sg_t16`, `sg_t15` | What the lines below compute on the way, before they have a value: they show what their memory happens to hold. A build compiled by clang leaves them out |

A tuple is shown as `print` writes it, `v_pair_11 = (3, 1)`, its items by their places, `0` and `1`, also when
they have names; lldb names its type as SG writes it, `((int, int)) v_pair_11 = (3, 1)`.

`sg-locals` lists the parameters and the variables without those last three:

```text
(gdb) sg-locals
v_word_1 = "dünya"
v_xs_3 = len=2 cap=4 = {3, 4}
v_ages_5 = len=1 = {["ada"] = 36}
v_missing_6 = null
v_spot_7 = {x = 1, y = 2}
v_shape_8 = Label = {text = "hi", at = {x = 3, y = 4}}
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
(E_Shape) v_shape_8 = Label {
  text = "hi"
  at = (x = 3, y = 4)
}
```

Nothing of the program is called to show a value: it is read from memory, a bounded number of bytes and of
items, so a variable that does not have its value yet, or a pointer to nowhere, does not stop the debugger. A
value that cannot be what its type says (a length below zero, a text whose bytes cannot be read) is shown as
`<invalid>`.

A debug build names more than a release build given `-g`, whose C is that of a release build:

| | A debug build | A release build given `-g` |
|---|---|---|
| The variant of an enum | `Label` | `tag 2`, the number of the variant, counted from 0 in the order they are written |
| A `char` by itself | `'ş'` | `351`; `sg-char v_letter_6` says `'ş' U+015F`. Inside a list, an array, a map or a `char?` it is shown as a character in both |
| A `shared` value | `owners=2 weak=0`, the owners and those that look at it with `weak`, and what it points at | a pointer; `sg-rc v_owner_50` says `owners=2 weak=0` |
| A panic | stops the program in the debugger | ends it |

And in both:

- **A value that was moved out** is told of an enum and of a `Result`, which say `moved`. A text that was moved
  still shows its text, and a list or a map that was moved shows as empty.
- **The limits** are 200 bytes of a text and 1000 items of a list, an array, a slice, a map or a set; the lengths
  shown are the real ones. In gdb `set sg-max-text 4096` and `set sg-max-children 100000` change them, in lldb
  `script sg_lldb.MAX_TEXT = 4096` and `script sg_lldb.MAX_CHILDREN = 100000`. The debugger's own limit
  comes first (`set print elements` in gdb, `settings set target.max-children-count` in lldb). An item
  beyond them is read through the pointer: `print v_xs_3.ptr[5000]`.
- **A character that is not seen**, or that drives the terminal, is shown by its code in a text and in a
  character (`"\u{1b}[2J"`), and in the name of a test in a frame, of which 512 bytes are read.
- **As the C has it**: `print /r v_xs_3` in gdb, `frame variable --raw v_xs_3` in lldb.

`sg.natvis` has not been tried in a debugger yet, and covers only the language's own item types. natvis finds a
type by its whole name, so the file shows what has a name known beforehand: a text, and a list, a slice, an
optional value and a set of `int`, `string` and the other types of the language (`List<int>`, `string?`), and a
few maps of them. A list of a struct of the program, an enum, a `Result` and a tuple are shown as the C has them.

## Where a program panics

A panic writes its message and ends the program, so a debugger would only see it end. Every panic of a debug
build calls one function first, `sg_panic_stop`, and the files set a breakpoint on it: the program stops where
it panics, before the message is written.

```sg panic
int pick(read List<int> xs, int at) {
    return xs[at]
}

void main() {
    var xs = List<int> { 3, 4 }
    print(pick(read xs, 5))
}
```

```text
panic: index 5 is out of range: the length is 2
```

```text
$ sg build main.sg && gdb -q -iex "source sg_gdb.py" ./main
(gdb) run
A panic of SG: `bt` shows where, `sg-panic-stop off` takes this stop away.
Thread 2 "main" hit Breakpoint -2, sg_panic_stop () at /tmp/sg-ffi-44-18ecd91f6697f72d-0/main.c:13
(gdb) bt
#0  sg_panic_stop () at /tmp/sg-ffi-44-18ecd91f6697f72d-0/main.c:13
#1  0x0000aaaaaaaa4940 in sg_item_fail (at=5, len=2, loc=0xaaaaaaaacf40 <sg_loc_0> "  --> main.sg:2:12\n 2 |     return xs[at]\n   |", ' ' <repeats 12 times>, "^^^^^^\n") at /tmp/sg-ffi-44-18ecd91f6697f72d-0/main.c:2109
#2  0x0000aaaaaaaabe5c in sg_at_L_int (v=len=2 cap=4 = {...}, at=5, loc=0xaaaaaaaacf40 <sg_loc_0> "  --> main.sg:2:12\n 2 |     return xs[at]\n   |", ' ' <repeats 12 times>, "^^^^^^\n") at /tmp/sg-ffi-44-18ecd91f6697f72d-0/main.c:3732
#3  0x0000aaaaaaaabe9c in pick (v_xs=len=2 cap=4 = {...}, v_at=5) at /home/me/pick/main.sg:2
#4  0x0000aaaaaaaabf0c in main () at /home/me/pick/main.sg:7
#5  0x0000aaaaaaaabf6c in sg_main (argc=1, argv=0xfffffffffc68) at /home/me/pick/main.c:3763
#6  0x0000aaaaaaaa1b94 in sg_main_thread (given=0xfffffffffaa8) at /tmp/sg-ffi-44-18ecd91f6697f72d-0/main.c:486
(gdb) frame 3
#3  0x0000aaaaaaaabe9c in f_pick (v_xs=len=2 cap=4 = {...}, v_at=5) at /home/me/pick/main.sg:2
2	    return xs[at]
(gdb) sg-locals
v_xs = len=2 cap=4 = {3, 4}
v_at = 5
```

The first three frames are the runtime's: the stop, the function that writes this panic, and the read of the
list that found the index out of range. The fourth is the line of SG, and `frame 3` goes there. The breakpoint
is one of gdb's own (its number is below zero), so the breakpoints a session sets keep their numbers; in lldb
it is breakpoint 1, named `sg_panic`. `sg-panic-stop off` takes it away and `sg-panic-stop on` sets it again,
in both. Without the files the same stop is `break sg_panic_stop` in gdb and `breakpoint set --name
sg_panic_stop` in lldb. A release build has no such function, and ends.

In a program with tasks the stop is on the thread that panics, in a test (`gdb --args ./tests --only 1`) in
the test that does. The program of the tests runs each test in a process of its own, which a debugger does not
follow, so a test is debugged alone: by its number, or built alone by its name, `sg build tests.sg --test --only
"a point sums" -o tests`, which makes it test 0, `lldb -- ./tests --only 0`.

## The stack

With the files a stack names a function as SG does, as `pick` and `main` are named above: a function of a
module as `shapes.area`, a method as `Point.length`, an `async` function by its name, a test as `test "a point
sums"`. A frame that is not SG's is written as the debugger writes it. `sg-frame-names off` gives the names
of the C back (`f_pick`, `f_6shapes_area`, `t_1`), and so does `bt -no-filters` in gdb. Two lines keep the
names of the C in gdb: the line it writes when it stops, and what `frame` says, as in `frame 3` above; lldb
writes both with the names of SG. A breakpoint on a function is still set by its name in C, `break f_pick`.

## An `async` function

The parameters and the variables of an `async` function do not lie on the stack but in its frame, which goes
on living while the function waits. The debugger has the frame as `sg_f`, and `sg-locals` lists what is in it:

```sg
async int worker(string name, int ms) {
    var count = ms * 2
    await Task.delay(ms)
    var total = count + (int)name.length()
    return total
}

async void main() {
    var first = await worker("fast", 10)
    print(first)
}
```

It prints:

```text
24
```

```text
$ sg build main.sg && gdb -q -iex "source sg_gdb.py" ./main
(gdb) break main.sg:4
(gdb) run
Thread 4 "main" hit Breakpoint 1, a_poll_worker (sg_f=0xffffb0000cf8) at /home/me/tasks/main.sg:4
4	    var total = count + (int)name.length()
(gdb) bt 3
#0  worker (sg_f=0xffffb0000cf8) at /home/me/tasks/main.sg:4
#1  0x0000aaaaaaab2d68 in main (sg_f=0xffffb0000ce0) at /home/me/tasks/main.sg:9
#2  0x0000aaaaaaab2c28 in a_run_main (t=0xffffb0000c70) at /home/me/tasks/main.c:5674
(gdb) sg-locals
sg_f->v_name = "fast"
sg_f->v_ms = 10
sg_f->v_count_1 = 20
sg_f->v_total_3 = 0
(gdb) up
#1  0x0000aaaaaaab2d68 in a_poll_main (sg_f=0xffffb0000ce0) at /home/me/tasks/main.sg:9
9	    var first = await worker("fast", 10)
(gdb) sg-locals
sg_f->v_first_3 = 0
sg_f->sg_u.sg_t1 = {name = "fast", ms = 10, count = 20, total = 0}
(gdb) print *sg_f
$1 = {first = 0, awaits = {name = "fast", ms = 10, count = 20, total = 0}}
```

Each line of `sg-locals` is a variable under the name that reads it, `print sg_f->v_count_1`; `total` and
`first` have no value yet on these lines. In `main`, which waits for `worker`, the last line is the frame of
`worker`, which lies inside its own: the frame of a function that is awaited is shown while that function runs.
The frame itself, `print *sg_f`, has the parameters and the variables by their names of SG and that frame as
`awaits`, without what the C computes on the way.

## In an editor

VS Code and Zed stop a program on a line of a `.sg` file too, with nothing written by hand: a breakpoint is set
in the gutter, and the extension builds the program with `sg build`, into a folder of its own, and starts it in
a debugger with the file of the formatters loaded. In VS Code a lens **Debug** stands beside **▶ Run** above
`main`, and **Debug test** beside **▶ Run test**; the debugger is CodeLLDB, lldb-dap or, on Linux, gdb through the
C/C++ extension of Microsoft, whichever is installed, and a configuration of the type `sg` in `launch.json` names
another program, its words or a test. In Zed the run button beside `main` or a test debugs it in CodeLLDB. A
test is built alone, as above. The extensions find the formatters in the repository `sg` was built in, or in the
folder their setting names. The README of each extension, in
[`editors/vscode`](https://github.com/sg-language/sg-lang/tree/main/editors/vscode) and
[`editors/zed`](https://github.com/sg-language/sg-lang/tree/main/editors/zed), tells the rest. The Variables of
the editor show a value as the formatters do, under the names of the C, as above.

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
