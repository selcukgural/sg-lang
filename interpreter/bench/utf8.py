#!/usr/bin/env python3
"""The check of UTF-8 measured (choices 2421-2426): `string.fromUtf8` in SG against Zig's
`std.unicode.utf8ValidateSlice`, built `-O ReleaseFast` (the rival, choice 2389), on the same
bytes checked again and again, and the best of five runs of each. Three kinds of text, each a
piece said again until the size is reached and filled with spaces:

- log: `city=İzmir path=/menü/items status=200 ok`, ASCII with a character of two bytes now and then;
- Chinese: `日本語のテキストを検証する。速い 1 `, characters of three bytes with a little ASCII;
- ASCII: `GET /static/app.js HTTP/1.1 200 4021 bytes`.

At sizes from a short line (20 bytes, where every kind is the spaces alone, and 48, which holds
the log's piece and the ASCII one) to 64 MB, about a gigabyte checked in each run. Both programs
count the checks that found text, which must be all of them. SG is built with `sg build
--release`; `--scalar` adds SG built with `-DSG_UTF8_SCALAR`, which checks a byte at a time as a
program without the vector instructions does. Run from the `interpreter` folder:

    python3 bench/utf8.py                 every case
    python3 bench/utf8.py --runs 1        one run of each, for a quick look
    python3 bench/utf8.py --zig u8        a Zig program built elsewhere (`--emit` writes its source)
"""

import argparse
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
SIZES = ((20, 50_000_000), (48, 20_000_000), (64, 16_000_000), (128, 8_000_000), (200, 5_000_000),
         (4096, 250_000), (1_048_576, 1000), (67_108_864, 16))
KINDS = ("log", "cjk", "ascii")
# Each run checks about a gigabyte, under a second on the machines measured; past this one has hung.
LIMIT = 120

PIECES = """    var piece = "city=İzmir path=/menü/items status=200 ok\\n"
    if kind == "cjk" {
        piece = "日本語のテキストを検証する。速い 1 "
    } else if kind == "ascii" {
        piece = "GET /static/app.js HTTP/1.1 200 4021 bytes\\n"
    }"""

SG = f"""bool valid(read byte[] data) {{
    return string.fromUtf8(data) is Ok(_)
}}

List<byte> make(read string kind, nint size) {{
{PIECES}
    var out = List<byte>.withCapacity(size)
    while out.length() + piece.asBytes().length() <= size {{
        out.addAll(piece.asBytes())
    }}
    while out.length() < size {{
        out.add(0x20)
    }}
    return out
}}

void main(List<string> args) {{
    var data = make(read args[0], (nint)(long.parse(args[1]) ?? 0))
    long reps = long.parse(args[2]) ?? 1
    long ok = 0
    var start = Instant.now()
    for _ in 0..reps {{
        if valid(read data) {{
            ok += 1
        }}
    }}
    double seconds = start.elapsed().totalSeconds()
    print($"{{ok}} {{(double)data.length() * (double)reps / 1e9 / seconds}}")
}}
"""

ZIG = """const std = @import("std");

fn now() f64 {
    var t: std.c.timespec = undefined;
    _ = std.c.clock_gettime(std.c.CLOCK.MONOTONIC, &t);
    return @as(f64, @floatFromInt(t.sec)) + @as(f64, @floatFromInt(t.nsec)) / 1e9;
}

pub fn main(init: std.process.Init) !void {
    const arena = init.arena.allocator();
    const args = try init.minimal.args.toSlice(arena);
    const size = try std.fmt.parseInt(usize, args[2], 10);
    const reps = try std.fmt.parseInt(usize, args[3], 10);
    var piece: []const u8 = "city=\\xc4\\xb0zmir path=/men\\xc3\\xbc/items status=200 ok\\n";
    if (std.mem.eql(u8, args[1], "cjk")) piece = "日本語のテキストを検証する。速い 1 ";
    if (std.mem.eql(u8, args[1], "ascii")) piece = "GET /static/app.js HTTP/1.1 200 4021 bytes\\n";
    const data = try arena.alloc(u8, size);
    var n: usize = 0;
    while (n + piece.len <= size) : (n += piece.len) @memcpy(data[n .. n + piece.len], piece);
    while (n < size) : (n += 1) data[n] = ' ';
    var ok: usize = 0;
    const a = now();
    for (0..reps) |_| {
        std.mem.doNotOptimizeAway(data.ptr);
        if (std.unicode.utf8ValidateSlice(data)) ok += 1;
    }
    const s = now() - a;
    var buffer: [64]u8 = undefined;
    const line = try std.fmt.bufPrint(&buffer, "{d} {d}\\n", .{ ok, @as(f64, @floatFromInt(size * reps)) / 1e9 / s });
    _ = std.c.write(1, line.ptr, line.len);
}
"""


def run(command, cwd):
    done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, timeout=LIMIT)
    if done.returncode != 0:
        sys.exit(f"{' '.join(map(str, command))} failed:\n{done.stderr}")
    return done.stdout


def best(exe, kind, size, reps, runs):
    top = 0.0
    for _ in range(runs):
        ok, rate = run([str(exe), kind, str(size), str(reps)], exe.parent).split()
        if int(ok) != reps:
            sys.exit(f"{exe.name} {kind} {size}: {ok} of {reps} checks found text")
        top = max(top, float(rate))
    return top


def main():
    parser = argparse.ArgumentParser(description="The check of UTF-8 against Zig")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--sg", default=str(ROOT / "target" / "release" / "sg"))
    parser.add_argument("--zig", help="a Zig program built elsewhere, in place of building one")
    parser.add_argument("--scalar", action="store_true", help="also SG built with -DSG_UTF8_SCALAR")
    parser.add_argument("--emit", help="write the Zig program's source here and stop")
    args = parser.parse_args()
    if args.emit:
        pathlib.Path(args.emit).write_text(ZIG)
        return
    with tempfile.TemporaryDirectory() as folder:
        work = pathlib.Path(folder)
        (work / "u8.sg").write_text(SG)
        run([args.sg, "build", "u8.sg", "--release", "-o", "sg"], work)
        programs = [("SG", work / "sg")]
        if args.scalar:
            run([args.sg, "build", "u8.sg", "--release", "-o", "scalar", "--", "-DSG_UTF8_SCALAR"], work)
            programs.append(("SG, a byte at a time", work / "scalar"))
        if args.zig:
            programs.append(("Zig", pathlib.Path(args.zig).resolve()))
        else:
            if shutil.which("zig") is None:
                sys.exit("zig is not on the PATH; build the program of --emit elsewhere and give it with --zig")
            (work / "u8.zig").write_text(ZIG)
            run(["zig", "build-exe", "u8.zig", "-O", "ReleaseFast", "-lc", "-femit-bin=zig"], work)
            programs.append(("Zig", work / "zig"))
        print("| Bytes | Text | " + " | ".join(name for name, _ in programs) + " |")
        print("|---:|---|" + "---:|" * len(programs))
        names = {"log": "log", "cjk": "Chinese", "ascii": "ASCII"}
        for size, reps in SIZES:
            for kind in KINDS:
                # Below the length of its piece every kind is spaces: the case is said once.
                if size < 64 and kind == "cjk" or size < 48 and kind == "log":
                    continue
                rates = [best(exe, kind, size, reps, args.runs) for _, exe in programs]
                print(f"| {size:,} | {names[kind]} | " + " | ".join(f"{r:.2f}" for r in rates) + " |", flush=True)


if __name__ == "__main__":
    main()
