#!/usr/bin/env bash
# Open a draft file in a live-reloading editor pane next to the calling Claude pane.
# Usage: open-draft.sh <draft-file-path>
# Prints the new pane ID on success. The editor is the Neovim client
# (nvim/init.lua).
#
# Layout: the first draft splits the Claude pane to the right, so Claude keeps
# full height. Every further draft splits the tallest existing draft pane down,
# stacking drafts in the right-hand column. Without jq, which reads herdr's
# layout, every draft goes to the right of the Claude pane.
set -euo pipefail

file="${1:?usage: open-draft.sh <draft-file-path>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
name="$(basename "$file" .md)"
label="✎ draft"

if [[ "${HERDR_ENV:-}" != 1 ]]; then
  echo "not running inside a herdr pane" >&2
  exit 3
fi

# The destination is the file name's first word, one of assets/destinations.json.
# Its keys are the only ones there whose value is an object, one per line.
dests="$(sed -n 's/^[[:space:]]*"\([^"]*\)"[[:space:]]*:[[:space:]]*{.*/\1/p' "$root/assets/destinations.json")"
if ! grep -qxF -- "${name%% *}" <<<"$dests"; then
  echo "file name must start with one of: ${dests//$'\n'/, }: $name" >&2
  exit 2
fi

touch "$file"

# The new pane starts scripts/launch.sh, which shows a loading screen and then
# becomes the editor. A zsh pane's shell is pointed at scripts/zdotdir, whose
# .zshenv hands over to the launcher before any prompt shows; other shells
# get the launcher typed in.
launcher="$root/scripts/launch.sh"
env=(--env "DRAFT_FILE=$file" --env "DRAFT_AGENT_PANE=$HERDR_PANE_ID" --env "DRAFT_LAUNCHER=$launcher")
zsh=0
if [[ "$(basename "${SHELL:-}")" == zsh ]]; then
  zsh=1
  env+=(--env "ZDOTDIR=$root/scripts/zdotdir" --env "DRAFT_ZDOTDIR=${ZDOTDIR:-}")
fi

target="$HERDR_PANE_ID" direction=right
if command -v jq >/dev/null; then
  # $HERDR_TAB_ID can disagree with the pane's current tab, so resolve the tab
  # from the live pane list.
  panes_json=$(herdr pane list --workspace "$HERDR_WORKSPACE_ID")
  tab=$(jq -r --arg p "$HERDR_PANE_ID" '.result.panes[] | select(.pane_id == $p) | .tab_id' <<<"$panes_json")
  draft_panes=$(jq -r --arg tab "$tab" \
    '.result.panes[] | select(.tab_id == $tab and ((.label // "") | startswith("✎ draft"))) | .pane_id' <<<"$panes_json")
  if [[ -n "$draft_panes" ]]; then
    target=$(herdr pane layout --pane "$HERDR_PANE_ID" |
      jq -r --arg ids "$draft_panes" \
        '($ids | split("\n")) as $d
         | [.result.layout.panes[] | select(.pane_id as $p | $d | index($p))]
         | max_by(.rect.height) | .pane_id')
    direction=down
  fi
fi
split_json=$(herdr pane split --pane "$target" --direction "$direction" --cwd "$PWD" --no-focus "${env[@]}")

# The reply is one line of JSON with a single pane_id
pane=$(sed -n 's/.*"pane_id":"\([^"]*\)".*/\1/p' <<<"$split_json")
herdr pane rename "$pane" "$label" >/dev/null
if ((!zsh)); then
  herdr pane run "$pane" "exec bash $(printf '%q' "$launcher")" >/dev/null
fi

# Without jq or a fresh enough Neovim the pane asks the user first; don't
# wait for it
version="$(NVIM_LOG_FILE=/dev/null nvim --version 2>/dev/null | head -1 | sed -n 's/^NVIM v\([0-9]*\)\.\([0-9]*\).*/\1 \2/p')"
if ! command -v jq >/dev/null || [[ -z "$version" ]] || { read -r major minor <<<"$version"; ((major == 0 && minor < 12)); }; then
  echo "$pane"
  echo "jq or Neovim 0.12 or newer is missing: the pane offers to ask Claude to install it" >&2
  exit 0
fi

for _ in $(seq 1 20); do
  if herdr pane process-info --pane "$pane" | jq -e '.result.process_info.foreground_processes[]? | select(.name == "nvim")' >/dev/null; then
    echo "$pane"
    exit 0
  fi
  sleep 0.25
done

echo "nvim did not start in pane $pane" >&2
exit 1
