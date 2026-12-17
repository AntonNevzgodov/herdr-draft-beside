# Checks for the shell specs. Each prints what was wanted and what came, and
# ends the test (its subshell) on a mismatch.

# eq <want> <got> <what>
eq() {
  if [[ "$1" != "$2" ]]; then
    printf '%s:\n  wanted: %q\n  got:    %q\n' "$3" "$1" "$2"
    exit 1
  fi
}

# has <needle> <haystack> <what>
has() {
  if [[ "$2" != *"$1"* ]]; then
    printf '%s: no %q in:\n%s\n' "$3" "$1" "$2"
    exit 1
  fi
}
