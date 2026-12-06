# Sourced by open-draft.sh: the herdr pane of the agent that runs it.
#
# Claude Code runs commands inside its own pane, which herdr's HERDR_PANE_ID
# names. Codex marks its commands with the session's CODEX_THREAD_ID and, by
# default, runs them in a background daemon shared by all its sessions
# (herdr issues #4649, #4814). The daemon keeps the environment of whichever
# terminal started it, so HERDR_PANE_ID can name another pane or one that no
# longer exists, and herdr's own Codex hook records sessions on that pane too.
# A Codex command's HERDR_PANE_ID is therefore trusted only when that pane's
# shell is one of the command's ancestors, as it is when Codex runs without
# the daemon (`[features] daemon_auto_start = false`, or `codex --no-daemon`).
# Under the daemon, the caller's pane is the Codex pane running
# `codex resume <this thread>`, else the one Codex pane at work in this
# directory, as the caller is in the middle of its turn.

# Prints the pane ID, or fails with a message on stderr. DRAFT_AGENT_PANE,
# when set, names the pane outright.
caller_pane() {
  local agents panes pane count
  if [[ -n "${DRAFT_AGENT_PANE:-}" ]]; then
    echo "$DRAFT_AGENT_PANE"
    return
  fi
  if [[ -z "${CODEX_THREAD_ID:-}" ]]; then
    if [[ -z "${HERDR_PANE_ID:-}" ]]; then
      echo "HERDR_PANE_ID is not set" >&2
      return 1
    fi
    echo "$HERDR_PANE_ID"
    return
  fi
  if ! command -v jq >/dev/null; then
    echo "jq is needed to find this Codex session's pane: install it (brew install jq)" >&2
    return 1
  fi
  if [[ -n "${HERDR_PANE_ID:-}" ]] && _caller_pane_is_ancestor "$HERDR_PANE_ID"; then
    echo "$HERDR_PANE_ID"
    return
  fi
  agents="$(herdr agent list)" || return 1
  panes=""
  for pane in $(jq -r '.result.agents[] | select(.agent == "codex") | .pane_id' <<<"$agents"); do
    if herdr pane process-info --pane "$pane" 2>/dev/null | jq -e --arg thread "$CODEX_THREAD_ID" \
      'any(.result.process_info.foreground_processes[]?; (.argv // []) as $a
        | ($a | index("resume")) as $r | $r != null and $a[$r + 1] == $thread)' >/dev/null; then
      panes+="$pane"$'\n'
    fi
  done
  if [[ -z "$panes" ]]; then
    panes="$(jq -r --arg cwd "$PWD" '.result.agents[]
      | select(.agent == "codex" and (.agent_status == "working" or .agent_status == "blocked")
        and (.foreground_cwd // .cwd) == $cwd) | .pane_id' <<<"$agents")"
  fi
  count="$(grep -c . <<<"$panes")"
  if ((count == 1)); then
    grep . <<<"$panes"
  elif ((count == 0)); then
    echo "can't find this Codex session's pane: no Codex pane at work in $PWD; set DRAFT_AGENT_PANE to its pane ID" >&2
    return 1
  else
    echo "can't tell which pane this Codex session runs in ($(grep . <<<"$panes" | paste -sd ' ' -)); set DRAFT_AGENT_PANE to its pane ID" >&2
    return 1
  fi
}

# _caller_pane_is_ancestor <pane>: whether the pane's shell is one of this
# process's ancestors, that is, whether this command runs inside that pane
_caller_pane_is_ancestor() {
  local shell pid
  shell="$(herdr pane process-info --pane "$1" 2>/dev/null | jq -r '.result.process_info.shell_pid // empty')"
  [[ "$shell" =~ ^[0-9]+$ ]] || return 1
  pid=$$
  while [[ "$pid" =~ ^[0-9]+$ ]] && ((pid > 1)); do
    ((pid == shell)) && return 0
    pid="$(ps -o ppid= -p "$pid" 2>/dev/null | tr -d ' ')"
  done
  return 1
}
