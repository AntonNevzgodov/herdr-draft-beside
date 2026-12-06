# Sourced by open-draft.sh: the herdr pane of the agent that runs it.
#
# Claude Code runs commands inside its own pane, which herdr's HERDR_PANE_ID
# names. Codex runs them in a background daemon shared by all its sessions,
# whose HERDR_PANE_ID belongs to the pane that started the daemon; a Codex
# command carries its session's CODEX_THREAD_ID instead. Its pane is the one
# herdr records that thread for (herdr's Codex integration), else the one
# Codex pane at work in this directory, as the caller is in the middle of its
# turn.

# Prints the pane ID, or fails with a message on stderr. DRAFT_AGENT_PANE,
# when set, names the pane outright.
caller_pane() {
  local agents panes count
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
  agents="$(herdr agent list)" || return 1
  panes="$(jq -r --arg thread "$CODEX_THREAD_ID" '.result.agents[]
    | select(.agent == "codex" and .agent_session.value? == $thread) | .pane_id' <<<"$agents")"
  if [[ -z "$panes" ]]; then
    panes="$(jq -r --arg cwd "$PWD" '.result.agents[]
      | select(.agent == "codex" and (.agent_status == "working" or .agent_status == "blocked")
        and (.foreground_cwd // .cwd) == $cwd) | .pane_id' <<<"$agents")"
  fi
  count="$(grep -c . <<<"$panes")"
  if ((count == 1)); then
    echo "$panes"
  elif ((count == 0)); then
    echo "can't find this Codex session's pane: no Codex pane at work in $PWD; set DRAFT_AGENT_PANE to its pane ID" >&2
    return 1
  else
    echo "can't tell which pane this Codex session runs in ($(paste -sd ' ' - <<<"$panes")); set DRAFT_AGENT_PANE to its pane ID" >&2
    return 1
  fi
}
