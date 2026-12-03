# The first corpus of `encoding` compiled: texts each decoder reads, and some it refuses.
#   bash seeds.sh <repository> <corpus>
set -euo pipefail
i=0
for text in "" "00ff7F" "abc" "SGVsbG8sIHdvcmxkIQ==" "SGVsbG8sIHdvcmxkIQ" "-_-_" "a%20b%2Fc%zz" "%E2%82%AC" "Zg==" "Zm8=" "Zm9v" "=" "%"; do
  i=$((i + 1)); printf "%s" "$text" > "$2/seed-$i"
done
