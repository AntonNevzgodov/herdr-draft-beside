#!/usr/bin/env bash
# Markdown preview for a draft: glow takes the Claude pane's place while Claude
# waits in a side tab (it keeps running, so requests from the editor still reach it).
# Quitting glow (q or Ctrl-C) moves Claude back into the same spot.
#
# Usage: preview.sh on  <draft> <claude-pane> <editor-pane>
#        preview.sh off <draft>
#        preview.sh run <draft>        (runs inside the preview pane)
#
# State lives in .<draft name>.preview next to the draft: glow pane, Claude
# pane, original tab. Pane ids survive moves between tabs of one workspace.
set -euo pipefail

cmd="${1:?usage: preview.sh on|off|run <draft> ...}"
file="$2"
dir="$(dirname "$file")"
name="$(basename "$file" .md)"
state="$dir/.$name.preview"
self="$(cd "$(dirname "$0")" && pwd)/preview.sh"

alive() { herdr pane get "$1" >/dev/null 2>&1; }

case "$cmd" in
  on)
    agent="$3" editor="$4"
    if [[ -f "$state" ]] && alive "$(sed -n 1p "$state")"; then
      exit 0
    fi
    tab=$(herdr pane get "$editor" | jq -r .result.pane.tab_id)
    glow_pane=$(herdr pane split --pane "$agent" --direction right --cwd "$dir" --no-focus | jq -r .result.pane.pane_id)
    printf '%s\n%s\n%s\n' "$glow_pane" "$agent" "$tab" >"$state"
    herdr pane rename "$glow_pane" "◉ preview" >/dev/null
    # Move Claude out first so glow measures the pane at its final width
    herdr pane move "$agent" --new-tab --label "⏸ claude (preview)" --no-focus >/dev/null
    herdr pane run "$glow_pane" "bash $(printf %q "$self") run $(printf %q "$file")" >/dev/null
    ;;
  off)
    [[ -f "$state" ]] || exit 0
    touch "$state.from-editor"
    herdr pane send-keys "$(sed -n 1p "$state")" ctrl+c >/dev/null
    ;;
  run)
    trap '' INT
    glow -t "$file" || true
    { read -r glow_pane; read -r agent; read -r tab; } <"$state"
    herdr pane move "$agent" --tab "$tab" --split right --target-pane "$glow_pane" --no-focus >/dev/null
    from_editor=0
    [[ -f "$state.from-editor" ]] && from_editor=1
    rm -f "$state" "$state.from-editor"
    # Leaving from glow hands focus to Claude; leaving from the editor keeps it there
    [[ $from_editor == 1 ]] || herdr agent focus "$agent" >/dev/null || true
    herdr pane close "$glow_pane" >/dev/null
    ;;
esac
