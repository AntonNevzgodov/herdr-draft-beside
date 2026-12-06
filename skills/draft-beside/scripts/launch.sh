#!/usr/bin/env bash
# Runs in a new draft pane: shows the destination's icon, name and
# "Loading…" while Neovim starts, then becomes the editor (exec), so quitting
# the editor closes the pane. Without jq or Neovim 0.12 or newer it offers to
# ask the agent (Claude, Codex) to install them (Enter) or to cancel (Esc).
# Once, it offers the optional extras (the agent's mascot, service icons) as a
# checklist; the mascot of an agent not met before is offered once too.
# open-draft.sh starts it with DRAFT_FILE, DRAFT_AGENT_PANE and
# DRAFT_AGENT_KIND in the environment.
set -uo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
# The extras live outside the skill, so plugin updates keep them (the editor
# and the fetch scripts use the same folder)
data="${XDG_DATA_HOME:-$HOME/.local/share}/draft-beside"
file="${DRAFT_FILE:?DRAFT_FILE is not set}"
agent="${DRAFT_AGENT_PANE:-}"
. "$root/scripts/agents.sh"
. "$root/scripts/extras.sh"
# The agent's kind ("claude", "codex"), asked of herdr when open-draft.sh
# couldn't tell; its name goes in the screens' messages
kind="${DRAFT_AGENT_KIND:-}"
if [[ -z "$kind" && -n "$agent" ]]; then
  kind="$("$root/scripts/bridge.sh" agent "$agent" 2>/dev/null)" || kind=""
fi
agent_label="$(agent_name "$kind")"

# A zsh pane's shell starts with ZDOTDIR pointing at scripts/zdotdir, so it
# hands over to this script before showing a prompt; the editor gets the
# user's own ZDOTDIR back (DRAFT_ZDOTDIR, empty when it wasn't set)
if [[ -n "${DRAFT_ZDOTDIR+set}" ]]; then
  if [[ -n "$DRAFT_ZDOTDIR" ]]; then export ZDOTDIR="$DRAFT_ZDOTDIR"; else unset ZDOTDIR; fi
fi
unset DRAFT_ZDOTDIR DRAFT_FILE DRAFT_LAUNCHER DRAFT_AGENT_KIND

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
  png="$data/icons/${icon:-none}"
  [[ -f "$png" ]] || png="$root/assets/logos/${icon:-none}"
}

# Text widths below count characters, which needs a UTF-8 locale
[[ "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" == *UTF-8* ]] || export LC_CTYPE=en_US.UTF-8

WHITE='38;2;224;226;234' DIM='38;2;122;127;138' GREEN='38;2;142;192;124'
# The checklist's marker is in the agent's colour, like its boxes in the editor
ACCENT="38;2;$(rgb "$(agent_field "$kind" border)")"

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

# screen: setup or extras; state: loading, ask, waiting or failed
screen=setup state=loading request="" asked="" esc="" error=""

