#!/usr/bin/env bash
# Whether a change needs the tests of `linux.yml` and `windows.yml` (choices 2666 and 2673): reads the
# names of the files it changes, one to a line, and prints `true` or `false`. A change of only what
# describes the language (the site, the design notes, the measurements, the brand) runs nothing: no
# test reads it. What tests read stays in: `benchmarks/library.md`, and the pages of `website/words/`
# and of the library, which `src/help/` must match (`tests/cli.rs`, `tests/members.rs`). Neither does
# a change of only the programs of Rust the trials are measured against (a folder `rust`, which every
# test that walks the folders passes over, and the server of hyper of the conformance of HTTP) or of
# the images of podman (`Containerfile`, which the
# workflows do not use): most of Dependabot's updates are those. The editors stay in: `linux.yml`
# tests the extensions and the grammar.
#   git diff --name-only HEAD^1 HEAD | .github/needs-tests.sh
set -euo pipefail
needs=false
while IFS= read -r name; do
  case "$name" in
    website/words/*|benchmarks/library.md) needs=true ;;
    website/docs/library/*/*) ;;
    website/docs/library/*.md) needs=true ;;
    design/*|website/*|benchmarks/*|brand/*|topics/*|sources/*) ;;
    README.md|SECURITY.md|LICENSE-*|funding.json) ;;
    */rust/*|trials/server/http/conformance/hyper/*|*/Containerfile) ;;
    *) needs=true ;;
  esac
done
echo "$needs"
