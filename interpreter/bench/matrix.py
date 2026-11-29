#!/usr/bin/env python3
"""An array of arrays measured (choice 2399): a product of matrices (i, k, j, every item of the
result summed after each round) and a stencil of five points, each written four ways in SG and
once each in Zig and C, at N = 64, 256 and 512, and the best of five runs of each:

- SG, `double[N][N]`, an array of arrays on the stack of `main`;
- SG, `List<List<double>>`, a list of rows;
- SG, one `List<double>` of N * N items, read at `i * N + j`;
- Zig, `[N][N]f64`, global, built `-O ReleaseFast` (the rival, choice 2389);
- C, `double[N][N]`, `static`, built `-O2 -ffp-contract=off` (the ceiling).

Every version does the same work, in the same order, and prints the same sum, which is compared.
SG is built with `sg build --release`. Run from the `interpreter` folder:

    python3 bench/matrix.py               every case
    python3 bench/matrix.py --runs 1      one run of each, for a quick look
"""

import argparse
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
SIZES = (64, 256, 512)
MATMUL_REPS = {64: 3000, 256: 40, 512: 5}
STENCIL_REPS = {64: 60000, 256: 3000, 512: 800}
KINDS = ("array", "lists", "flat", "zig", "c")
# No program here takes more than a second on the machines measured; past this one has hung.
LIMIT = 120

def sg_matmul(kind, n, reps):
    if kind == "array":
        decl = "\n".join(f"    var {x} = double[N][N]" for x in "abc")
        at = lambda x, i, j: f"{x}[{i}][{j}]"
    elif kind == "lists":
        decl = "\n".join(f"    var {x} = List<List<double>>()\n    for _ in 0..N {{\n        {x}.add(List<double>.repeat(0.0, N))\n    }}" for x in "abc")
        at = lambda x, i, j: f"{x}[{i}][{j}]"
    else:
        decl = "\n".join(f"    var {x} = List<double>.repeat(0.0, N * N)" for x in "abc")
        at = lambda x, i, j: f"{x}[{i} * N + {j}]"
    return f"""const int N = {n}
const int Reps = {reps}

void main() {{
{decl}
    for i in 0..N {{
        for j in 0..N {{
            {at('a','i','j')} = (double)((i * 7 + j * 3) % 11)
            {at('b','i','j')} = (double)((i * 5 + j) % 13)
        }}
    }}
    double total = 0
    for r in 0..Reps {{
        for i in 0..N {{
            for j in 0..N {{
                {at('c','i','j')} = (double)r
            }}
        }}
        for i in 0..N {{
            for k in 0..N {{
                var aik = {at('a','i','k')}
                for j in 0..N {{
                    {at('c','i','j')} += aik * {at('b','k','j')}
                }}
            }}
        }}
        for i in 0..N {{
            for j in 0..N {{
                total += {at('c','i','j')}
            }}
        }}
    }}
    print(total)
}}
"""

def sg_stencil(kind, n, reps):
    if kind == "array":
        decl = "\n".join(f"    var {x} = double[N][N]" for x in "uv")
        at = lambda x, i, j: f"{x}[{i}][{j}]"
    elif kind == "lists":
        decl = "\n".join(f"    var {x} = List<List<double>>()\n    for _ in 0..N {{\n        {x}.add(List<double>.repeat(0.0, N))\n    }}" for x in "uv")
        at = lambda x, i, j: f"{x}[{i}][{j}]"
    else:
        decl = "\n".join(f"    var {x} = List<double>.repeat(0.0, N * N)" for x in "uv")
        at = lambda x, i, j: f"{x}[({i}) * N + {j}]"
    def sweep(src, dst):
        return f"""        for i in 1..N - 1 {{
            for j in 1..N - 1 {{
                {at(dst,'i','j')} = 0.25 * ({at(src,'i - 1','j')} + {at(src,'i + 1','j')} + {at(src,'i','j - 1')} + {at(src,'i','j + 1')})
            }}
        }}"""
    return f"""const int N = {n}
const int Reps = {reps}

void main() {{
{decl}
    for i in 0..N {{
        {at('u','i','0')} = 100.0
        {at('v','i','0')} = 100.0
        {at('u','0','i')} = (double)(i % 7)
        {at('v','0','i')} = (double)(i % 7)
    }}
    for _ in 0..Reps / 2 {{
{sweep('u','v')}
{sweep('v','u')}
    }}
    double total = 0
    for i in 0..N {{
        for j in 0..N {{
            total += {at('u','i','j')}
        }}
    }}
    print(total)
}}
"""

