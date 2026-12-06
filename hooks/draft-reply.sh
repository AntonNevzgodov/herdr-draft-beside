#!/usr/bin/env bash
# Makes sure every [draft] request from the editor gets a reply file before the
# agent stops. UserPromptSubmit records the draft a request names, PostToolUse
# clears it once a tool call writes that draft's .<name>.reply, and Stop sends
# the agent back once to write any reply still missing.
#
# Claude Code and Codex run it alike: both send these events with the same
# fields and set CLAUDE_PLUGIN_DATA. A tool call's input is matched as text,
# so a Write's file_path, a Codex apply_patch's patch and a shell command all
# count when they name the reply file.
#
# Usage (from hooks.json): draft-reply.sh prompt|tool|stop, hook JSON on stdin
set -euo pipefail

event="${1:?usage: draft-reply.sh prompt|tool|stop}"

# Drafts can't open before jq is installed (their pane asks for it first)
command -v jq >/dev/null || exit 0
dir="${CLAUDE_PLUGIN_DATA:-${TMPDIR:-/tmp}/draft-beside}/pending"

# Tool and stop hooks run in every session; leave at once when nothing waits
if [[ "$event" != prompt ]] && ! compgen -G "$dir/*" >/dev/null; then
  exit 0
fi

input="$(cat)"
session="$(jq -r '.session_id // empty' <<<"$input")"
[[ -n "$session" ]] || exit 0
state="$dir/$session"

case "$event" in
  prompt)
    name="$(jq -r '.prompt // empty' <<<"$input" |
      sed -nE '1s/^\[draft\] (saved|ask|note) "([^"]+)".*/\2/p')"
    [[ -n "$name" ]] || exit 0
    mkdir -p "$dir"
    # Sessions that ended mid-request leave their file behind
    find "$dir" -type f -mtime +1 -delete 2>/dev/null || true
    grep -qxF -- "$name" "$state" 2>/dev/null || printf '%s\n' "$name" >>"$state"
    ;;
  tool)
    [[ -s "$state" ]] || exit 0
    # Backslashes dropped so shell-escaped paths in Bash commands still match
    written="$(jq -c '.tool_input // {}' <<<"$input" | tr -d '\\')"
    keep=""
    while IFS= read -r name; do
      [[ "$written" == *".$name.reply"* ]] || keep+="$name"$'\n'
    done <"$state"
    if [[ -n "$keep" ]]; then printf '%s' "$keep" >"$state"; else rm -f "$state"; fi
    ;;
  stop)
    [[ -s "$state" ]] || exit 0
    if [[ "$(jq -r '.stop_hook_active // false' <<<"$input")" == true ]]; then
      rm -f "$state"
      exit 0
    fi
    names="$(sed 's/.*/"&"/' "$state" | paste -sd ',' - | sed 's/,/, /g')"
    jq -n --arg names "$names" '{decision: "block", reason: ("No reply written yet for the draft request from the editor about " + $names + ". Write the one-to-three-line reply to .<name>.reply next to each draft, as the draft-beside skill describes, then finish.")}'
    ;;
esac
