#!/usr/bin/env bash
# Downloads an agent's mascot (its emoji from slackmojis.com) into
# ~/.local/share/draft-beside/mascot/<agent>/src/ (under $XDG_DATA_HOME when
# set) and builds the sprite sheets the editor shows from them. The repo ships
# no mascot art; this fetches it onto your machine only.
#
# Usage: fetch-mascot.sh [agent…]            fetch the images that aren't there yet, then build
#        fetch-mascot.sh [agent…] --force    fetch all of them again, then build
#        fetch-mascot.sh [agent…] --build    only build, from the images in src/ (your own)
#        fetch-mascot.sh [agent…] --remove   delete the mascot; the editor shows none
#        fetch-mascot.sh --migrate           only bring older mascots up to date
# Agents: claude, codex; without one, every agent.
#
# Needs curl and Python 3 (scripts/build-mascot.py). Open drafts show the new
# mascot when they're reopened.
set -euo pipefail

skill="$(cd "$(dirname "$0")/.." && pwd)"
base="${XDG_DATA_HOME:-$HOME/.local/share}/draft-beside/mascot"

# agent:state:slackmojis emoji, downloaded from slackmojis.com/emojis/<emoji>/download
MASCOT=(
  "claude:idle:136563-claude-code"
  "claude:working:140615-claude-code"
  "claude:done:141357-claude-dancing"
  "claude:fail:138461-claude-fail"
  "codex:idle:136701-codex-cloud"
  "codex:working:136704-codex-loop"
  "codex:done:145254-codex-approved"
  "codex:fail:145251-codex-requested-changes"
)
AGENTS=(claude codex)

# Python 3's command: python3, or python where that is Python 3 (some systems
# have only one of them, and an old python is Python 2)
python_cmd() {
  local cmd
  for cmd in python3 python; do
    if command -v "$cmd" >/dev/null && "$cmd" -c 'import sys; sys.exit(sys.version_info < (3, 6))' 2>/dev/null; then
      echo "$cmd"
      return
    fi
  done
  return 1
}

build() {
  # -B: no __pycache__ in the plugin's folder, whose contents Codex checks
  # before it runs the plugin's hooks
  "$python" -B "$skill/scripts/build-mascot.py" "$1"
}

# A downloaded image's extension from its first bytes: png, gif, or nothing
image_type() {
  case "$(head -c 6 "$1" | LC_ALL=C tr -c '[:print:]' '.')" in
    .PNG..) echo png ;;
    GIF87a | GIF89a) echo gif ;;
  esac
}

# Older mascots: one at the top of mascot/ is Claude's, and its sources move
# into mascot/claude/ unless that already holds one; one built as an image per
# frame (frames/, frames.json) is built again as sprite sheets
migrate() {
  local dir python
  if [[ -d "$base/src" && ! -e "$base/claude" ]]; then
    mkdir -p "$base/claude"
    mv "$base/src" "$base/claude/src"
    rm -rf "$base/frames" "$base/frames.json"
  fi
  for dir in "$base"/*/; do
    dir="${dir%/}"
    [[ -d "$dir/src" && ! -e "$dir/sheets.json" ]] || continue
    python="$(python_cmd)" || return 0
    rm -rf "$dir/frames" "$dir/frames.json"
    build "$(basename "$dir")" >/dev/null || echo "couldn't build the $(basename "$dir") mascot again" >&2
  done
}

agents=() mode=fetch
for arg in "$@"; do
  case "$arg" in
    --force) mode=force ;;
    --build) mode=build ;;
    --remove) mode=remove ;;
    --migrate) mode=migrate ;;
    claude | codex) agents+=("$arg") ;;
    *)
      sed -n '7,12s/^# //p' "$0" >&2
      exit 2
      ;;
  esac
done
((${#agents[@]})) || agents=("${AGENTS[@]}")

migrate
[[ "$mode" != migrate ]] || exit 0

if [[ "$mode" == remove ]]; then
  for agent in "${agents[@]}"; do
    dir="$base/$agent"
    for entry in "${MASCOT[@]}"; do
      [[ "${entry%%:*}" == "$agent" ]] || continue
      state="${entry#*:}" state="${state%%:*}"
      rm -f "$dir/src/$state".*
    done
    rm -rf "$dir/sheets" "$dir/sheets.json"
    rmdir "$dir/src" "$dir" 2>/dev/null || true
    echo "Removed the $agent mascot."
  done
  exit 0
fi

python="$(python_cmd)" || { echo "Python 3 is required (python3)" >&2; exit 1; }
if [[ "$mode" == build ]]; then
  for agent in "${agents[@]}"; do
    build "$agent"
  done
  exit 0
fi
command -v curl >/dev/null || { echo "curl is required" >&2; exit 1; }

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

for agent in "${agents[@]}"; do
  dir="$base/$agent"
  mkdir -p "$dir/src"
  for entry in "${MASCOT[@]}"; do
    [[ "${entry%%:*}" == "$agent" ]] || continue
    state="${entry#*:}" emoji="${state#*:}" state="${state%%:*}"
    if compgen -G "$dir/src/$state.*" >/dev/null && [[ "$mode" != force ]]; then
      echo "$agent $state: already there (--force fetches it again)"
      continue
    fi
    # The format decides the extension; anything but a PNG or GIF is refused
    if curl -fsSL --max-time 20 -o "$tmp/$state" "https://slackmojis.com/emojis/$emoji/download" &&
      type="$(image_type "$tmp/$state")" && [[ -n "$type" ]]; then
      rm -f "$dir/src/$state".*
      mv "$tmp/$state" "$dir/src/$state.$type"
      echo "$agent $state: fetched $emoji"
    else
      echo "$agent $state: couldn't fetch $emoji" >&2
    fi
  done
  build "$agent"
done