def zig_matmul(n, reps):
    return f"""const std = @import("std");
const N = {n};
const Reps = {reps};
var a: [N][N]f64 = undefined;
var b: [N][N]f64 = undefined;
var c: [N][N]f64 = undefined;

pub fn main() void {{
    for (0..N) |i| {{
        for (0..N) |j| {{
            a[i][j] = @floatFromInt((i * 7 + j * 3) % 11);
            b[i][j] = @floatFromInt((i * 5 + j) % 13);
        }}
    }}
    var total: f64 = 0;
    for (0..Reps) |r| {{
        for (0..N) |i| {{
            for (0..N) |j| c[i][j] = @floatFromInt(r);
        }}
        for (0..N) |i| {{
            for (0..N) |k| {{
                const aik = a[i][k];
                for (0..N) |j| c[i][j] += aik * b[k][j];
            }}
        }}
        for (0..N) |i| {{
            for (0..N) |j| total += c[i][j];
        }}
    }}
    std.debug.print("{{d}}\\n", .{{total}});
}}
"""

def zig_stencil(n, reps):
    return f"""const std = @import("std");
const N = {n};
const Reps = {reps};
var u: [N][N]f64 = std.mem.zeroes([N][N]f64);
var v: [N][N]f64 = std.mem.zeroes([N][N]f64);

fn sweep(src: *const [N][N]f64, dst: *[N][N]f64) void {{
    for (1..N - 1) |i| {{
        for (1..N - 1) |j| {{
            dst[i][j] = 0.25 * (src[i - 1][j] + src[i + 1][j] + src[i][j - 1] + src[i][j + 1]);
        }}
    }}
}}

pub fn main() void {{
    for (0..N) |i| {{
        u[i][0] = 100.0;
        v[i][0] = 100.0;
        u[0][i] = @floatFromInt(i % 7);
        v[0][i] = @floatFromInt(i % 7);
    }}
    for (0..Reps / 2) |_| {{
        sweep(&u, &v);
        sweep(&v, &u);
    }}
    var total: f64 = 0;
    for (0..N) |i| {{
        for (0..N) |j| total += u[i][j];
    }}
    std.debug.print("{{d}}\\n", .{{total}});
}}
"""

def c_matmul(n, reps):
    return f"""#include <stdio.h>
#define N {n}
#define REPS {reps}
int main(void) {{
    static double a[N][N], b[N][N], c[N][N];
    for (int i = 0; i < N; i++)
        for (int j = 0; j < N; j++) {{
            a[i][j] = (double)((i * 7 + j * 3) % 11);
            b[i][j] = (double)((i * 5 + j) % 13);
        }}
    double total = 0;
    for (int r = 0; r < REPS; r++) {{
        for (int i = 0; i < N; i++)
            for (int j = 0; j < N; j++) c[i][j] = (double)r;
        for (int i = 0; i < N; i++)
            for (int k = 0; k < N; k++) {{
                double aik = a[i][k];
                for (int j = 0; j < N; j++) c[i][j] += aik * b[k][j];
            }}
        for (int i = 0; i < N; i++)
            for (int j = 0; j < N; j++) total += c[i][j];
    }}
    printf("%.17g\\n", total);
    return 0;
}}
"""

