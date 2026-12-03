#!/usr/bin/env bash
# Runs one fuzz target in the container, without the network (choices 1350-1355):
#   fuzz/run.sh check 10800      # the target (parse, check, examine, regex, inflate, zip, lsp, project or fmt) and how many seconds
# The repository is given read-only and copied in. The corpus and what is found stay in the
# volume `sg-fuzz-data`: the corpus of each target in /data/corpus/<target>, the inputs that
# fail in /data/artifacts/<target>. The first run starts the corpus from the programs of
# `interpreter/tests/cases` and `interpreter/examples`, or, for `regex`, from the patterns of
# RE2's search tests, each with a line break after it, or, for `inflate`, from those programs
# compressed by gzip, each after the byte that says gzip, or, for `zip`, from the archives of
# `packages/compression/tests/zip-suite`, or, for `lsp`, from those programs each opened in a session of an
# editor (`lsp-seeds.pl`), or, for `project`, from the `sg.project` files of the repository and lines of a
# lock, or, for `fmt`, from the cases of `interpreter/tests/fmt`, each after its `sg.format` and a NUL
# byte, and the programs. JOBS sets how many run at once (6). It runs as the user
# `sg` of the image; a volume made when it ran as root is given to `sg` once:
#   podman run --rm --user root -v sg-fuzz-data:/data localhost/sg-fuzz chown -R sg:sg /data
set -euo pipefail
target=${1:?the target: parse, check, examine, regex, inflate, zip, lsp, project or fmt}
seconds=${2:-3600}
jobs=${JOBS:-6}
case $target in parse|check|examine|regex|inflate|zip|lsp|project|fmt) ;; *) echo "the target is parse, check, examine, regex, inflate, zip, lsp, project or fmt" >&2; exit 2 ;; esac
cd "$(dirname "$0")/.."
podman volume exists sg-fuzz-data || podman volume create sg-fuzz-data >/dev/null
exec podman run --rm --network none -v "$PWD":/src:ro -v sg-fuzz-data:/data \
  -e TARGET="$target" -e SECONDS_="$seconds" -e JOBS="$jobs" localhost/sg-fuzz bash -c '
set -euo pipefail
mkdir -p ~/work && cd /src
# tar ends with 1 when a file changed while it was read (git and editors touch the repository
# meanwhile), which is no reason to stop; 2 is.
{ tar --exclude=./.git --exclude=./interpreter/target --exclude=./fuzz/target --exclude=./graphify-out --exclude=./trials/target -cf - . || [ $? -eq 1 ]; } | tar -xf - -C ~/work
corpus=/data/corpus/$TARGET
mkdir -p "$corpus" /data/artifacts/$TARGET
if [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = regex ]; then
  i=0
  while IFS= read -r line; do i=$((i + 1)); printf "%s\nabc 123 aaa\n" "${line:1:${#line}-2}" > "$corpus/seed-$i"; done \
    < <(grep "^\"" ~/work/packages/regex/tests/regex-suite/re2-search.txt)
elif [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = inflate ]; then
  i=0
  while IFS= read -r -d "" file; do i=$((i + 1)); { printf "\\002"; gzip -9c "$file"; } > "$corpus/seed-$i"; done \
    < <(find ~/work/interpreter/tests/cases -name "ok_*.sg" -size -8k -print0)
elif [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = zip ]; then
  cp ~/work/packages/compression/tests/zip-suite/go/*.zip ~/work/packages/compression/tests/zip-suite/made/*.zip \
    ~/work/packages/compression/tests/zip-suite/others/*.zip "$corpus/"
elif [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = lsp ]; then
  find ~/work/interpreter/tests/cases ~/work/interpreter/examples -name "*.sg" -size -16k -print0 | xargs -0 perl ~/work/fuzz/lsp-seeds.pl "$corpus"
elif [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = project ]; then
  i=0
  while IFS= read -r -d "" file; do i=$((i + 1)); cp "$file" "$corpus/seed-$i"; done \
    < <(find ~/work -name sg.project -print0)
  sum=sha256-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
  printf "// Written by \`sg\`.\nsg-lang.org/json 0.1.0 %s\nexample.com/a/b 2.10.3 %s unsafe c=z,m\n" $sum $sum > "$corpus/lock-1"
elif [ -z "$(ls -A "$corpus")" ] && [ "$TARGET" = fmt ]; then
  i=0
  for file in ~/work/interpreter/tests/fmt/*.sg; do
    i=$((i + 1)); { cat "${file%.sg}.format" 2>/dev/null || true; printf "\0"; cat "$file"; } > "$corpus/seed-$i"
  done
  while IFS= read -r -d "" file; do i=$((i + 1)); cp "$file" "$corpus/seed-$i.sg"; done \
    < <(find ~/work/interpreter/tests/cases ~/work/interpreter/examples -name "*.sg" -print0)
elif [ -z "$(ls -A "$corpus")" ]; then
  i=0
  while IFS= read -r -d "" file; do i=$((i + 1)); cp "$file" "$corpus/seed-$i.sg"; done \
    < <(find ~/work/interpreter/tests/cases ~/work/interpreter/examples -name "*.sg" -print0)
fi
cd ~/work/interpreter
CARGO_TARGET_DIR=/data/target cargo fuzz run --fuzz-dir ../fuzz --release --debug-assertions "$TARGET" "$corpus" -- \
  -dict=../fuzz/sg.dict -timeout=10 -rss_limit_mb=2048 -max_len=65536 -fork="$JOBS" \
  -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 -max_total_time="$SECONDS_" \
  -artifact_prefix=/data/artifacts/$TARGET/ -print_final_stats=1
'
