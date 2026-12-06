# Sourced by launch.sh: the optional extras a draft pane offers (the agent's
# mascot, the services' own icons), which of them are missing and which were
# offered already. Needs `data` (the data folder) and `kind` (the agent's
# kind) set, and agents.sh sourced.
#
# Each extra is offered once: the marker file in the data folder lists the
# ones offered, "icons" and "mascot:<kind>" per agent. An empty marker stands
# for Claude's mascot and the icons.

# The extras not set up yet, in `missing` (" mascot icons"). The mascot is
# the agent's, for agents that have one; the icons need macOS (fetch-icons.sh
# converts them with sips).
extras_missing() {
  missing=""
  if agent_has_mascot "$kind" && [[ ! -f "$data/mascot/$kind/sheets.json" ]]; then
    missing+=" mascot"
  fi
  if command -v sips >/dev/null && ! compgen -G "$data/icons/*.png" >/dev/null; then
    missing+=" icons"
  fi
}

# The marker's entry for an extra: the mascot is the agent's own
extra_key() {
  if [[ "$1" == mascot ]]; then echo "mascot:$kind"; else echo "$1"; fi
}

# Whether the extra was offered already
extra_offered() {
  local marker="$data/extras-offered" key
  key="$(extra_key "$1")"
  [[ -e "$marker" ]] || return 1
  if [[ ! -s "$marker" ]]; then
    [[ "$key" == mascot:claude || "$key" == icons ]]
    return
  fi
  grep -qxF -- "$key" "$marker"
}

# extras_remember <extra…>: notes them as offered. A data folder that can't be
# written to only means they're offered again.
extras_remember() {
  local marker="$data/extras-offered" item
  mkdir -p "$data" 2>/dev/null || return 0
  if [[ -e "$marker" && ! -s "$marker" ]]; then
    printf 'mascot:claude\nicons\n' >"$marker" 2>/dev/null || return 0
  fi
  for item in "$@"; do
    extra_offered "$item" || extra_key "$item" >>"$marker" 2>/dev/null || return 0
  done
}
