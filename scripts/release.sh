#!/usr/bin/env bash
# Releases the plugin's version (.claude-plugin/plugin.json, which
# editor/Cargo.toml's matches): tags the commit v<version> and pushes the
# tag (unless it's there already), then builds the draft editor for macOS
# and Linux from a clean checkout of that tag and attaches each build to the
# tag's GitHub release, a .tar.gz holding draft-editor with its .sha256
# beside it. skills/draft-beside/scripts/install.sh downloads them.
#
# Run on macOS. Needs the Rust targets aarch64-apple-darwin,
# x86_64-apple-darwin, x86_64-unknown-linux-musl and
# aarch64-unknown-linux-musl; cargo-zigbuild and zig for the Linux ones;
# and gh logged in to an account that can write to the repository.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
repo=AntonNevzgodov/herdr-draft-beside
macos=(aarch64-apple-darwin x86_64-apple-darwin)
linux=(x86_64-unknown-linux-musl aarch64-unknown-linux-musl)

fail() {
  echo "release: $*" >&2
  exit 1
}

version="$(jq -r .version "$root/.claude-plugin/plugin.json")"
editor="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/editor/Cargo.toml" | head -1)"
[[ "$editor" == "$version" ]] || fail "the plugin is $version, editor/Cargo.toml $editor: they must agree"
tag="v$version"

[[ "$(uname -s)" == Darwin ]] || fail "builds for macOS need macOS"
installed="$(rustup target list --installed)"
for t in "${macos[@]}" "${linux[@]}"; do
  grep -qx "$t" <<<"$installed" || fail "missing the Rust target $t: rustup target add $t"
done
command -v cargo-zigbuild >/dev/null || fail "missing cargo-zigbuild: cargo install cargo-zigbuild"
command -v zig >/dev/null || fail "missing zig: brew install zig"
gh auth status >/dev/null 2>&1 || fail "gh isn't logged in: gh auth login"
[[ "$(gh api "repos/$repo" -q .permissions.push 2>/dev/null)" == true ]] ||
  fail "gh's account can't write to $repo: gh auth switch to one that can, or gh auth login"

if git -C "$root" rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  echo "release: $tag is tagged already; building it"
else
  [[ -z "$(git -C "$root" status --porcelain)" ]] || fail "uncommitted changes: commit them before tagging $tag"
  git -C "$root" fetch -q origin
  [[ -n "$(git -C "$root" branch -r --contains HEAD)" ]] || fail "HEAD isn't pushed: push it before tagging $tag"
  git -C "$root" tag "$tag"
  git -C "$root" push -q origin "$tag"
  echo "release: tagged and pushed $tag"
fi

work="$(mktemp -d)"
cleanup() {
  git -C "$root" worktree remove --force "$work/src" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
git -C "$root" worktree add -q --detach "$work/src" "$tag"

cd "$work/src/editor"
cargo test -q --release --locked
for t in "${macos[@]}"; do
  cargo build -q --release --locked --target "$t" --bin draft-editor
done
for t in "${linux[@]}"; do
  cargo zigbuild -q --release --locked --target "$t" --bin draft-editor
done

cd "$work"
assets=()
for t in "${macos[@]}" "${linux[@]}"; do
  asset="draft-editor-$t.tar.gz"
  tar -czf "$asset" -C "$work/src/editor/target/$t/release" draft-editor
  shasum -a 256 "$asset" >"$asset.sha256"
  assets+=("$asset" "$asset.sha256")
done

gh release view "$tag" --repo "$repo" >/dev/null 2>&1 ||
  gh release create "$tag" --repo "$repo" --title "$tag" --generate-notes --verify-tag
gh release upload "$tag" --repo "$repo" --clobber "${assets[@]}"
echo "release: $tag has its ${#assets[@]} files"
