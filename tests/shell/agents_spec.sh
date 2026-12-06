# scripts/agents.sh: agent profiles read without jq

test_agent_name_uses_the_profile_else_the_capitalised_kind() {
  . "$SKILL/scripts/agents.sh"
  eq "Claude" "$(agent_name claude)" "claude"
  eq "Codex" "$(agent_name codex)" "codex"
  eq "Gemini" "$(agent_name gemini)" "a kind without a profile"
  eq "the agent" "$(agent_name "")" "no kind"
  eq "the agent" "$(agent_name 'x" y')" "not a kind"
}

test_agent_field_falls_back_to_the_default_profile() {
  . "$SKILL/scripts/agents.sh"
  eq "#d77757" "$(agent_field claude border)" "claude border"
  eq "#7f8cff" "$(agent_field codex border)" "codex border"
  eq "$(agent_field default border)" "$(agent_field gemini border)" "gemini border"
  eq "" "$(agent_field codex mascot_body)" "a null field"
}

test_agent_has_mascot_only_for_profiles_with_an_image_id() {
  . "$SKILL/scripts/agents.sh"
  agent_has_mascot claude || eq yes no "claude has a mascot"
  agent_has_mascot codex || eq yes no "codex has a mascot"
  ! agent_has_mascot gemini || eq no yes "gemini has none"
  ! agent_has_mascot default || eq no yes "the default profile has none"
}

test_agent_kind_of_reads_the_agent_object_not_other_strings() {
  . "$SKILL/scripts/agents.sh"
  set_agent codex idle
  eq "codex" "$(agent_kind_of "$(herdr agent get p1)")" "from agent get"
  eq "" "$(agent_kind_of '{"error":{"code":"agent_not_found","message":"\"agent\":{\"agent\":\"x\""}}')" "from an error"
}

test_agents_json_is_valid_with_one_line_per_profile() {
  local kinds lines
  kinds="$(jq -r 'keys | length' "$SKILL/assets/agents.json")"
  lines="$(grep -c '^[[:space:]]*"[a-z]*": {.*}' "$SKILL/assets/agents.json")"
  eq "$kinds" "$lines" "profiles on lines of their own"
  eq "true" "$(jq '[.[] | has("name") and has("border") and has("text") and has("glyph") and has("working") and has("mascot_image_id")] | all' "$SKILL/assets/agents.json")" "every field in every profile"
}

test_mascot_image_id_ranges_stay_apart() {
  # An image per state from each agent's id, 512 ids apart, and apart from the
  # destination logos
  eq "" "$(jq -r '[.[] | .mascot_image_id | select(. != null)] | sort | . as $ids
    | range(1; length) | select($ids[.] - $ids[. - 1] < 512)' "$SKILL/assets/agents.json")" "id ranges overlap"
  eq "" "$(jq -r --slurpfile d "$SKILL/assets/destinations.json" '[.[] | .mascot_image_id | select(. != null)]
    | .[] as $m | $d[0][] | select(.image_id >= $m and .image_id < $m + 512) | .image_id' "$SKILL/assets/agents.json")" "a logo id in a mascot range"
}
