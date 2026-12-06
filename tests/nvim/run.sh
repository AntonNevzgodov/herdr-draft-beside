#!/usr/bin/env bash
# Runs the Neovim client's interaction tests headless: the modeless editing
# layer on its own (nvim/lua/modeless only), then the draft client
# (nvim/init.lua) on top of it.
# Usage: tests/nvim/run.sh [modeless|draft]   (exit status non-zero on any failure)
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
nvim_dir="$(cd "$here/../../skills/draft-beside/nvim" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# No user config, shada, swap, log or state outside the temp dir
export NVIM_LOG_FILE=/dev/null XDG_STATE_HOME="$tmp/state" XDG_DATA_HOME="$tmp/data" \
  XDG_CACHE_HOME="$tmp/cache" XDG_CONFIG_HOME="$tmp/config" TEST_TMP="$tmp"
# The calling agent's own session must not leak into the client or bridge.sh
unset HERDR_ENV HERDR_PANE_ID HERDR_TAB_ID HERDR_WORKSPACE_ID HERDR_SOCKET_PATH HERDR_BIN_PATH \
  CODEX_THREAD_ID CLAUDE_PLUGIN_ROOT CLAUDE_PLUGIN_DATA DRAFT_AGENT_PANE DRAFT_FILE
# The draft client starts beside Claude, as open-draft.sh tells it; herdr is
# the tests' fake one (tests/fake-herdr), answering from $FAKE_HERDR_DIR
export DRAFT_AGENT_KIND=claude FAKE_HERDR_DIR="$tmp/herdr"
export PATH="$here/../fake-herdr:$PATH"
mkdir -p "$FAKE_HERDR_DIR"

status=0
# suite <name> <nvim args…>: Neovim's own output goes to a log, shown only
# when the suite didn't finish
suite() {
  local name=$1
  shift
  export TEST_RESULTS="$tmp/$name.results"
  : >"$TEST_RESULTS"
  nvim --headless --clean -n -i NONE "$@" >"$tmp/$name.log" 2>&1
  local code=$?
  cat "$TEST_RESULTS"
  if ((code != 0)); then
    status=1
    if ! grep -q ' passed, ' "$TEST_RESULTS"; then
      echo "Neovim exited with $code:"
      cat "$tmp/$name.log"
    fi
  fi
  echo
}

# With a suite name (modeless or draft) only that suite runs
only="${1:-}"
[[ -z "$only" || "$only" == modeless ]] && suite modeless -u NONE --cmd "set rtp^=$(printf '%q' "$nvim_dir")" -c "luafile $here/modeless_spec.lua"
[[ -z "$only" || "$only" == draft ]] && suite draft -u "$nvim_dir/init.lua" -c "luafile $here/draft_spec.lua"

if ((status == 0)); then echo "all tests passed"; else echo "TESTS FAILED"; fi
exit $status
