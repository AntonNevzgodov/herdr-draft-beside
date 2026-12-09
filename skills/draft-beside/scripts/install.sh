#!/usr/bin/env bash
# Puts the draft editor at bin/draft-editor in the skill's folder: this
# plugin version's release build from GitHub, checked against its checksum.
# In a checkout of the plugin's repository with a build of its own
# (editor/target/release, `cargo build --release` in editor/), it links that
# build instead.
#
# Usage: install.sh            install it unless it's there
#        install.sh --force    install it again
#
# Needs curl, tar and shasum or sha256sum. Prints the editor's path.
set -euo pipefail

skill="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$skill/../.." && pwd)"
bin="$skill/bin/draft-editor"
# DRAFT_RELEASES stands in for the releases' download address (tests)
releases="${DRAFT_RELEASES:-https://github.com/AntonNevzgodov/herdr-draft-beside/releases/download}"

if [[ "${1:-}" != --force && -x "$bin" ]]; then
  echo "$bin"
  exit 0
fi
mkdir -p "$skill/bin"

local_build="$repo/editor/target/release/draft-editor"
if [[ -x "$local_build" ]]; then
  ln -sf "$local_build" "$bin"
  echo "$bin"
  exit 0
fi

version="$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$repo/.claude-plugin/plugin.json" | head -1)"
if [[ -z "$version" ]]; then
  echo "can't read the plugin's version from $repo/.claude-plugin/plugin.json" >&2
  exit 1
fi

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Linux-x86_64) target=x86_64-unknown-linux-musl ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
  *)
    echo "there's no release build for $(uname -sm); build it from source: cargo build --release in $repo/editor, then run this again" >&2
    exit 1
    ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
url="$releases/v$version/draft-editor-$target.tar.gz"
if ! curl -fsSL --max-time 120 "$url" -o "$tmp/editor.tar.gz" || ! curl -fsSL --max-time 30 "$url.sha256" -o "$tmp/editor.sha256"; then
  echo "couldn't download $url" >&2
  exit 1
fi
want="$(awk '{print $1; exit}' "$tmp/editor.sha256")"
got="$( (shasum -a 256 "$tmp/editor.tar.gz" 2>/dev/null || sha256sum "$tmp/editor.tar.gz") | awk '{print $1}')"
if [[ -z "$want" || "$want" != "$got" ]]; then
  echo "the download doesn't match its checksum; not installed" >&2
  exit 1
fi
tar -xzf "$tmp/editor.tar.gz" -C "$tmp" draft-editor
chmod +x "$tmp/draft-editor"
rm -f "$bin"
mv "$tmp/draft-editor" "$bin"
echo "$bin"
