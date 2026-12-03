#!/usr/bin/env bash
# Fuzzing for differences in the Linux container of the tests (choices 1361-1368), without the
# network:
#   fuzz/difference/run.sh 7200 [jobs] [first seed]
#   BORROW=1 fuzz/difference/run.sh 7200    the programs that borrow (stage 3, choice 1593)
# The repository is given read-only and copied in; `sg` and the generator are built there. What
# is found, with its seed, goes to the volume `sg-fuzz-data`, in /data/difference/<date>/found;
# the first programs the checker refused, in /data/difference/<date>/rejected. It runs as the user
# `sg` of the image; `fuzz/run.sh` says how a volume made when it ran as root is given to `sg`.
set -euo pipefail
seconds=${1:-7200}
kind=${BORROW:+--borrow}
jobs=${2:-6}
first=${3:-}
cd "$(dirname "$0")/../.."
podman volume exists sg-fuzz-data || podman volume create sg-fuzz-data >/dev/null
exec podman run --rm --network none -v "$PWD":/src:ro -v sg-fuzz-data:/data \
  -e SECONDS_="$seconds" -e JOBS="$jobs" -e FIRST="$first" -e KIND="$kind" localhost/sg-test bash -c '
set -euo pipefail
mkdir -p ~/work && cd /src
# tar ends with 1 when a file changed while it was read (git and editors touch the repository
# meanwhile), which is no reason to stop; 2 is.
{ tar --exclude=./.git --exclude=./interpreter/target --exclude=./fuzz/target --exclude=./fuzz/difference/target --exclude=./graphify-out --exclude=./trials/target -cf - . || [ $? -eq 1 ]; } | tar -xf - -C ~/work
cd ~/work/interpreter && cargo build --release --quiet
cd ~/work/fuzz/difference && cargo build --release --quiet
out=/data/difference/$(date +%Y%m%d-%H%M%S)
mkdir -p "$out"
SG=~/work/interpreter/target/release/sg CC=cc ./target/release/sg-difference $KIND run "$out" "$SECONDS_" "$JOBS" $FIRST
echo "results in $out"
'
