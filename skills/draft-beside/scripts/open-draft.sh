#!/usr/bin/env bash
# Open a draft file in a live-reloading editor pane next to the calling Claude pane.
# Usage: open-draft.sh <draft-file-path>
# Prints the new pane ID on success. The editor is the Neovim client
# (nvim/init.lua) when nvim is installed, the vim client (vim/collab.vim)
# otherwise; DRAFT_EDITOR=nvim or DRAFT_EDITOR=vim picks one.
#
# Layout: the first draft splits the Claude pane to the right, so Claude keeps
# full height. Every further draft splits the tallest existing draft pane down,
# stacking drafts in the right-hand column.
set -euo pipefail

file="${1:?usage: open-draft.sh <draft-file-path>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
name="$(basename "$file" .md)"
label="✎ draft"
editor="${DRAFT_EDITOR:-$(command -v nvim >/dev/null && echo nvim || echo vim)}"

if [[ "${HERDR_ENV:-}" != 1 ]]; then
  echo "not running inside a herdr pane" >&2
  exit 3
fi

case "$name" in
  "slack "* | "linear "* | "linear-doc "* | "email "* | "text "*) ;;
  *)
    echo "file name must start with slack, linear, linear-doc, email or text: $name" >&2
    exit 2
    ;;
esac

touch "$file"

# $HERDR_TAB_ID can disagree with the pane's current tab, so resolve the tab
# from the live pane list.
panes_json=$(herdr pane list --workspace "$HERDR_WORKSPACE_ID")
tab=$(jq -r --arg p "$HERDR_PANE_ID" '.result.panes[] | select(.pane_id == $p) | .tab_id' <<<"$panes_json")
draft_panes=$(jq -r --arg tab "$tab" \
  '.result.panes[] | select(.tab_id == $tab and ((.label // "") | startswith("✎ draft"))) | .pane_id' <<<"$panes_json")

if [[ -z "$draft_panes" ]]; then
  split_json=$(herdr pane split --pane "$HERDR_PANE_ID" --direction right --cwd "$PWD" --no-focus)
else
  target=$(herdr pane layout --pane "$HERDR_PANE_ID" |
    jq -r --arg ids "$draft_panes" \
      '($ids | split("\n")) as $d
       | [.result.layout.panes[] | select(.pane_id as $p | $d | index($p))]
       | max_by(.rect.height) | .pane_id')
  split_json=$(herdr pane split --pane "$target" --direction down --cwd "$PWD" --no-focus)
fi

pane=$(jq -r '.result.pane.pane_id' <<<"$split_json")
herdr pane rename "$pane" "$label" >/dev/null
if [[ "$editor" == nvim ]]; then
  # Only the client's own init file: no user config, shada, swap or log file
  run="NVIM_LOG_FILE=/dev/null nvim --clean -n -i NONE -u $(printf '%q' "$root/nvim/init.lua")"
else
  editor=vim
  run="vim -Nu $(printf '%q' "$root/vim/collab.vim")"
fi
herdr pane run "$pane" "DRAFT_AGENT_PANE=$(printf '%q' "$HERDR_PANE_ID") $run $(printf '%q' "$file")" >/dev/null

for _ in $(seq 1 20); do
  if herdr pane process-info --pane "$pane" | jq -e --arg e "$editor" '.result.process_info.foreground_processes[]? | select(.name == $e)' >/dev/null; then
    echo "$pane"
    exit 0
  fi
  sleep 0.25
done

echo "$editor did not start in pane $pane" >&2
exit 1
