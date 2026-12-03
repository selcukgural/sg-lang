#!/usr/bin/env bash
# Fuzzes an official package compiled, in the container, without the network (choice 2679):
#   fuzz/compiled.sh json 3600      # the package (a folder of fuzz/compiled) and how many seconds
# `sg` is built from the repository, and the program `fuzz/compiled/<package>/harness.sg` with it, as a
# library under libFuzzer's counters and the address and undefined-behaviour sanitizers (a debug build,
# whose overflow is a panic, at -O1); `driver.c` gives it the input. The repository is given
# read-only and copied in. The corpus and what is found stay in the volume `sg-fuzz-data`:
# /data/corpus/compiled-<package> and /data/artifacts/compiled-<package>. The first run starts the
# corpus from what fuzz/compiled/<package>/seeds.sh writes. JOBS sets how many run at once (6).
set -euo pipefail
package=${1:?the package: json, encoding, unicode, commandline or http}
seconds=${2:-3600}
jobs=${JOBS:-6}
cd "$(dirname "$0")/.."
[ -f "fuzz/compiled/$package/harness.sg" ] || { echo "no fuzz/compiled/$package/harness.sg" >&2; exit 2; }
podman volume exists sg-fuzz-data || podman volume create sg-fuzz-data >/dev/null
# `http` opens a connection on 127.0.0.1 for each input: the container's own network takes back the
# ports of the connections that ended at once, and has more of them.
exec podman run --rm --network none --sysctl net.ipv4.tcp_tw_reuse=1 --sysctl net.ipv4.ip_local_port_range="1024 65000" \
  -v "$PWD":/src:ro -v sg-fuzz-data:/data \
  -e PACKAGE="$package" -e SECONDS_="$seconds" -e JOBS="$jobs" localhost/sg-fuzz bash -c '
set -euo pipefail
mkdir -p ~/work && cd /src
# tar ends with 1 when a file changed while it was read, which is no reason to stop; 2 is.
{ tar --exclude=./.git --exclude=./interpreter/target --exclude=./fuzz/target --exclude=./graphify-out --exclude=./trials/target -cf - . || [ $? -eq 1 ]; } | tar -xf - -C ~/work
cd ~/work/interpreter
CARGO_TARGET_DIR=/data/target-sg cargo build --release --quiet
sg=/data/target-sg/release/sg
built=~/built && mkdir -p "$built"
cd ~/work/fuzz/compiled
CC=clang "$sg" build "$PACKAGE/harness.sg" --library -o "$built/libharness.a" -- \
  -fsanitize=fuzzer-no-link,address,undefined -fno-sanitize-recover=undefined -O1 -g >/dev/null
# The check of the undefined-behaviour sanitizer on a product of two `long`s calls `__muloti4`, which
# is in the built-ins of compiler-rt, not in libgcc.
clang -fsanitize=fuzzer,address,undefined -rtlib=compiler-rt -g driver.c "$built/libharness.a" -lm -pthread -o "$built/fuzz"
corpus=/data/corpus/compiled-$PACKAGE
mkdir -p "$corpus" /data/artifacts/compiled-$PACKAGE
if [ -z "$(ls -A "$corpus")" ]; then
  bash "$PACKAGE/seeds.sh" ~/work "$corpus"
fi
cd "$built"
LSAN_OPTIONS=suppressions=$HOME/work/fuzz/compiled/lsan.supp ./fuzz "$corpus" -timeout=10 -rss_limit_mb=2048 -max_len=65536 -fork="$JOBS" \
  -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 -max_total_time="$SECONDS_" \
  -artifact_prefix=/data/artifacts/compiled-$PACKAGE/ -print_final_stats=1
'
