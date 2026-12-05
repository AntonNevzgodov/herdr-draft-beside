#!/usr/bin/env bash
# Runs in a new draft pane: shows the destination's icon, name and
# "Loading…" while Neovim starts, then becomes the editor (exec), so quitting
# the editor closes the pane. Without jq or Neovim 0.12 or newer it offers to
# ask Claude to install them (Enter) or to cancel (Esc). open-draft.sh starts
# it with DRAFT_FILE and DRAFT_AGENT_PANE in the environment.
set -uo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
file="${DRAFT_FILE:?DRAFT_FILE is not set}"
agent="${DRAFT_AGENT_PANE:-}"

# A zsh pane's shell starts with ZDOTDIR pointing at scripts/zdotdir, so it
# hands over to this script before showing a prompt; the editor gets the
# user's own ZDOTDIR back (DRAFT_ZDOTDIR, empty when it wasn't set)
if [[ -n "${DRAFT_ZDOTDIR+set}" ]]; then
  if [[ -n "$DRAFT_ZDOTDIR" ]]; then export ZDOTDIR="$DRAFT_ZDOTDIR"; else unset ZDOTDIR; fi
fi
unset DRAFT_ZDOTDIR DRAFT_FILE DRAFT_LAUNCHER

# Kitty graphics with a Unicode placeholder, as the editor draws its header
# logo: the PNG is sent once as a 2x1-cell virtual placement, then two
# placeholder cells whose 24-bit foreground is the image id show it
PLACEHOLDER=$'\xf4\x8e\xbb\xae'
ROW0_COL0=$'\xcc\x85\xcc\x85'

send_image() {
  local png="$1" id="$2" data chunk more first=1
  data="$(base64 <"$png" | tr -d '\n')"
  while [[ -n "$data" ]]; do
    chunk="${data:0:4096}" data="${data:4096}"
    more=$([[ -n "$data" ]] && echo 1 || echo 0)
    if ((first)); then
      printf '\e_Ga=T,U=1,f=100,t=d,i=%d,c=2,r=1,q=2,m=%d;%s\e\\' "$id" "$more" "$chunk"
      first=0
    else
      printf '\e_Gm=%d;%s\e\\' "$more" "$chunk"
    fi
  done
}

rgb() {
  local hex="${1#\#}"
  printf '%d;%d;%d' "0x${hex:0:2}" "0x${hex:2:2}" "0x${hex:4:2}"
}

name="$(basename "$file" .md)"
label="" color="#b0b4bc" png="" id="" sent=0 loaded=0

# The destination's label, colour and icon (assets/destinations.json). Until
# jq is there the header is just "DRAFT-BESIDE".
load_destination() {
  local icon=""
  ((!loaded)) && command -v jq >/dev/null || return 0
  loaded=1
  IFS=$'\t' read -r label color icon id < <(jq -r --arg d "${name%% *}" \
    '.[$d] // empty | [.label, .color, .icon, .image_id] | @tsv' "$root/assets/destinations.json" 2>/dev/null)
  label="${label:-DRAFT}" color="${color:-#b0b4bc}"
  png="$root/assets/logos/overrides/${icon:-none}"
  [[ -f "$png" ]] || png="$root/assets/logos/${icon:-none}"
}

# Text widths below count characters, which needs a UTF-8 locale
[[ "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" == *UTF-8* ]] || export LC_CTYPE=en_US.UTF-8

WHITE='38;2;224;226;234' DIM='38;2;122;127;138'

# ── the screen: centred lines, rebuilt for the pane's current size ─────────
# Each line has its plain text (for its width) and what is printed
plain=() out=()
add() {
  plain+=("$1") out+=("$2")
}

