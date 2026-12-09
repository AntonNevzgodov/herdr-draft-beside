# scripts/install.sh: puts the editor at the skill's bin/draft-editor, the
# release build of the plugin's version, checked against its checksum, or a
# checkout's own build.

# A copy of the plugin at version 1.2.3 in $T/plugin, and a release of it in
# $T/releases whose editor prints "editor <tag>"
setup() {
  local tag="${1:-v1.2.3}" target
  mkdir -p "$T/plugin/.claude-plugin" "$T/plugin/skills/draft-beside/scripts"
  printf '{\n  "name": "draft-beside",\n  "version": "1.2.3"\n}\n' >"$T/plugin/.claude-plugin/plugin.json"
  cp "$SKILL/scripts/install.sh" "$T/plugin/skills/draft-beside/scripts/"
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    Linux-x86_64) target=x86_64-unknown-linux-musl ;;
    *) target=aarch64-unknown-linux-musl ;;
  esac
  mkdir -p "$T/build" "$T/releases/$tag"
  printf '#!/bin/sh\necho "editor %s"\n' "$tag" >"$T/build/draft-editor"
  chmod +x "$T/build/draft-editor"
  asset="$T/releases/$tag/draft-editor-$target.tar.gz"
  tar -czf "$asset" -C "$T/build" draft-editor
  (shasum -a 256 "$asset" 2>/dev/null || sha256sum "$asset") | awk '{print $1 "  draft-editor-'"$target"'.tar.gz"}' >"$asset.sha256"
}

install() {
  DRAFT_RELEASES="file://$T/releases" "$T/plugin/skills/draft-beside/scripts/install.sh" "$@"
}

test_the_release_of_the_plugins_version_is_installed() {
  setup
  eq "$T/plugin/skills/draft-beside/bin/draft-editor" "$(install)" "printed path"
  eq "editor v1.2.3" "$("$T/plugin/skills/draft-beside/bin/draft-editor")" "installed editor"
}

test_an_installed_editor_is_kept_unless_forced() {
  setup
  install >/dev/null
  printf '#!/bin/sh\necho mine\n' >"$T/plugin/skills/draft-beside/bin/draft-editor"
  install >/dev/null
  eq mine "$("$T/plugin/skills/draft-beside/bin/draft-editor")" "kept"
  install --force >/dev/null
  eq "editor v1.2.3" "$("$T/plugin/skills/draft-beside/bin/draft-editor")" "forced"
}

test_a_download_not_matching_its_checksum_is_refused() {
  setup
  printf '%064d  x\n' 0 >"$asset.sha256"
  local err
  err="$(install 2>&1)"
  eq 1 $? "exit code"
  has "doesn't match its checksum" "$err" "message"
  [[ ! -e "$T/plugin/skills/draft-beside/bin/draft-editor" ]] || { echo "installed anyway"; exit 1; }
}

test_a_missing_release_fails_with_its_address() {
  setup v9.9.9
  local err
  err="$(install 2>&1)"
  eq 1 $? "exit code"
  has "couldn't download file://$T/releases/v1.2.3/" "$err" "message"
}

test_a_checkouts_own_build_is_linked() {
  setup
  mkdir -p "$T/plugin/editor/target/release"
  printf '#!/bin/sh\necho local\n' >"$T/plugin/editor/target/release/draft-editor"
  chmod +x "$T/plugin/editor/target/release/draft-editor"
  install >/dev/null
  eq local "$("$T/plugin/skills/draft-beside/bin/draft-editor")" "linked build"
}