def c_stencil(n, reps):
    return f"""#include <stdio.h>
#define N {n}
#define REPS {reps}
static void sweep(double (*src)[N], double (*dst)[N]) {{
    for (int i = 1; i < N - 1; i++)
        for (int j = 1; j < N - 1; j++)
            dst[i][j] = 0.25 * (src[i - 1][j] + src[i + 1][j] + src[i][j - 1] + src[i][j + 1]);
}}
int main(void) {{
    static double u[N][N], v[N][N];
    for (int i = 0; i < N; i++) {{
        u[i][0] = 100.0; v[i][0] = 100.0;
        u[0][i] = (double)(i % 7); v[0][i] = (double)(i % 7);
    }}
    for (int r = 0; r < REPS / 2; r++) {{ sweep(u, v); sweep(v, u); }}
    double total = 0;
    for (int i = 0; i < N; i++)
        for (int j = 0; j < N; j++) total += u[i][j];
    printf("%.17g\\n", total);
    return 0;
}}
"""


def write(work):
    for n in SIZES:
        for kind in ("array", "lists", "flat"):
            (work / f"matmul_{kind}_{n}.sg").write_text(sg_matmul(kind, n, MATMUL_REPS[n]))
            (work / f"stencil_{kind}_{n}.sg").write_text(sg_stencil(kind, n, STENCIL_REPS[n]))
        (work / f"matmul_zig_{n}.zig").write_text(zig_matmul(n, MATMUL_REPS[n]))
        (work / f"stencil_zig_{n}.zig").write_text(zig_stencil(n, STENCIL_REPS[n]))
        (work / f"matmul_c_{n}.c").write_text(c_matmul(n, MATMUL_REPS[n]))
        (work / f"stencil_c_{n}.c").write_text(c_stencil(n, STENCIL_REPS[n]))


def build(work, sg):
    for source in sorted(work.iterdir()):
        out = work / source.stem
        if source.suffix == ".sg":
            command = [str(sg), "build", str(source), "--release", "-o", str(out)]
        elif source.suffix == ".zig":
            command = ["zig", "build-exe", str(source), "-O", "ReleaseFast", f"-femit-bin={out}"]
        elif source.suffix == ".c":
            command = ["cc", "-std=c11", "-O2", "-ffp-contract=off", str(source), "-o", str(out)]
        else:
            continue
        subprocess.run(command, cwd=work, check=True, timeout=600, stdout=subprocess.DEVNULL)


def best(exe, runs):
    fastest, said = None, None
    for _ in range(runs):
        start = time.perf_counter()
        ran = subprocess.run([str(exe)], capture_output=True, text=True, timeout=LIMIT, check=True)
        took = time.perf_counter() - start
        fastest = took if fastest is None else min(fastest, took)
        said = (ran.stdout + ran.stderr).strip()
    return fastest, said


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5)
    args = parser.parse_args()
    if shutil.which("zig") is None:
        sys.exit("zig is not on the PATH")
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=ROOT, check=True)
    sg = ROOT / "target" / "release" / "sg"
    with tempfile.TemporaryDirectory(prefix="sg-matrix-") as folder:
        work = pathlib.Path(folder)
        write(work)
        build(work, sg)
        print("| Case | N | SG `double[N][N]` | SG `List<List<double>>` | SG flat `List<double>` | Zig `[N][N]f64` | C `double[N][N]` |")
        print("|---|---|---|---|---|---|---|")
        for bench in ("matmul", "stencil"):
            for n in SIZES:
                times, sums = {}, set()
                for kind in KINDS:
                    times[kind], said = best(work / f"{bench}_{kind}_{n}", args.runs)
                    sums.add(float(said))
                if len(sums) != 1:
                    sys.exit(f"{bench} {n}: the versions print different sums: {sums}")
                print(f"| {bench} | {n} | " + " | ".join(f"{times[kind] * 1000:.0f} ms" for kind in KINDS) + " |", flush=True)


if __name__ == "__main__":
    main()
