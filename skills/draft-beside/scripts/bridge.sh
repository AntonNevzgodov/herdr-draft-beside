#!/usr/bin/env bash
# The editor's only link to the agent's pane (Claude Code, Codex, any agent
# herdr recognises). Editors run it as a process and read its output, so they
# need no herdr knowledge of their own.
#
# Usage:
#   bridge.sh send <agent-pane> <message>
#       Sends the message to the agent as a prompt. Exit codes:
#         0 sent
#         3 the agent is waiting on a prompt in its pane (permission dialog): retry later
#         4 the agent is not ready yet (starting up): retry later
#         5 no agent in that pane
#         1 any other error
#       On failure, stderr has one line: "<code>: <message>".
#   bridge.sh agent <agent-pane>
#       Prints the kind of agent in that pane, as herdr names it ("claude",
#       "codex"). Fails like send.
#   bridge.sh watch <agent-pane>
#       Prints the agent's status (idle, working, blocked, done, unknown), one
#       line now and one per change, until killed. Before the first status, and
#       whenever another kind of agent takes over the pane, a line
#       "agent <kind>" comes first. Keeps retrying while the agent or herdr is
#       unavailable.
set -uo pipefail

cmd="${1:?usage: bridge.sh send|agent|watch <agent-pane> ...}"
pane="${2:?usage: bridge.sh send|agent|watch <agent-pane> ...}"
herdr="$(command -v herdr || echo "${HERDR_BIN_PATH:-herdr}")"
. "$(dirname "$0")/agents.sh"

# A string field of herdr's reply, which is one line of JSON. Read without jq,
# because the setup screen sends through here before jq is installed. A match
# can't start inside another string, where every quote is escaped.
field() {
  sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" <<<"$2"
}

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

# herdr's view of the pane's agent, in `got`; fails on herdr's error
agent_get() {
  local code
  got="$("$herdr" agent get "$pane" 2>&1)"
  code="$(field code "$got")"
  [[ -z "$code" ]] || fail "$code" "$(field message "$got")"
}

case "$cmd" in
  send)
    message="${3:?usage: bridge.sh send <agent-pane> <message>}"
    # Checked before sending: a prompt must never be typed into a dialog
    agent_get
    name="$(agent_name "$(agent_kind_of "$got")")"
    [[ "$(field agent_status "$got")" != blocked ]] ||
      fail agent_blocked "$name is waiting on a prompt in its pane"
    # Present (and neither null nor false) only while the agent starts up
    if [[ "$got" == *'"launch_pending":'* && "$got" != *'"launch_pending":null'* && "$got" != *'"launch_pending":false'* ]]; then
      fail agent_not_ready "$name is still starting"
    fi
    out="$("$herdr" agent prompt "$pane" "$message" 2>&1)" && exit 0
    code="$(field code "$out")" detail="$(field message "$out")"
    fail "${code:-error}" "${detail:-$out}"
    ;;
  agent)
    agent_get
    kind="$(agent_kind_of "$got")"
    [[ -n "$kind" ]] || fail agent_not_found "no agent in pane $pane"
    echo "$kind"
    ;;
  watch)
    # Each wait returns as soon as the status is any other than the last one
    # printed; with nothing printed yet it returns the current status at once.
    # The wait runs as a tracked child so stopping the watcher stops it too.
    # Another agent taking over the pane shows on the next status change.
    out="$(mktemp)"
    child=""
    trap 'kill $child 2>/dev/null; rm -f "$out"; exit 0' TERM INT HUP
    last="" last_kind=""
    while :; do
      args=()
      for s in idle working blocked done unknown; do
        [[ "$s" == "$last" ]] || args+=(--until "$s")
      done
      "$herdr" agent wait "$pane" "${args[@]}" >"$out" 2>/dev/null &
      child=$!
      wait "$child"
      child=""
      got="$(cat "$out")"
      status="$(field agent_status "$got")"
      if [[ -z "$status" ]]; then
        sleep 2
        continue
      fi
      kind="$(agent_kind_of "$got")"
      if [[ -n "$kind" && "$kind" != "$last_kind" ]]; then
        echo "agent $kind"
        last_kind="$kind"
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
    echo "usage: bridge.sh send|agent|watch <agent-pane> ..." >&2
    exit 2
    ;;
esac
