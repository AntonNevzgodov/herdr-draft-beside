# scripts/caller.sh: the pane of the agent running open-draft.sh. Claude Code
# runs commands in its pane; Codex runs them in a daemon whose HERDR_PANE_ID
# can be another pane's, so a Codex command is placed by its thread.

caller() {
  . "$SKILL/scripts/caller.sh"
  caller_pane
}

# agents <pane:kind:status:cwd[:thread]>…: herdr's agent list
agents() {
  local spec json="[]" pane kind status cwd thread
  for spec in "$@"; do
    IFS=: read -r pane kind status cwd thread <<<"$spec"
    json="$(jq -c --arg p "w1:$pane" --arg k "$kind" --arg s "$status" --arg c "$cwd" --arg t "$thread" \
      '. + [{agent: $k, agent_status: $s, cwd: $c, foreground_cwd: $c, pane_id: $p,
        agent_session: (if $t == "" then null else {agent: $k, kind: "id", value: $t} end)}]' <<<"$json")"
  done
  jq -c '{id: "cli:agent:list", result: {agents: .}}' <<<"$json" >"$FAKE_HERDR_DIR/agents"
}

test_claude_code_is_in_its_own_pane() {
  eq "w1:p1" "$(HERDR_PANE_ID=w1:p1 caller)" "pane"
}

test_draft_agent_pane_names_the_pane_outright() {
  eq "w1:p7" "$(DRAFT_AGENT_PANE=w1:p7 HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_is_found_by_its_thread() {
  agents "p1:codex:working:/repo:t0" "p2:codex:working:/repo:t1" "p3:claude:working:/repo"
  eq "w1:p2" "$(cd / && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_without_a_known_thread_is_the_one_at_work_here() {
  mkdir -p "$T/repo"
  agents "p1:codex:idle:$T/repo" "p2:codex:working:$T/repo" "p3:codex:working:/elsewhere" "p4:claude:working:$T/repo"
  eq "w1:p2" "$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller)" "pane"
}

test_codex_at_work_in_two_panes_here_is_not_guessed() {
  mkdir -p "$T/repo"
  agents "p1:codex:working:$T/repo" "p2:codex:blocked:$T/repo"
  local err
  err="$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller 2>&1)"
  eq 1 $? "exit code"
  has "(w1:p1 w1:p2); set DRAFT_AGENT_PANE" "$err" "message"
}

test_codex_with_no_pane_at_work_here_fails() {
  mkdir -p "$T/repo"
  agents "p1:codex:idle:$T/repo"
  local err
  err="$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller 2>&1)"
  eq 1 $? "exit code"
  has "no Codex pane at work in $T/repo" "$err" "message"
}
