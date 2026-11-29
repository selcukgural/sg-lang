#!/usr/bin/env python3
"""Lists the bounds checks that are left in the release build of an SG program, by line of SG
(choice 2308, issue #78). Every index and every range end is checked in every build, and that is
what keeps memory safe; the C compiler then takes away the checks it can prove are never taken.
This tells which ones it could not, so that a check in a hot loop is found without reading the
assembly or timing a copy of the C without checks.

    python3 bench/checks_left.py prog.sg            the program (or a folder), built with `--release`
    python3 bench/checks_left.py prog.sg -L lib     the libraries of its `extern` blocks are found there
    python3 bench/checks_left.py --json prog.sg     the same as JSON, for a script
    python3 bench/checks_left.py --self-test        builds a program with one check the C compiler
                                                    removes and one it cannot, and tests the answer

How: the program is built as `sg build --release` builds it, with debug information (`-gdwarf-4`)
and with the calls of failing checks kept apart (see `unmerged`) given to the C compiler.
The `#line` lines in the C make the debug information name the `.sg` file and line. Each check
that fails calls one cold function of the C (`sg_item_fail` and the others below), so each check
left is one call to such a function in the machine code. `objdump` finds the calls, and the
symbolizer turns each address into its chain of inlined functions, from the check's own helper out
to the function the code ended up in. The innermost frame in a `.sg` file is the line of the
check. A function inlined in three places can leave its check in all three: the line is counted
once for each copy, and the functions the copies are in are named.

It says nothing about how hot a check is; a profiler says that. On its own it answers whether a
change (an `assert`, a slice taken once before the loop, a `for` over the items) took a check away.

Needs `objdump` and one of `llvm-symbolizer`, `atos` (macOS has it) or `addr2line` (GNU binutils).
Runs on Linux and macOS. Windows keeps debug information as PDB, which these tools do not read.
The C compiler is the one `sg build` uses (`CC` names another), so GCC and Clang can be compared.
"""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The cold functions a failed check calls, and what was checked (their bodies are in
# `src/emit_c.rs`). The `_sum` ones are the same checks in a build with overflow checked.
KINDS = {
    "sg_item_fail": "index",          # xs[i] of a list, an array or a slice
    "sg_item_sum_fail": "index",
    "sg_span_fail": "range",          # xs[a..b]
    "sg_span_sum_fail": "range",
    "sg_end_fail": "^n",              # xs[^n], xs[a..^n]
    "sg_index_fail": "text index",    # text[i]
    "sg_index_sum_fail": "text index",
    "sg_range_fail": "text range",    # text[a..b]
}

# `bl 0x100000d4c <_sg_item_fail>` (llvm-objdump), `call 401136 <sg_item_fail>` (GNU objdump),
# `jmp`/`b` for a call the compiler made the last thing a function does. A copy GCC made of a
# function keeps its name before the dot (`sg_item_fail.constprop.0`), and `.cold` is the part of a
# function GCC moved away from its hot path.
CALL = re.compile(r"^\s*([0-9a-f]+):\s+(?:callq?|bl|jmpq?|b)\s+(?:0x)?[0-9a-f]+\s+<_?(sg_[a-z_]+?_fail)(?:\.[a-z]+(?:\.[0-9]+)?)*>\s*$")
HEADER = re.compile(r"^[0-9a-f]+ <_?([^>]+)>:\s*$")

SELF_TEST = """int sumAll(read List<int> xs) {
    var s = 0
    for i in 0..xs.length() {
        s += xs[i]
    }
    return s
}

int pick(read List<int> xs, read List<int> at) {
    var s = 0
    for j in 0..at.length() {
        s += xs[at[j]]
    }
    return s
}

void main() {
    var xs = List<int>.repeat(3, 100)
    var at = List<int>.repeat(7, 10)
    print(sumAll(read xs))
    print(pick(read xs, read at))
}
"""


def fail(message):
    print(f"checks_left: {message}", file=sys.stderr)
    sys.exit(2)


def sg_compiler(named):
    if named:
        return named
    built = ROOT / "target" / "release" / "sg"
    if built.exists():
        return str(built)
    found = shutil.which("sg")
    if not found:
        fail("no `sg`: build it with `cargo build --release` in `interpreter`, or name it with --sg")
    return found


SYMBOLIZERS = ("llvm-symbolizer", "atos", "addr2line")


def symbolizer(named=None):
    """The first of the tools that turn an address into its chain of inlined functions."""
    if named:
        path = shutil.which(named)
        if not path:
            fail(f"no `{named}` on the path")
        return named, path
    for tool in SYMBOLIZERS:
        path = shutil.which(tool)
        if path:
            return tool, path
    fail("no symbolizer: install `llvm-symbolizer` (LLVM) or `addr2line` (GNU binutils); macOS has `atos`")


def unmerged():
    """The flags that keep each failing check's call apart. Both compilers otherwise make one call
    of the calls of several checks (Clang's tail merging and, on Arm, its outliner; GCC's cross
    jumping and tail merging), and that one call has no line. These steps come after the checks
    the compiler could prove were taken away, so the checks left are the same; only the calls of
    those left stay where they were."""
    compiler = os.environ.get("CC") or "cc"
    try:
        version = subprocess.run([compiler, "--version"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True).stdout
    except OSError:
        fail(f"cannot run the C compiler `{compiler}`")
    if "clang" in version.lower():
        return ["-mllvm", "-enable-tail-merge=false", "-mllvm", "-enable-machine-outliner=never"]
    return ["-fno-crossjumping", "-fno-tree-tail-merge"]


def build(sg, program, folders, out):
    command = [sg, "build", str(program), "--release", "-o", str(out)]
    for folder in folders:
        command += ["-L", folder]
    # DWARF 4, not the newer 5: GNU addr2line (2.44) finds no inlined frames in Clang's DWARF 5.
    command += ["--", "-gdwarf-4", *unmerged()]
    built = subprocess.run(command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    if built.returncode != 0:
        sys.stderr.write(built.stderr)
        fail(f"`{' '.join(command)}` failed")
    # On macOS the debug information is in `out.dSYM`, which Clang writes beside the program.
    if sys.platform == "darwin" and not Path(f"{out}.dSYM").exists():
        fail(f"the C compiler wrote no {out}.dSYM, so the lines of SG cannot be found")


def calls(program):
    """Every call to a failing check, as (address, kind, the function the call is in)."""
    objdump = shutil.which("objdump")
    if not objdump:
        fail("no `objdump`")
    listing = subprocess.run([objdump, "-d", "--no-show-raw-insn", str(program)], stdout=subprocess.PIPE, text=True, check=True).stdout
    found = []
    inside = ""
    for line in listing.splitlines():
        header = HEADER.match(line)
        if header:
            inside = header.group(1).split(".")[0]
            continue
        call = CALL.match(line)
        # One failing check that calls another (`sg_item_sum_fail` tells the overflow, then calls
        # `sg_item_fail`) is not a check of the program.
        if call and call.group(2) in KINDS and inside not in KINDS:
            found.append((int(call.group(1), 16), KINDS[call.group(2)], inside))
    return found


def frames_of(tool, path, program, addresses):
    """The chain of each address, innermost first, as (function, file, line)."""
    if not addresses:
        return []
    text = "\n".join(hex(address) for address in addresses) + "\n"
    if tool == "llvm-symbolizer":
        out = subprocess.run([path, "--inlining", "--functions=linkage", f"--obj={program}"], input=text, stdout=subprocess.PIPE, text=True, check=True).stdout
        chains = []
        for block in out.strip("\n").split("\n\n"):
            lines = block.splitlines()
            chains.append([(lines[i], *place(lines[i + 1])) for i in range(0, len(lines) - 1, 2)])
        return chains
    if tool == "atos":
        # `f_pick (in prog) (prog.sg:12)`: the file without its folder.
        out = subprocess.run([path, "-i", "-o", str(program)] + [hex(a) for a in addresses], stdout=subprocess.PIPE, text=True, check=True).stdout
        chains = []
        for block in out.strip("\n").split("\n\n"):
            chain = []
            for line in block.splitlines():
                match = re.match(r"^(\S+) \(in [^)]*\) \((.*)\)$", line)
                chain.append((match.group(1), *place(match.group(2))) if match else (line, "??", 0))
            chains.append(chain)
        return chains
    # addr2line: `-a` writes each address before its chain.
    out = subprocess.run([path, "-a", "-f", "-i", "-e", str(program)], input=text, stdout=subprocess.PIPE, text=True, check=True).stdout
    chains = []
    lines = out.splitlines()
    i = 0
    while i < len(lines):
        if lines[i].startswith("0x"):
            chains.append([])
            i += 1
            continue
        chains[-1].append((lines[i], *place(lines[i + 1])))
        i += 2
    return chains


def place(text):
    """`/path/prog.sg:12:38`, `prog.sg:12 (discriminator 3)` or `??:0` as (file, line)."""
    text = text.split(" (discriminator")[0]
    match = re.match(r"^(.*?):(\d+)(?::\d+)?$", text)
    if not match:
        return text, 0
    return match.group(1), int(match.group(2))


def shown(name):
    """The name of an SG function as the C has it, without the `f_` before it: `f_pick` is `pick`,
    and a method keeps the C's `_` after its type (`Tree_add`)."""
    return name[2:] if name.startswith("f_") else name


def relative(file):
    """The shorter of the file's path from here and its whole path."""
    if not os.path.isabs(file):
        return file
    whole = os.path.normpath(file)
    near = os.path.relpath(whole)
    return near if len(near) < len(whole) else whole


def report(program, folders, sg, named=None):
    if os.name == "nt":
        fail("Windows keeps debug information as PDB, which this does not read yet; run it on Linux or macOS")
    tool, path = symbolizer(named)
    with tempfile.TemporaryDirectory(prefix="sg-checks-") as work:
        out = Path(work) / "program"
        build(sg, program, folders, out)
        found = calls(out)
        chains = frames_of(tool, path, out, [address for address, _, _ in found])
    if len(chains) != len(found):
        fail(f"{tool} gave {len(chains)} answers for {len(found)} addresses")
    lines = defaultdict(lambda: {"copies": 0, "in": defaultdict(int)})
    for (_, kind, inside), chain in zip(found, chains):
        sg_frame = next((frame for frame in chain if frame[1].endswith(".sg")), None)
        if sg_frame:
            key = (relative(sg_frame[1]), sg_frame[2], kind)
        else:
            # A check in the C of the runtime itself, which has no line of SG.
            inner = chain[0] if chain else ("??", "??", 0)
            key = (f"(runtime) {inner[0]}", 0, kind)
        # The function the copy ended up in: the outermost frame of SG (`sg_main`, the C's own
        # `main`, calls the program's `main`), or the C function when no frame is SG's.
        outer = next((frame[0] for frame in reversed(chain) if frame[1].endswith(".sg")), inside)
        lines[key]["copies"] += 1
        lines[key]["in"][shown(outer)] += 1
    rows = []
    # A line 0 is a call the debug information gives no line; those come last.
    for (file, line, kind), seen in sorted(lines.items(), key=lambda item: (item[0][0], item[0][1] == 0, item[0][1], item[0][2])):
        rows.append({"file": file, "line": line, "kind": kind, "copies": seen["copies"], "in": dict(sorted(seen["in"].items()))})
    return tool, rows


def printed(program, tool, rows):
    if not rows:
        print(f"no bounds check is left in the release build of {program} ({tool})")
        return
    def where(row):
        if row["file"].startswith("(runtime)") or row["line"]:
            return row["file"] if row["file"].startswith("(runtime)") else f"{row['file']}:{row['line']}"
        return f"{row['file']}:?"

    width = max(len(where(row)) for row in rows)
    for row in rows:
        inside = ", ".join(name if count == 1 else f"{name} ×{count}" for name, count in row["in"].items())
        copies = "1 copy " if row["copies"] == 1 else f"{row['copies']} copies"
        print(f"{where(row):<{width}}  {row['kind']:<10}  {copies:>9}  in {inside}")
    total = sum(row["copies"] for row in rows)
    print(f"{total} {'check' if total == 1 else 'checks'} left on {len(rows)} {'line' if len(rows) == 1 else 'lines'} ({tool})")
    if any(row["file"].startswith("(runtime)") for row in rows):
        print("(runtime): a check in a function of the C that was not inlined (`sg_at_...`, the check of an index), which its callers share; no line of SG is its own")
    if any(not row["line"] and not row["file"].startswith("(runtime)") for row in rows):
        print("`:?`: the debug information gives this call no line")


def self_test(sg, named):
    """The one check the C compiler cannot take away is the one reported: `xs[at[j]]`, line 12.
    `xs[i]` (line 4) and `at[j]` are inside their loop's bound and go."""
    with tempfile.TemporaryDirectory(prefix="sg-checks-test-") as work:
        program = Path(work) / "pick.sg"
        program.write_text(SELF_TEST)
        tool, rows = report(program, [], sg, named)
    got = [(Path(row["file"]).name, row["line"], row["kind"]) for row in rows]
    if got != [("pick.sg", 12, "index")]:
        print(f"self-test failed ({tool}): expected only pick.sg:12, an index; got {got}", file=sys.stderr)
        sys.exit(1)
    print(f"self-test passed ({tool}): only pick.sg:12 is left, in {', '.join(rows[0]['in'])}")


def main():
    # Output cut short by a reader that stops (`| head`) ends the program quietly.
    if hasattr(signal, "SIGPIPE"):
        signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    parser =argparse.ArgumentParser(description="The bounds checks left in the release build of an SG program, by line of SG.")
    parser.add_argument("program", nargs="?", help="the .sg file or the folder of the program")
    parser.add_argument("-L", dest="folders", action="append", default=[], help="a folder of the libraries of `extern` blocks")
    parser.add_argument("--sg", help="the `sg` to build with (target/release/sg, or the one on the path)")
    parser.add_argument("--json", action="store_true", help="print the lines as JSON")
    parser.add_argument("--symbolizer", choices=SYMBOLIZERS, help="the tool that reads the debug information (the first found)")
    parser.add_argument("--self-test", action="store_true", help="test this on a program whose answer is known")
    args = parser.parse_args()
    sg = sg_compiler(args.sg)
    if args.self_test:
        self_test(sg, args.symbolizer)
        return
    if not args.program:
        parser.error("the program is missing")
    tool, rows = report(Path(args.program), args.folders, sg, args.symbolizer)
    if args.json:
        print(json.dumps({"program": args.program, "symbolizer": tool, "lines": rows}, ensure_ascii=False, indent=2))
    else:
        printed(args.program, tool, rows)


if __name__ == "__main__":
    main()
