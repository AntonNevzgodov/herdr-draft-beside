#!/usr/bin/env bash
# Installs the draft editor and prints its path: this plugin version's
# release build from GitHub, checked against its checksum, kept in the data
# folder (~/.local/share/draft-beside/bin/<version>/, under $XDG_DATA_HOME
# when it's set). Nothing is written into the plugin's own folder, whose
# contents Codex checks before it runs the plugin's hooks. In a checkout of
# the plugin's repository with a build of its own (editor/target/release,
# `cargo build --release` in editor/), that build is the editor.
#
# Usage: install.sh               install it unless it's there
#        install.sh --force       download it again
#        install.sh --installed   only print it, failing when it isn't there
#
# Needs curl, tar and shasum or sha256sum.
set -euo pipefail

skill="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$skill/../.." && pwd)"
# DRAFT_RELEASES stands in for the releases' download address (tests)
releases="${DRAFT_RELEASES:-https://github.com/AntonNevzgodov/herdr-draft-beside/releases/download}"
mode="${1:-}"

local_build="$repo/editor/target/release/draft-editor"
if [[ -x "$local_build" ]]; then
  echo "$local_build"
  exit 0
fi

version="$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$repo/.claude-plugin/plugin.json" | head -1)"
if [[ -z "$version" ]]; then
  echo "can't read the plugin's version from $repo/.claude-plugin/plugin.json" >&2
  exit 1
fi
dir="${XDG_DATA_HOME:-$HOME/.local/share}/draft-beside/bin/$version"
bin="$dir/draft-editor"

if [[ "$mode" != --force && -x "$bin" ]]; then
  echo "$bin"
  exit 0
fi
if [[ "$mode" == --installed ]]; then
  exit 1
fi

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Linux-x86_64) target=x86_64-unknown-linux-musl ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
  *)
    echo "there's no release build for $(uname -sm); build it from source: cargo build --release in $repo/editor" >&2
    exit 1
    ;;
esac

# Unpacked next to where it goes, in a folder of its own: moving it in place
# is then a single rename, so installs running at the same time (two drafts
# updating together) never meet a half-written editor or each other's files
mkdir -p "$dir"
tmp="$(mktemp -d "$dir/.download.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
url="$releases/v$version/draft-editor-$target.tar.gz"
# DRAFT_DOWNLOAD names the file to download the release to, and gets its size
# in DRAFT_DOWNLOAD.size first when the server tells it, so the caller can
# show how far the download is (the editor's update offer)
archive="${DRAFT_DOWNLOAD:-$tmp/editor.tar.gz}"
if [[ -n "${DRAFT_DOWNLOAD:-}" ]]; then
  { curl -fsSIL --max-time 20 "$url" 2>/dev/null || true; } |
    tr -d '\r' | awk 'tolower($1) == "content-length:" { n = $2 } END { if (n != "") print n }' >"$archive.size"
fi
if ! curl -fsSL --max-time 300 "$url" -o "$archive" || ! curl -fsSL --max-time 30 "$url.sha256" -o "$tmp/editor.sha256"; then
  echo "couldn't download $url" >&2
  exit 1
fi
want="$(awk '{print $1; exit}' "$tmp/editor.sha256")"
got="$( (shasum -a 256 "$archive" 2>/dev/null || sha256sum "$archive") | awk '{print $1}')"
if [[ -z "$want" || "$want" != "$got" ]]; then
  echo "the download doesn't match its checksum; not installed" >&2
  exit 1
fi
tar -xzf "$archive" -C "$tmp" draft-editor
chmod +x "$tmp/draft-editor"
mv -f "$tmp/draft-editor" "$bin"
echo "$bin"
