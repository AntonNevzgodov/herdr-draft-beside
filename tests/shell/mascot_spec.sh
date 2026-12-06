# scripts/fetch-mascot.sh and build-mascot.py: a mascot per agent in the data
# folder, built as sprite sheets with nothing but Python 3 (downloads come
# from a fake curl)

DRAW="$SKILL/../../tests/python/draw.py"
export DRAW

mascot_dir() {
  echo "$XDG_DATA_HOME/draft-beside/mascot"
}

# draw <file.png|file.gif> <image expression>: see tests/python/draw.py
draw() {
  python3 "$DRAW" "$@"
}

# probe <png> <expression of img>: prints it, img being the image read
probe() {
  python3 - "$1" "$2" <<'EOF'
import os, sys
sys.path.insert(0, os.path.dirname(os.environ["DRAW"]))
from draw import imaging
(img,), _ = imaging.load(sys.argv[1])
print(eval(sys.argv[2]))
EOF
}

size() {
  probe "$1" '"%dx%d" % (img.w, img.h)'
}

# The Python interpreter itself, past any version manager's shim
real_python() {
  python3 -c 'import sys; print(sys.executable)'
}

# A PATH of the given directory plus only the tools fetch-mascot.sh uses, so
# a test decides which Python and curl there are
tools_path() {
  local bin="$1" tool
  for tool in bash env dirname basename sed rm mkdir rmdir mv head tr cat mktemp; do
    ln -sf "$(command -v "$tool")" "$bin/$tool"
  done
  echo "$bin"
}

test_migrate_files_a_top_level_mascot_as_claudes() {
  local m
  m="$(mascot_dir)"
  mkdir -p "$m/src" "$m/frames"
  echo a >"$m/src/idle.png" && echo b >"$m/frames/idle-00.png" && echo '{}' >"$m/frames.json"
  "$SKILL/scripts/fetch-mascot.sh" --migrate 2>/dev/null || eq 0 $? "exit code"
  eq "a" "$(cat "$m/claude/src/idle.png")" "sources moved"
  eq "claude" "$(ls "$m")" "left at the top"
  eq "src" "$(ls "$m/claude" | grep -v sheets)" "frames dropped"
}

test_migrate_leaves_an_existing_claude_mascot_alone() {
  local m
  m="$(mascot_dir)"
  mkdir -p "$m/src" "$m/claude/src"
  echo old >"$m/src/idle.png" && echo new >"$m/claude/src/idle.png" && echo '{}' >"$m/claude/sheets.json"
  "$SKILL/scripts/fetch-mascot.sh" --migrate
  eq "new" "$(cat "$m/claude/src/idle.png")" "claude's"
  eq "{}" "$(cat "$m/claude/sheets.json")" "claude's sheets"
  eq "old" "$(cat "$m/src/idle.png")" "the top one"
}

test_migrate_builds_sheets_for_a_mascot_built_as_frames() {
  local m
  m="$(mascot_dir)/codex"
  mkdir -p "$m/src" "$m/frames"
  draw "$m/src/idle.png" 'circle("#2e33ff")'
  echo b >"$m/frames/idle-00.png" && echo '{}' >"$m/frames.json"
  "$SKILL/scripts/fetch-mascot.sh" --migrate || eq 0 $? "exit code"
  eq "sheets sheets.json src" "$(ls "$m" | paste -sd ' ' -)" "files"
  eq '{"idle":{"sheet":"sheets/idle.png","frames":1}}' \
    "$(jq -c 'map_values({sheet, frames})' "$m/sheets.json")" "sheets.json"
}

test_migrate_leaves_built_mascots_alone() {
  local m
  m="$(mascot_dir)/codex"
  mkdir -p "$m/src"
  echo a >"$m/src/idle.png" && echo '{}' >"$m/sheets.json"
  "$SKILL/scripts/fetch-mascot.sh" --migrate
  eq "{}" "$(cat "$m/sheets.json")" "sheets.json"
}