# "DRAFT-BESIDE · [icon] LABEL"; without the prefix when the pane is narrow
header() {
  local brand="DRAFT-BESIDE · " cells="   " glyph=""
  if [[ -z "$label" ]]; then
    add "DRAFT-BESIDE" "$(printf '\e[%sm%s\e[0m' "$WHITE" "DRAFT-BESIDE")"
    return
  fi
  if [[ -f "$png" ]]; then
    ((sent)) || send_image "$png" "$id"
    sent=1
    glyph="$(printf '\e[38;2;%sm%s%s%s\e[39m ' "$(rgb "$(printf '#%06x' "$id")")" "$PLACEHOLDER" "$ROW0_COL0" "$PLACEHOLDER")"
  fi
  ((${#brand} + ${#cells} + ${#label} <= cols - 2)) || brand=""
  add "$brand$cells$label" "$(printf '\e[%sm%s\e[0m%s\e[1;38;2;%sm%s\e[0m' "$WHITE" "$brand" "${glyph:-$cells}" "$(rgb "$color")" "$label")"
}

# Word-wraps text to the pane's width into the array `wrapped`
wrap() {
  local max=$((cols - 2)) line="" word
  wrapped=()
  ((max >= 8)) || max=8
  for word in $1; do
    if [[ -z "$line" ]]; then
      line="$word"
    elif ((${#line} + 1 + ${#word} <= max)); then
      line+=" $word"
    else
      wrapped+=("$line")
      line="$word"
    fi
  done
  [[ -z "$line" ]] || wrapped+=("$line")
}

# A message, word-wrapped to the pane's width
message() {
  local sgr="$1" line
  wrap "$2"
  for line in "${wrapped[@]}"; do
    add "$line" "$(printf '\e[%sm%s\e[0m' "$sgr" "$line")"
  done
}

# Key hints "Key  action · Key  action": keys white, the rest dim. When they
# don't fit side by side, one hint per line, itself wrapped if it must be.
# An empty key is a plain note.
hints() {
  local i j key action text="" shown="" line first
  for ((i = 1; i < $#; i += 2)); do
    j=$((i + 1)) key="${!i}" action="${!j}"
    text+="${text:+  ·  }${key:+$key  }$action"
    shown+="${shown:+$(printf '\e[%sm  ·  \e[0m' "$DIM")}$(printf '\e[%sm%s\e[%sm%s\e[0m' "$WHITE" "${key:+$key  }" "$DIM" "$action")"
  done
  if ((${#text} <= cols - 2)); then
    add "$text" "$shown"
    return
  fi
  for ((i = 1; i < $#; i += 2)); do
    j=$((i + 1)) key="${!i}" action="${!j}"
    wrap "${key:+$key  }$action"
    first=1
    for line in "${wrapped[@]}"; do
      if ((first)) && [[ -n "$key" ]]; then
        add "$line" "$(printf '\e[%sm%s\e[%sm%s\e[0m' "$WHITE" "$key" "$DIM" "${line#"$key"}")"
      else
        add "$line" "$(printf '\e[%sm%s\e[0m' "$DIM" "$line")"
      fi
      first=0
    done
  done
}

state=loading needs="" action="" asked="" error=""

render() {
  read -r rows cols < <(stty size 2>/dev/null) || true
  rows="${rows:-24}" cols="${cols:-80}"
  plain=() out=()
  header
  add "" ""
  case "$state" in
    loading) message "$DIM" "Loading…" ;;
    ask)
      message "$WHITE" "This draft needs $needs"
      add "" ""
      if [[ -n "$agent" ]]; then hints Enter "ask Claude to $action" Esc cancel; else hints Esc close; fi
      ;;
    waiting)
      message "$WHITE" "Asked Claude to $asked"
      add "" ""
      hints "" "Waiting…" Esc cancel
      ;;
    failed)
      message "$WHITE" "Couldn't reach Claude: $error"
      add "" ""
      hints Enter "try again" Esc cancel
      ;;
  esac
  local n=${#plain[@]} i top col
  top=$(((rows - n) / 2 + 1))
  ((top >= 1)) || top=1
  printf '\e[?25l\e[2J'
  for ((i = 0; i < n; i++)); do
    [[ -n "${plain[i]}" ]] || continue
    col=$(((cols - ${#plain[i]}) / 2 + 1))
    ((col >= 1)) || col=1
    printf '\e[%d;%dH%s' "$((top + i))" "$col" "${out[i]}"
  done
}

# The installed Neovim's version ("0.12.7"), empty without one
nvim_version() {
  command -v nvim >/dev/null || return 0
  NVIM_LOG_FILE=/dev/null nvim --version 2>/dev/null | head -1 | sed -n 's/^NVIM v\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\).*/\1/p'
}

# The editor needs Neovim 0.12 or newer
fresh() {
  local v="$1" major minor
  [[ -n "$v" ]] || return 1
  major="${v%%.*}" minor="${v#*.}" minor="${minor%%.*}"
  ((major > 0 || minor >= 12))
}

# Reads one key into `key` (status > 128 when the optional timeout in seconds
# runs out). bash only handles a signal once its own `read` returns, so the
# key is read in a child process while this one `wait`s for it: a resize
# (SIGWINCH) interrupts the wait at once, the screen is redrawn, and the wait
# goes on.
resized=0

read_key() {
  local pid rc
  (
    IFS= read -rsn1 ${1:+-t "$1"} k </dev/tty
    rc=$?
    printf '%s' "${k:-}" >"$keyfile"
    exit "$rc"
  ) &
  pid=$!
  while :; do
    wait "$pid"
    rc=$?
    if ((resized)); then
      resized=0
      render
    fi
    # Interrupted by the resize: the child is still waiting for its key
    ((rc > 128)) && kill -0 "$pid" 2>/dev/null && continue
    break
  done
  key="$(cat "$keyfile")"
  return "$rc"
}

# What the draft still needs, in `needs` ("jq and Neovim 0.12 or newer (found
# 0.10.4)", empty when nothing), and what Enter asks Claude to do, in `action`
check() {
  local found nvim=""
  found="$(nvim_version)"
  fresh "$found" || nvim="Neovim 0.12 or newer ($([[ -n "$found" ]] && echo "found $found" || echo "not installed"))"
  needs="$nvim" action="install it"
  if ! command -v jq >/dev/null; then
    needs="jq${nvim:+ and $nvim}"
    [[ -z "$nvim" ]] || action="install them"
  elif [[ -n "$found" ]]; then
    action="upgrade it"
  fi
}

# Something is missing: Enter asks Claude to install it, then the screen waits
# and starts the editor once all is there (checked every 2 s); Esc closes the
# pane
setup() {
  keyfile="$(mktemp)"
  trap 'rm -f "$keyfile"' EXIT
  trap 'resized=1' WINCH
  state=ask
  render
  while :; do
    if [[ "$state" == waiting ]]; then
      if ! read_key 2; then
        local before="$needs"
        check
        if [[ -z "$needs" ]]; then
          rm -f "$keyfile"
          trap - EXIT WINCH
          return 0
        fi
        # One of them arrived: the header can show the destination now
        if [[ "$needs" != "$before" ]]; then
          load_destination
          render
        fi
        continue
      fi
    else
      read_key || continue
    fi
    case "$key" in
      $'\e') exit 0 ;;
      '')
        [[ -n "$agent" && "$state" != waiting ]] || continue
        if error="$("$root/scripts/bridge.sh" send "$agent" "[draft] setup \"$name\": the draft's pane needs $needs. Install or upgrade what's missing; the draft opens by itself once it's all there." 2>&1)"; then
          state=waiting asked="$action"
        else
          state=failed error="${error#*: }"
        fi
        render
        ;;
    esac
  done
}

load_destination
check
[[ -z "$needs" ]] || setup
state=loading
render

# Only the client's own init file: no user config, shada, swap or log file
exec env DRAFT_AGENT_PANE="$agent" NVIM_LOG_FILE=/dev/null \
  nvim --clean -n -i NONE -u "$root/nvim/init.lua" "$file"
