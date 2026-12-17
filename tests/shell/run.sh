#!/usr/bin/env bash
# Runs the shell specs (tests/shell/*_spec.sh): the skill's scripts and the
# plugin's manifests, against a temporary data folder.
# Each test is a function named test_<what it checks>, run in its own
# subshell with a fresh temp dir in $T, and fails on its first unmet check.
# Usage: tests/shell/run.sh [spec name, e.g. install]   (exit status non-zero on any failure)
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
export SKILL="$(cd "$here/../../skills/draft-beside" && pwd)"
export REPO="$(cd "$here/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

. "$here/lib.sh"

failed=0 passed=0
for spec in "$here"/${1:-*}_spec.sh; do
  echo "── $(basename "$spec" .sh) ──"
  # The spec's tests, in the order they're written
  tests="$(sed -n 's/^\(test_[a-z0-9_]*\)().*/\1/p' "$spec")"
  for t in $tests; do
    T="$tmp/$t"
    mkdir -p "$T/data"
    # A test's background processes end with it, whatever its outcome
    if out="$(
      trap 'kill $(jobs -p) 2>/dev/null' EXIT
      export T XDG_DATA_HOME="$T/data"
      . "$spec"
      "$t" 2>&1
    )"; then
      passed=$((passed + 1))
      echo "PASS ${t#test_}" | tr _ ' '
    else
      failed=$((failed + 1))
      echo "FAIL ${t#test_}" | tr _ ' '
      sed 's/^/     /' <<<"$out"
    fi
  done
done
echo "$passed passed, $failed failed"
((failed == 0))