test_remove_deletes_only_that_agents_mascot() {
  local m
  m="$(mascot_dir)"
  mkdir -p "$m/claude/src" "$m/codex/src" "$m/codex/sheets"
  echo a >"$m/claude/src/idle.png" && echo '{}' >"$m/claude/sheets.json"
  echo b >"$m/codex/src/idle.png" && echo c >"$m/codex/sheets/idle.png" && echo '{}' >"$m/codex/sheets.json"
  has "Removed the codex mascot." "$("$SKILL/scripts/fetch-mascot.sh" codex --remove)" "output"
  eq "claude" "$(ls "$m")" "left"
}

test_unknown_arguments_print_the_usage() {
  local err
  err="$("$SKILL/scripts/fetch-mascot.sh" gemini 2>&1)"
  eq 2 $? "exit code"
  has "Usage: fetch-mascot.sh [agent…]" "$err" "usage"
  has "--build" "$err" "the build mode"
}

test_fetch_keeps_pngs_and_gifs_by_their_bytes_and_refuses_the_rest() {
  local m bin downloads out
  m="$(mascot_dir)/codex" bin="$(mktemp -d)" downloads="$(mktemp -d)"
  # slackmojis' downloads, by emoji, without extensions: two images and a web page
  draw "$downloads/cloud.png" 'circle("#2e33ff")'
  draw "$downloads/loop.gif" '[circle("#2e33ff"), rect("#ff8800", 8, 8, 56, 56)]'
  mv "$downloads/cloud.png" "$downloads/136701-codex-cloud"
  mv "$downloads/loop.gif" "$downloads/136704-codex-loop"
  echo '<html>not found</html>' >"$downloads/145254-codex-approved"
  cat >"$bin/curl" <<EOF
#!/usr/bin/env bash
# curl -o <file> <url>: copies the emoji's file from the downloads folder
while ((\$#)); do case "\$1" in -o) out="\$2"; shift ;; https://*) url="\$1" ;; esac; shift; done
emoji="\${url%/download}" && emoji="\${emoji##*/}"
[[ -f "$downloads/\$emoji" ]] && cp "$downloads/\$emoji" "\$out"
EOF
  chmod +x "$bin/curl"
  ln -sf "$(command -v cp)" "$bin/cp"
  ln -sf "$(real_python)" "$bin/python3"
  out="$(PATH="$(tools_path "$bin")" "$SKILL/scripts/fetch-mascot.sh" codex 2>&1)"
  eq "idle.png working.gif" "$(cd "$m/src" && echo *)" "kept"
  has "codex done: couldn't fetch 145254-codex-approved" "$out" "the page"
  has "codex fail: couldn't fetch" "$out" "the missing one"
  eq '{"idle":1,"working":2}' "$(jq -c 'map_values(.frames)' "$m/sheets.json")" "built"
  rm -rf "$bin" "$downloads"
}

test_build_makes_sheets_from_the_images_in_src() {
  local m
  m="$(mascot_dir)/codex"
  mkdir -p "$m/src"
  draw "$m/src/idle.png" 'circle("#2e33ff")'
  has "idle      1 frames" "$("$SKILL/scripts/fetch-mascot.sh" codex --build)" "output"
  eq '{"idle":1}' "$(jq -c 'map_values(.frames)' "$m/sheets.json")" "sheets.json"
}

test_build_without_images_fails() {
  local err
  err="$("$SKILL/scripts/fetch-mascot.sh" codex --build 2>&1)"
  eq 1 $? "exit code"
  has "no images in $(mascot_dir)/codex/src" "$err" "message"
}

test_python_is_found_as_python_when_python3_is_missing() {
  local m bin
  m="$(mascot_dir)/codex" bin="$(mktemp -d)"
  mkdir -p "$m/src"
  draw "$m/src/idle.png" 'circle("#2e33ff")'
  ln -sf "$(real_python)" "$bin/python"
  PATH="$(tools_path "$bin")" "$SKILL/scripts/fetch-mascot.sh" codex --build >/dev/null || eq 0 $? "exit code"
  eq '{"idle":1}' "$(jq -c 'map_values(.frames)' "$m/sheets.json")" "built with python"
  rm -rf "$bin"
}

test_a_python_that_isnt_python_3_is_not_used() {
  local bin err
  bin="$(mktemp -d)"
  # Python 2 fails the version check
  printf '#!/bin/sh\nexit 1\n' >"$bin/python"
  chmod +x "$bin/python"
  err="$(PATH="$(tools_path "$bin")" "$SKILL/scripts/fetch-mascot.sh" codex --build 2>&1)"
  eq 1 $? "exit code"
  has "Python 3 is required" "$err" "message"
  rm -rf "$bin"
}

test_build_needs_an_agent() {
  python3 "$SKILL/scripts/build-mascot.py" 2>/dev/null
  eq 1 $? "exit code"
}

test_build_stacks_slot_sized_frames_into_a_sheet_per_state() {
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  draw "$src/idle.png" 'circle("#2e33ff")'
  draw "$src/working.gif" '[circle("#2e33ff"), rect("#ff8800", 8, 8, 56, 56)]'
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"idle":{"sheet":"sheets/idle.png","frames":1,"cols":3},"working":{"sheet":"sheets/working.png","frames":2,"cols":3}}' \
    "$(jq -c 'map_values({sheet, frames, cols})' "$m/sheets.json")" "sheets.json"
  eq "48x31 48x62" "$(size "$m/sheets/idle.png") $(size "$m/sheets/working.png")" "sheet sizes"
  eq "[100,100]" "$(jq -c .working.delays "$m/sheets.json")" "delays"
  # The second row is the second frame: orange in its middle
  eq "(255, 136, 0, 255)" "$(probe "$m/sheets/working.png" 'tuple(img.px[(46 * 48 + 24) * 4:(46 * 48 + 24) * 4 + 4])')" "second row"
  eq "idle.png working.png" "$(cd "$m/sheets" && echo *)" "only the sheets"
}

test_build_merges_frames_that_look_the_same_into_one_shown_longer() {
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # The second frame differs by one pixel, the third is new, the fourth repeats it
  draw "$src/working.gif" '[circle("#2e33ff"), rect("#2e33fe", 32, 32, 32, 32, circle("#2e33ff")),
    rect("#ff8800", 8, 8, 56, 56), rect("#ff8800", 8, 8, 56, 56)]'
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":2,"delays":[200,200]}' "$(jq -c '.working | {frames, delays}' "$m/sheets.json")" "working"
  eq "48x62" "$(size "$m/sheets/working.png")" "sheet size"
}

