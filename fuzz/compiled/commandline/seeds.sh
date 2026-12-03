# The first corpus of `commandline` compiled: command lines a word a line, read and refused.
#   bash seeds.sh <repository> <corpus>
set -euo pipefail
i=0
for line in "in.txt" "-v\nin.txt\na\nb" "--level=3\nin.txt" "-l\n3\nin.txt" "-vl3\nin.txt" "--level\n" "--\n-v" "--help" "--version" "--nope\nx" "in.txt\n--\n--level"; do
  i=$((i + 1)); printf "%b" "$line" > "$2/seed-$i"
done
