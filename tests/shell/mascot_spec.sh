# scripts/fetch-mascot.sh and build-mascot.py: a mascot per agent in the data
# folder, built as sprite sheets (no downloads here)

mascot_dir() {
  echo "$XDG_DATA_HOME/draft-beside/mascot"
}

need_magick() {
  command -v magick >/dev/null || { echo "(skipped: no ImageMagick)"; return 1; }
}

# A 64x64 still: a blue circle
circle() {
  magick -size 64x64 xc:none -fill '#2e33ff' -draw 'circle 32,32 32,8' "$1"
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
  need_magick || return 0
  local m
  m="$(mascot_dir)/codex"
  mkdir -p "$m/src" "$m/frames"
  circle "$m/src/idle.png"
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
}

test_build_needs_an_agent() {
  python3 "$SKILL/scripts/build-mascot.py" 2>/dev/null
  eq 1 $? "exit code"
}

test_build_stacks_slot_sized_frames_into_a_sheet_per_state() {
  need_magick || return 0
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  circle "$src/idle.png"
  magick -delay 10 \( -size 64x64 xc:none -fill '#2e33ff' -draw 'circle 32,32 32,8' \) \
    \( -size 64x64 xc:none -fill '#ff8800' -draw 'rectangle 8,8 56,56' \) "$src/working.gif"
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"idle":{"sheet":"sheets/idle.png","frames":1,"cols":3},"working":{"sheet":"sheets/working.png","frames":2,"cols":3}}' \
    "$(jq -c 'map_values({sheet, frames, cols})' "$m/sheets.json")" "sheets.json"
  eq "48x31 48x62" "$(magick identify -format '%wx%h ' "$m/sheets/idle.png" "$m/sheets/working.png" | sed 's/ $//')" "sheet sizes"
  eq "[100,100]" "$(jq -c .working.delays "$m/sheets.json")" "delays"
  # The second row is the second frame: orange in its middle
  eq "srgba(255,136,0,1)" "$(magick "$m/sheets/working.png" -format '%[pixel:p{24,46}]' info:)" "second row"
  eq "idle.png working.png" "$(cd "$m/sheets" && echo *)" "only the sheets"
}

test_build_merges_frames_that_look_the_same_into_one_shown_longer() {
  need_magick || return 0
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # The second frame differs by one pixel, the third is new, the fourth repeats it
  magick -delay 10 \( -size 64x64 xc:none -fill '#2e33ff' -draw 'circle 32,32 32,8' \) \
    \( -size 64x64 xc:none -fill '#2e33ff' -draw 'circle 32,32 32,8' -fill '#2e33fe' -draw 'point 32,32' \) \
    \( -size 64x64 xc:none -fill '#ff8800' -draw 'rectangle 8,8 56,56' \) \
    \( -size 64x64 xc:none -fill '#ff8800' -draw 'rectangle 8,8 56,56' \) "$src/working.gif"
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":2,"delays":[200,200]}' "$(jq -c '.working | {frames, delays}' "$m/sheets.json")" "working"
  eq "48x62" "$(magick identify -format '%wx%h' "$m/sheets/working.png")" "sheet size"
}

test_build_keeps_frames_that_differ_only_in_shading() {
  need_magick || return 0
  local m src
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # The circle's blue lightens a little each frame
  magick -delay 10 \( -size 64x64 xc:none -fill '#2e33ff' -draw 'circle 32,32 32,8' \) \
    \( -size 64x64 xc:none -fill '#3238ff' -draw 'circle 32,32 32,8' \) \
    \( -size 64x64 xc:none -fill '#363dff' -draw 'circle 32,32 32,8' \) "$src/working.gif"
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":3,"delays":[100,100,100]}' "$(jq -c '.working | {frames, delays}' "$m/sheets.json")" "working"
}

test_build_keeps_at_most_64_frames_each_shown_for_those_it_stands_for() {
  need_magick || return 0
  local m src frames=() k
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  # 70 frames, each unlike the one before
  for ((k = 0; k < 70; k++)); do
    frames+=(\( -size 64x64 xc:none -fill "rgb($((k * 3)),$((255 - k * 3)),$((k % 2 * 255)))" -draw "rectangle 4,4 $((20 + k % 2 * 40)),60" \))
  done
  magick -delay 10 "${frames[@]}" "$src/working.gif"
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  eq '{"frames":35,"delays":[200],"total":7000}' \
    "$(jq -c '.working | {frames, delays: (.delays | unique), total: (.delays | add)}' "$m/sheets.json")" "working"
  eq "48x1085" "$(magick identify -format '%wx%h' "$m/sheets/working.png")" "sheet size"
}

test_build_keeps_the_sources_colours() {
  need_magick || return 0
  local m src colours
  m="$(mascot_dir)/codex" src="$(mascot_dir)/codex/src"
  mkdir -p "$src"
  magick -size 64x64 radial-gradient:'#2e33ff-#ffffff' "$src/idle.png"
  python3 "$SKILL/scripts/build-mascot.py" codex >/dev/null || eq 0 $? "exit code"
  colours="$(magick "$m/sheets/idle.png" -format '%k' info:)"
  ((colours > 64)) || eq "more than 64" "$colours" "colours of a gradient"
}