test_build_keeps_frames_that_differ_only_in_shading() {
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # The circle's blue lightens a little each frame
  draw "$src/working.gif" '[circle("#2e33ff"), circle("#3238ff"), circle("#363dff")]'
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":3,"delays":[100,100,100]}' "$(jq -c '.working | {frames, delays}' "$m/sheets.json")" "working"
}

test_build_keeps_at_most_64_frames_each_shown_for_those_it_stands_for() {
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # 70 frames, each unlike the one before
  draw "$src/working.gif" '[rect("#%02x%02x%02x" % (k * 3, 255 - k * 3, k % 2 * 255), 4, 4, 20 + k % 2 * 40, 60)
    for k in range(70)]'
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":35,"delays":[200],"total":7000}' \
    "$(jq -c '.working | {frames, delays: (.delays | unique), total: (.delays | add)}' "$m/sheets.json")" "working"
  eq "48x1085" "$(size "$m/sheets/working.png")" "sheet size"
}

test_build_keeps_the_sources_colours() {
  local m src colours
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  draw "$src/idle.png" 'radial("#2e33ff", "#ffffff")'
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  colours="$(probe "$m/sheets/idle.png" 'len({bytes(img.px[i:i + 4]) for i in range(0, len(img.px), 4)})')"
  ((colours > 64)) || eq "more than 64" "$colours" "colours of a gradient"
}
