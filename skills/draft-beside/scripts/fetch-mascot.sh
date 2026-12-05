#!/usr/bin/env bash
# Downloads the mascot (Claude emoji from slackmojis.com) into
# ~/.local/share/draft-beside/mascot/src/ (under $XDG_DATA_HOME when set) and
# builds the frames the editor shows from them. The repo ships no mascot art;
# this fetches it onto your machine only.
#
# Usage: fetch-mascot.sh            fetch the images that aren't there yet, then build
#        fetch-mascot.sh --force    fetch all of them again, then build
#        fetch-mascot.sh --remove   delete the mascot; the editor shows none
#
# Needs curl, ImageMagick (magick) and python3. Open drafts show the new
# mascot when they're reopened.
set -euo pipefail

skill="$(cd "$(dirname "$0")/.." && pwd)"
dir="${XDG_DATA_HOME:-$HOME/.local/share}/draft-beside/mascot"

# state : slackmojis emoji, downloaded from slackmojis.com/emojis/<emoji>/download
MASCOT=(
  "idle:136563-claude-code"
  "working:140615-claude-code"
  "done:141357-claude-dancing"
  "fail:138461-claude-fail"
)

force=0
case "${1:-}" in
  "") ;;
  --force) force=1 ;;
  --remove)
    for entry in "${MASCOT[@]}"; do
      rm -f "$dir/src/${entry%%:*}".*
    done
    rm -rf "$dir/frames" "$dir/frames.json"
    rmdir "$dir/src" 2>/dev/null || true
    echo "Removed the mascot."
    exit 0
    ;;
  *)
    sed -n '7,9s/^# //p' "$0" >&2
    exit 2
    ;;
esac

for tool in curl magick python3; do
  command -v "$tool" >/dev/null || { echo "$tool is required" >&2; exit 1; }
done

mkdir -p "$dir/src"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

for entry in "${MASCOT[@]}"; do
  state="${entry%%:*}" emoji="${entry#*:}"
  if compgen -G "$dir/src/$state.*" >/dev/null && ((!force)); then
    echo "$state: already there (--force fetches it again)"
    continue
  fi
  # The format decides the extension; anything but a PNG or GIF is refused
  if curl -fsSL --max-time 20 -o "$tmp/$state" "https://slackmojis.com/emojis/$emoji/download" &&
    format="$(magick identify -format '%m\n' "$tmp/$state" 2>/dev/null | head -1)" &&
    [[ "$format" == PNG || "$format" == GIF ]]; then
    rm -f "$dir/src/$state".*
    mv "$tmp/$state" "$dir/src/$state.$(tr '[:upper:]' '[:lower:]' <<<"$format")"
    echo "$state: fetched $emoji"
  else
    echo "$state: couldn't fetch $emoji" >&2
  fi
done

python3 "$skill/scripts/build-mascot.py"