render() {
  read -r rows cols < <(stty size 2>/dev/null) || true
  rows="${rows:-24}" cols="${cols:-80}"
  plain=() out=()
  header
  add "" ""
  case "$state" in
    loading) message "$DIM" "Loading…" ;;
    ask)
      if [[ "$screen" == setup ]]; then
        message "$WHITE" "This draft needs $needs"
        add "" ""
        if [[ -n "$agent" ]]; then hints Enter "ask $agent_label to $asked" Esc cancel; else hints Esc close; fi
      else
        message "$WHITE" "Set up the extras?"
        message "$DIM" "Installed on this machine. You won't be asked again."
        add "" ""
        checklist
        add "" ""
        hints "↑↓" move Space toggle Enter "ask $agent_label" Esc "no thanks"
      fi
      ;;
    waiting)
      message "$WHITE" "Asked $agent_label to $asked"
      add "" ""
      hints "" "Waiting…" Esc "$esc"
      ;;
    failed)
      message "$WHITE" "Couldn't reach $agent_label: $error"
      add "" ""
      hints Enter "try again" Esc "$esc"
      ;;
  esac
  # The whole frame goes out in one write, each row overwritten in place
  # rather than the screen cleared first, inside a synchronized update
  # (mode 2026) where the terminal supports it: no flicker between frames
  local n=${#plain[@]} i r top col frame=$'\e[?2026h\e[?25l' seq
  top=$(((rows - n) / 2 + 1))
  ((top >= 1)) || top=1
  for ((r = 1; r <= rows; r++)); do
    printf -v seq '\e[%d;1H\e[2K' "$r"
    frame+="$seq"
    i=$((r - top))
    ((i >= 0 && i < n)) && [[ -n "${plain[i]}" ]] || continue
    col=$(((cols - ${#plain[i]}) / 2 + 1))
    ((col >= 1)) || col=1
    printf -v seq '\e[%dG' "$col"
    frame+="$seq${out[i]}"
  done
  printf '%s\e[?2026l' "$frame"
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
    # An arrow key's escape sequence arrives at once, a lone Esc doesn't:
    # take whatever follows within 0.1 s (dd, as bash 3.2 has no
    # fractional read timeout)
    if [[ "${k:-}" == $'\e' ]]; then
      tty="$(stty -g </dev/tty)"
      stty -icanon -echo min 0 time 1 </dev/tty
      k+="$(dd bs=1 count=2 </dev/tty 2>/dev/null)"
      stty "$tty" </dev/tty
    fi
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
# 0.10.4)", empty when nothing), and what Enter asks the agent to do, in `action`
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

# A screen that asks the agent for something, with <screen>_request (sets
# `request` and `asked`; fails when there's nothing to ask), <screen>_ready
# (checked every 2 s after asking), <screen>_leave (Esc) and <screen>_key
# (any other key while asking)
ask_agent() {
  keyfile="$(mktemp)"
  trap 'rm -f "$keyfile"' EXIT
  trap 'resized=1' WINCH
  state=ask
  render
  while :; do
    if [[ "$state" == waiting ]]; then
      if ! read_key 2; then
        "${screen}_ready" && break
        continue
      fi
    else
      read_key || continue
    fi
    case "$key" in
      $'\e')
        "${screen}_leave"
        break
        ;;
      '')
        [[ -n "$agent" && "$state" != waiting ]] || continue
        if ! "${screen}_request"; then
          "${screen}_leave"
          break
        fi
        if error="$("$root/scripts/bridge.sh" send "$agent" "$request" 2>&1)"; then
          state=waiting
        else
          state=failed error="${error#*: }"
        fi
        render
        ;;
      *)
        [[ "$state" == ask ]] || continue
        "${screen}_key"
        render
        ;;
    esac
  done
  rm -f "$keyfile"
  trap - EXIT WINCH
}

# ── setup: jq or Neovim is missing ─────────────────────────────────────────
# Enter asks the agent to install it and the editor starts once all is there;
# Esc closes the pane

setup_request() {
  request="[draft] setup \"$name\": the draft's pane needs $needs. Install or upgrade what's missing; the draft opens by itself once it's all there."
  asked="$action"
}

# Done once nothing is missing. If jq arrives first, the header can show the
# destination already.
setup_ready() {
  local before="$needs"
  check
  [[ -n "$needs" ]] || return 0
  if [[ "$needs" != "$before" ]]; then
    load_destination
    render
  fi
  return 1
}

setup_leave() {
  exit 0
}

setup_key() {
  :
}

# ── extras: a checklist of the optional extras not set up yet ─────────────
# Each is offered once (extras.sh). Enter asks the agent for the ticked ones
# and the editor starts once they're there; Esc goes on without them.
EXTRA_LABELS=(
  "mascot:$agent_label's mascot on its box"
  "icons:The services' own icons"
)
extras=() ticked=() current=0

# An extra's checklist label, in `label_of`
extra_label() {
  local entry
  for entry in "${EXTRA_LABELS[@]}"; do
    [[ "${entry%%:*}" != "$1" ]] || label_of="${entry#*:}"
  done
}

# The checklist rows, padded to one width so they line up when centred
checklist() {
  local i w=0 row mark dot dot_sgr sgr
  for ((i = 0; i < ${#extras[@]}; i++)); do
    extra_label "${extras[i]}"
    ((${#label_of} <= w)) || w=${#label_of}
  done
  for ((i = 0; i < ${#extras[@]}; i++)); do
    extra_label "${extras[i]}"
    row="$label_of"
    while ((${#row} < w)); do row+=" "; done
    mark=" " dot="○" dot_sgr="$WHITE" sgr="$DIM"
    ((i != current)) || mark="›"
    ((!ticked[i])) || dot="●" dot_sgr="$GREEN" sgr="$WHITE"
    add "$mark $dot $row" "$(printf '\e[%sm%s \e[%sm%s \e[%sm%s\e[0m' "$ACCENT" "$mark" "$dot_sgr" "$dot" "$sgr" "$row")"
  done
}

extras_key() {
  local n=${#extras[@]}
  case "$key" in
    $'\e[A' | $'\eOA') current=$(((current + n - 1) % n)) ;;
    $'\e[B' | $'\eOB') current=$(((current + 1) % n)) ;;
    ' ') ticked[current]=$((!ticked[current])) ;;
  esac
}

extras_request() {
  local i wanted=() list=""
  for ((i = 0; i < ${#extras[@]}; i++)); do
    ((!ticked[i])) || wanted+=("${extras[i]}")
  done
  ((${#wanted[@]})) || return 1
  for ((i = 0; i < ${#wanted[@]}; i++)); do
    ((i == 0)) || list+=$([[ $i == $((${#wanted[@]} - 1)) ]] && echo " and " || echo ", ")
    case "${wanted[i]}" in
      mascot) list+="$agent_label's mascot" ;;
      icons) list+="the services' own icons" ;;
    esac
  done
  requested="${wanted[*]}"
  asked="set them up"
  ((${#wanted[@]} > 1)) || asked="set it up"
  request="[draft] extras \"$name\": the user wants $list. Set ${asked#set }; the draft opens by itself once they're there."
}

extras_ready() {
  local item
  extras_missing
  for item in $requested; do
    [[ "$missing" != *"$item"* ]] || return 1
  done
}

extras_leave() {
  :
}

offer_extras() {
  local item
  [[ -n "$agent" ]] || return 0
  extras_missing
  for item in $missing; do
    extra_offered "$item" || extras+=("$item") ticked+=(1)
  done
  ((${#extras[@]})) || return 0
  extras_remember "${extras[@]}"
  screen=extras esc="open the draft"
  ask_agent
}

# A mascot found at the top of the data folder's mascot/ is Claude's; filed
# under mascot/claude/ before anything looks for it
"$root/scripts/fetch-mascot.sh" --migrate >/dev/null 2>&1 || true
load_destination
check
if [[ -n "$needs" ]]; then
  screen=setup esc=cancel asked="$action"
  ask_agent
fi
offer_extras
state=loading
render

# Only the client's own init file: no user config, shada, swap or log file
exec env DRAFT_AGENT_PANE="$agent" DRAFT_AGENT_KIND="$kind" NVIM_LOG_FILE=/dev/null \
  nvim --clean -n -i NONE -u "$root/nvim/init.lua" "$file"
