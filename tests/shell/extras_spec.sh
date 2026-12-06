# scripts/extras.sh: which optional extras a draft pane still offers

extras() {
  data="$XDG_DATA_HOME/draft-beside" kind="$1"
  . "$SKILL/scripts/agents.sh"
  . "$SKILL/scripts/extras.sh"
}

test_the_mascot_is_missing_until_the_agents_own_is_built() {
  extras codex
  extras_missing
  has mascot "$missing" "codex, nothing built"
  mkdir -p "$data/mascot/claude" && echo '{}' >"$data/mascot/claude/sheets.json"
  extras_missing
  has mascot "$missing" "codex, Claude's built"
  mkdir -p "$data/mascot/codex" && echo '{}' >"$data/mascot/codex/sheets.json"
  extras_missing
  lacks mascot "$missing" "codex, its own built"
}

test_no_mascot_is_offered_for_an_agent_without_one() {
  extras gemini
  extras_missing
  lacks mascot "$missing" "gemini"
  extras ""
  extras_missing
  lacks mascot "$missing" "no agent"
}

test_offered_extras_are_remembered_per_agent() {
  extras codex
  extra_offered mascot && eq no yes "offered before anything"
  extras_remember mascot icons
  extra_offered mascot || eq yes no "codex mascot remembered"
  extra_offered icons || eq yes no "icons remembered"
  extras claude
  extra_offered mascot && eq no yes "Claude's mascot not offered yet"
  extras_remember mascot
  extras_remember mascot
  eq $'mascot:codex\nicons\nmascot:claude' "$(cat "$data/extras-offered")" "marker, without repeats"
}

test_an_empty_marker_stands_for_claudes_mascot_and_the_icons() {
  extras claude
  mkdir -p "$data" && : >"$data/extras-offered"
  extra_offered mascot || eq yes no "Claude's mascot"
  extra_offered icons || eq yes no "icons"
  extras codex
  extra_offered mascot && eq no yes "codex mascot"
  extras_remember mascot
  eq $'mascot:claude\nicons\nmascot:codex' "$(cat "$data/extras-offered")" "marker keeps what it stood for"
}
