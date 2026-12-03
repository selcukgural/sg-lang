#!/usr/bin/env bash
# Runs every fuzz target in turn, started by hand, at night (choice 2682):
#   fuzz/night.sh 28800          # the seconds for all of them, shared out evenly; JOBS=6 by default
#   fuzz/night.sh 3600 fmt json  # only the targets named
# The targets of `run.sh` (Rust, and the packages in the interpreter) and those of `compiled.sh`
# (the packages compiled) each run their share; what they keep stays in the volume `sg-fuzz-data`.
# Each run is given its share and half an hour more for building, and is stopped past that, with a
# line that says so. At the end it says, for each target, how many inputs that fail it holds and
# how many are new: read them in /data/artifacts/<target> (or compiled-<package>). A finding stays in
# the volume, not in the repository, until it is fixed (`README.md`).
set -uo pipefail
total=${1:?the seconds for all the targets}
shift
of_run=(parse check examine regex inflate zip lsp project fmt)
of_compiled=(json encoding unicode commandline http)
if [ $# -gt 0 ]; then targets=("$@"); else targets=("${of_run[@]}" "${of_compiled[@]}"); fi
cd "$(dirname "$0")/.."
share=$((total / ${#targets[@]}))
[ "$share" -ge 60 ] || { echo "less than a minute for each of ${#targets[@]} targets" >&2; exit 2; }
podman volume exists sg-fuzz-data || podman volume create sg-fuzz-data >/dev/null

folder_of() {
  case " ${of_compiled[*]} " in *" $1 "*) echo "compiled-$1" ;; *) echo "$1" ;; esac
}
# The inputs that crash, leak, take too long or too much memory; libFuzzer's `slow-unit-` files are
# not counted: a machine that stalls a while writes them for inputs that are not slow.
found() {
  podman run --rm -v sg-fuzz-data:/data localhost/sg-fuzz bash -c "ls /data/artifacts/$1 2>/dev/null | grep -cv '^slow-unit-'"
}

# What each target held before (an array by place, since the bash of macOS has no other kind).
before=()
for target in "${targets[@]}"; do
  before+=("$(found "$(folder_of "$target")")")
done
logs=$(mktemp -d "${TMPDIR:-/tmp}/sg-night.XXXXXX")
echo "$(date -u +%FT%TZ) ${#targets[@]} targets, $share seconds each; logs in $logs"
for target in "${targets[@]}"; do
  case " ${of_compiled[*]} " in
    *" $target "*) run=(fuzz/compiled.sh "$target" "$share") ;;
    *) run=(fuzz/run.sh "$target" "$share") ;;
  esac
  echo "$(date -u +%FT%TZ) $target"
  timeout $((share + 1800)) "${run[@]}" > "$logs/$target.log" 2>&1
  code=$?
  [ $code -eq 124 ] && echo "$(date -u +%FT%TZ) $target was stopped: it ran past its share and half an hour; the end of its log is $logs/$target.log"
  [ $code -ne 0 ] && [ $code -ne 124 ] && echo "$(date -u +%FT%TZ) $target ended with $code: $(tail -n 3 "$logs/$target.log" | tr '\n' ' ')"
done
echo "$(date -u +%FT%TZ) done; the inputs that fail each target (new since this run started):"
for at in "${!targets[@]}"; do
  folder=$(folder_of "${targets[$at]}")
  now=$(found "$folder")
  echo "  $folder: $now ($((now - ${before[$at]})) new)"
done
