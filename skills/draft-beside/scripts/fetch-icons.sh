#!/usr/bin/env bash
# Downloads the services' own icons (their sites' favicons) into
# ~/.local/share/draft-beside/icons/ (under $XDG_DATA_HOME when set), which
# the editor prefers over the generic icons.
# The repo ships no brand artwork; this fetches it onto your machine only.
#
# Usage: fetch-icons.sh            fetch the icons that aren't there yet
#        fetch-icons.sh --force    fetch all of them again
#        fetch-icons.sh --remove   delete them; the generic icons come back
#
# Needs curl and macOS's sips. Icons that can't be fetched keep the generic
# icon. Open drafts pick up new icons when they're reopened.
set -euo pipefail

dir="${XDG_DATA_HOME:-$HOME/.local/share}/draft-beside/icons"

# icon file : site whose favicon it gets, or the image's own URL. Direct
# URLs where the site's favicon is the wrong one: mail.google.com gives
# Google's G, and github.com's dark Octocat vanishes on a dark terminal.
ICONS=(
  "slack.png:slack.com"
  "linear.png:linear.app"
  "gmail.png:https://ssl.gstatic.com/ui/v1/icons/mail/rfr/gmail.ico"
  "github.png:https://github.githubassets.com/favicons/favicon-dark.png"
  "notion.png:notion.so"
)

force=0
case "${1:-}" in
  "") ;;
  --force) force=1 ;;
  --remove)
    for entry in "${ICONS[@]}"; do
      rm -f "$dir/${entry%%:*}"
    done
    rmdir "$dir" 2>/dev/null || true
    echo "Removed the fetched icons; the generic ones are back."
    exit 0
    ;;
  *)
    sed -n '7,9s/^# //p' "$0" >&2
    exit 2
    ;;
esac

for tool in curl sips; do
  command -v "$tool" >/dev/null || { echo "$tool is required" >&2; exit 1; }
done

mkdir -p "$dir"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

for entry in "${ICONS[@]}"; do
  file="${entry%%:*}" source="${entry#*:}"
  if [[ -f "$dir/$file" && $force == 0 ]]; then
    echo "$file: already there (--force fetches it again)"
    continue
  fi
  url="$source"
  if [[ "$source" != http* ]]; then
    # A favicon service that returns a PNG at a chosen size for any site
    url="https://www.google.com/s2/favicons?domain=$source&sz=128"
  fi
  if curl -fsSL --max-time 15 -o "$tmp/icon" "$url" &&
    sips -s format png -z 64 64 "$tmp/icon" --out "$tmp/$file" >/dev/null 2>&1; then
    mv "$tmp/$file" "$dir/$file"
    echo "$file: fetched from $source"
  else
    echo "$file: couldn't fetch $source; the generic icon stays" >&2
  fi
done
