#!/usr/bin/env bash
# The editor's only link to Claude's pane. Editors run it as a process and
# read its output, so they need no herdr knowledge of their own.
#
# Usage:
#   bridge.sh send <agent-pane> <message>
#       Sends the message to Claude as a prompt. Exit codes:
#         0 sent
#         3 Claude is waiting on a prompt in its pane (permission dialog): retry later
#         4 Claude is not ready yet (starting up): retry later
#         5 no agent in that pane
#         1 any other error
#       On failure, stderr has one line: "<code>: <message>".
#   bridge.sh watch <agent-pane>
#       Prints Claude's status (idle, working, blocked, done, unknown), one
#       line now and one per change, until killed. Keeps retrying while the
#       agent or herdr is unavailable.
set -uo pipefail

cmd="${1:?usage: bridge.sh send|watch <agent-pane> ...}"
pane="${2:?usage: bridge.sh send|watch <agent-pane> ...}"
herdr="$(command -v herdr || echo "${HERDR_BIN_PATH:-herdr}")"

fail() {
  local code="$1" message="$2"
  echo "$code: $message" >&2
  case "$code" in
    agent_blocked) exit 3 ;;
    agent_not_ready | agent_pane_busy) exit 4 ;;
    agent_not_found | pane_not_found) exit 5 ;;
    *) exit 1 ;;
  esac
}

case "$cmd" in
  send)
    message="${3:?usage: bridge.sh send <agent-pane> <message>}"
    # Checked before sending: a prompt must never be typed into a dialog
    got="$("$herdr" agent get "$pane" 2>&1)"
    code="$(jq -r '.error.code // empty' <<<"$got" 2>/dev/null)"
    [[ -z "$code" ]] || fail "$code" "$(jq -r '.error.message' <<<"$got")"
    [[ "$(jq -r '.result.agent.agent_status' <<<"$got")" != blocked ]] ||
      fail agent_blocked "Claude is waiting on a prompt in its pane"
    [[ "$(jq -r '.result.agent.launch_pending // empty' <<<"$got")" == "" ]] ||
      fail agent_not_ready "Claude is still starting"
    out="$("$herdr" agent prompt "$pane" "$message" 2>&1)" && exit 0
    code="$(jq -r '.error.code // empty' <<<"$out" 2>/dev/null)"
    fail "${code:-error}" "$(jq -r '.error.message // empty' <<<"$out" 2>/dev/null || echo "$out")"
    ;;
  watch)
    # Each wait returns as soon as the status is any other than the last one
    # printed; with nothing printed yet it returns the current status at once.
    # The wait runs as a tracked child so stopping the watcher stops it too.
    out="$(mktemp)"
    child=""
    trap 'kill $child 2>/dev/null; rm -f "$out"; exit 0' TERM INT HUP
    last=""
    while :; do
      args=()
      for s in idle working blocked done unknown; do
        [[ "$s" == "$last" ]] || args+=(--until "$s")
      done
      "$herdr" agent wait "$pane" "${args[@]}" >"$out" 2>/dev/null &
      child=$!
      wait "$child"
      child=""
      status="$(jq -r '.result.agent.agent_status // empty' "$out" 2>/dev/null)"
      if [[ -z "$status" ]]; then
        sleep 2
        continue
      fi
      if [[ "$status" == "$last" ]]; then
        sleep 0.2
        continue
      fi
      echo "$status"
      last="$status"
    done
    ;;
  *)
    echo "usage: bridge.sh send|watch <agent-pane> ..." >&2
    exit 2
    ;;
esac
