# The first corpus of `unicode` compiled: the test programs of the package, which hold texts in and
# out of each form, and the lines of the README of the repository.
#   bash seeds.sh <repository> <corpus>
set -euo pipefail
i=0
for file in "$1"/packages/unicode/tests/*.sg "$1"/README.md; do
  i=$((i + 1)); head -c 4096 "$file" > "$2/seed-$i"
done
printf 'e\xcc\x81 \xc3\xa9 \xef\xac\x81 \xc2\xb2 \xef\xbc\xa1 \xea\xb0\x80 \xe1\x84\x80\xe1\x85\xa1' > "$2/seed-marks"
