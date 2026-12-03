# The first corpus of `json` compiled: the parsing cases of JSONTestSuite and the JSON files of the
# tests of the package.  bash seeds.sh <repository> <corpus>
set -euo pipefail
cp "$1"/packages/json/tests/json-suite/test_parsing/*.json "$2"/
