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

# lacks <word> <words> <what>: the word isn't among the space-separated words
lacks() {
  if [[ " $2 " == *" $1 "* ]]; then
    printf '%s: %q among %q\n' "$3" "$1" "$2"
    exit 1
  fi
}

# Waits up to four seconds for a file to hold a line (the watcher retries a
# pane without an agent every two)
wait_line() {
  local file="$1" line="$2" i
  for ((i = 0; i < 200; i++)); do
    grep -qxF -- "$line" "$file" 2>/dev/null && return 0
    sleep 0.02
  done
  printf 'no line %q in %s:\n%s\n' "$line" "$file" "$(cat "$file" 2>/dev/null)"
  exit 1
}

# The fake herdr's agent: set_agent <kind> <status> [starting], or none
set_agent() {
  echo "$*" >"$FAKE_HERDR_DIR/agent"
}
