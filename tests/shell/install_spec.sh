# scripts/install.sh: installs the editor in the data folder, the release
# build of the plugin's version, checked against its checksum, never in the
# plugin's own folder; a checkout's own build is the editor as it is.
# scripts/draft-editor runs it, installing it first.

# A copy of the plugin at version 1.2.3 in $T/plugin, and a release of it in
# $T/releases whose editor prints "editor <tag>"
setup() {
  local tag="${1:-v1.2.3}" target
  mkdir -p "$T/plugin/.claude-plugin" "$T/plugin/skills/draft-beside/scripts"
  printf '{\n  "name": "draft-beside",\n  "version": "1.2.3"\n}\n' >"$T/plugin/.claude-plugin/plugin.json"
  cp "$SKILL/scripts/install.sh" "$SKILL/scripts/draft-editor" "$T/plugin/skills/draft-beside/scripts/"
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
  # the plugin's files dated before the set-up mark, and the mark in the
  # past, so whatever is written after it is newer, however coarse the
  # file system's clock
  find "$T/plugin" -exec touch -t 200001010000 {} +
  touch -t 200001010001 "$T/set-up"
}

install() {
  DRAFT_RELEASES="file://$T/releases" "$T/plugin/skills/draft-beside/scripts/install.sh" "$@"
}

installed="$T/data/draft-beside/bin/1.2.3/draft-editor"

test_the_release_of_the_plugins_version_is_installed_in_the_data_folder() {
  setup
  eq "$installed" "$(install)" "printed path"
  eq "editor v1.2.3" "$("$installed")" "installed editor"
  eq draft-editor "$(ls -A "$(dirname "$installed")")" "files left in its folder"
  eq "" "$(cd "$T/plugin" && find . -newer "$T/set-up")" "files written into the plugin"
}

test_installed_only_prints_an_editor_already_there() {
  setup
  install --installed
  eq 1 $? "exit code before it's installed"
  install >/dev/null
  eq "$installed" "$(install --installed)" "once installed"
}

test_an_installed_editor_is_kept_unless_forced() {
  setup
  install >/dev/null
  printf '#!/bin/sh\necho mine\n' >"$installed"
  install >/dev/null
  eq mine "$("$installed")" "kept"
  install --force >/dev/null
  eq "editor v1.2.3" "$("$installed")" "forced"
}

test_a_download_not_matching_its_checksum_is_refused() {
  setup
  printf '%064d  x\n' 0 >"$asset.sha256"
  local err
  err="$(install 2>&1)"
  eq 1 $? "exit code"
  has "doesn't match its checksum" "$err" "message"
  [[ ! -e "$installed" ]] || { echo "installed anyway"; exit 1; }
}

test_a_missing_release_fails_with_its_address() {
  setup v9.9.9
  local err
  err="$(install 2>&1)"
  eq 1 $? "exit code"
  has "couldn't download file://$T/releases/v1.2.3/" "$err" "message"
}

test_a_checkouts_own_build_is_the_editor() {
  setup
  mkdir -p "$T/plugin/editor/target/release"
  printf '#!/bin/sh\necho local\n' >"$T/plugin/editor/target/release/draft-editor"
  chmod +x "$T/plugin/editor/target/release/draft-editor"
  eq "$T/plugin/editor/target/release/draft-editor" "$(install)" "printed path"
  [[ ! -e "$installed" ]] || { echo "installed anyway"; exit 1; }
}

test_the_wrapper_installs_then_runs_the_editor_with_the_skills_folder() {
  setup
  printf '#!/bin/sh\necho "$DRAFT_SKILL $*"\n' >"$T/build/draft-editor"
  tar -czf "$asset" -C "$T/build" draft-editor
  (shasum -a 256 "$asset" 2>/dev/null || sha256sum "$asset") | awk '{print $1}' >"$asset.sha256"
  eq "$T/plugin/skills/draft-beside open x.md" \
    "$(DRAFT_RELEASES="file://$T/releases" "$T/plugin/skills/draft-beside/scripts/draft-editor" open x.md)" "run"
}
