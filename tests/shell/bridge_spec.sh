# scripts/bridge.sh: the editor's link to the agent's pane, against the fake herdr

BRIDGE="$SKILL/scripts/bridge.sh"

bridge() {
  "$BRIDGE" "$@"
}

test_agent_prints_the_pane_agents_kind() {
  set_agent codex idle
  eq "codex" "$(bridge agent p1)" "codex"
  set_agent claude working
  eq "claude" "$(bridge agent p1)" "claude"
}

test_agent_fails_with_code_5_without_an_agent() {
  set_agent none
  local err code
  err="$(bridge agent p1 2>&1 >/dev/null)"
  code=$?
  eq 5 "$code" "exit code"
  eq "agent_not_found: agent target p1 not found" "$err" "stderr"
}

test_send_prompts_the_agent() {
  set_agent codex idle
  bridge send p1 '[draft] saved "slack #x (y)"' || eq 0 $? "exit code"
  eq '[draft] saved "slack #x (y)"' "$(cat "$FAKE_HERDR_DIR/prompts")" "prompts"
}

test_send_refuses_a_blocked_agent_naming_it() {
  set_agent codex blocked
  local err code
  err="$(bridge send p1 hi 2>&1)"
  code=$?
  eq 3 "$code" "exit code"
  eq "agent_blocked: Codex is waiting on a prompt in its pane" "$err" "stderr"
  [[ ! -e "$FAKE_HERDR_DIR/prompts" ]] || eq "" "$(cat "$FAKE_HERDR_DIR/prompts")" "nothing sent"
}

test_send_waits_for_a_starting_agent_naming_it() {
  set_agent claude idle starting
  local err code
  err="$(bridge send p1 hi 2>&1)"
  code=$?
  eq 4 "$code" "exit code"
  eq "agent_not_ready: Claude is still starting" "$err" "stderr"
}

test_send_names_an_agent_without_a_profile_by_its_kind() {
  set_agent gemini blocked
  eq "agent_blocked: Gemini is waiting on a prompt in its pane" "$(bridge send p1 hi 2>&1)" "stderr"
}

test_send_fails_with_code_5_without_an_agent() {
  set_agent none
  bridge send p1 hi 2>/dev/null
  eq 5 $? "exit code"
}

test_watch_prints_the_kind_then_each_status_change() {
  set_agent codex idle
  "$BRIDGE" watch p1 >"$T/out" 2>"$T/err" &
  local pid=$!
  wait_line "$T/out" idle
  set_agent codex working
  wait_line "$T/out" working
  set_agent codex done
  wait_line "$T/out" done
  kill "$pid"
  wait "$pid" 2>/dev/null
  eq $'agent codex\nidle\nworking\ndone' "$(cat "$T/out")" "output"
}

test_watch_reports_another_agent_taking_over_the_pane() {
  set_agent claude idle
  "$BRIDGE" watch p1 >"$T/out" 2>"$T/err" &
  local pid=$!
  wait_line "$T/out" idle
  # Between agents the pane has none; the watcher keeps trying
  set_agent none
  sleep 0.3
  set_agent codex working
  wait_line "$T/out" working
  kill "$pid"
  wait "$pid" 2>/dev/null
  eq $'agent claude\nidle\nagent codex\nworking' "$(cat "$T/out")" "output"
}

test_watch_stops_its_herdr_wait_when_stopped() {
  set_agent codex idle
  "$BRIDGE" watch p1 >"$T/out" 2>"$T/err" &
  local pid=$!
  wait_line "$T/out" idle
  kill "$pid"
  wait "$pid" 2>/dev/null
  sleep 0.2
  eq "" "$(pgrep -f "fake-herdr/herdr agent wait p1" || true)" "herdr wait processes left"
  eq "" "$(pgrep -f "bridge.sh watch p1" || true)" "watchers left"
}
