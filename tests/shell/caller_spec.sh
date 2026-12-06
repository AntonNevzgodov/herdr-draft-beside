# scripts/caller.sh: the pane of the agent running open-draft.sh. Claude Code
# runs commands in its pane; Codex usually runs them in a shared daemon whose
# HERDR_PANE_ID can be another pane's, so a Codex command's HERDR_PANE_ID
# counts only when that pane's shell is one of its ancestors.

caller() {
  . "$SKILL/scripts/caller.sh"
  caller_pane
}

# agents <pane:kind:status:cwd[:thread]>…: herdr's agent list, where a thread
# is the session herdr has recorded for the pane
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

# process <pane> <shell pid> [argv…]: herdr's process info for the pane, its
# foreground process running argv (codex when none is given)
process() {
  local pane="w1:$1" shell="$2"
  shift 2
  (($#)) || set -- codex
  mkdir -p "$FAKE_HERDR_DIR/process-info"
  jq -cn --arg p "$pane" --argjson s "$shell" '$ARGS.positional as $a
    | {id: "cli:pane:process-info", result: {type: "process_info", process_info: {pane_id: $p,
        shell_pid: $s, foreground_process_group_id: 70000, foreground_processes: [{
          pid: 70000, argv: $a, argv0: $a[0], name: $a[0], cmdline: ($a | join(" "))}]}}}' \
    --args "$@" >"$FAKE_HERDR_DIR/process-info/$pane"
}

# A pid that isn't one of the test's ancestors: the shell of a pane the
# command doesn't run in, like that of the pane a Codex daemon started from
elsewhere=999999

test_claude_code_is_in_its_own_pane() {
  eq "w1:p1" "$(HERDR_PANE_ID=w1:p1 caller)" "pane"
}

test_draft_agent_pane_names_the_pane_outright() {
  eq "w1:p7" "$(DRAFT_AGENT_PANE=w1:p7 HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_without_the_daemon_is_in_the_pane_whose_shell_runs_it() {
  agents "p1:codex:working:/elsewhere" "p2:codex:working:/elsewhere"
  process p1 $$
  process p2 $elsewhere
  eq "w1:p1" "$(HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_under_the_daemon_ignores_the_daemons_pane() {
  mkdir -p "$T/repo"
  agents "p1:codex:idle:$T/repo:t1" "p2:codex:working:$T/repo"
  process p1 $elsewhere
  process p2 $elsewhere
  eq "w1:p2" "$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_under_the_daemon_ignores_the_session_herdr_recorded() {
  # herdr's Codex hook runs in the daemon too, so it records every session on
  # the daemon's pane: here p1 holds t1, which runs in p2
  mkdir -p "$T/repo"
  agents "p1:codex:working:/elsewhere:t1" "p2:codex:working:$T/repo"
  process p1 $elsewhere
  process p2 $elsewhere
  eq "w1:p2" "$(cd "$T/repo" && HERDR_PANE_ID=w1:gone CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_resuming_this_thread_is_found_by_its_command_line() {
  mkdir -p "$T/repo"
  agents "p1:codex:working:$T/repo" "p2:codex:working:$T/repo" "p3:codex:working:$T/repo"
  process p1 $elsewhere codex resume t0
  process p2 $elsewhere codex resume t1
  process p3 $elsewhere codex
  eq "w1:p2" "$(cd "$T/repo" && HERDR_PANE_ID=w1:gone CODEX_THREAD_ID=t1 caller)" "pane"
}

test_codex_without_a_resume_is_the_one_at_work_here() {
  mkdir -p "$T/repo"
  agents "p1:codex:idle:$T/repo" "p2:codex:working:$T/repo" "p3:codex:working:/elsewhere" "p4:claude:working:$T/repo"
  process p1 $elsewhere codex resume t0
  process p2 $elsewhere
  process p3 $elsewhere
  eq "w1:p2" "$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller)" "pane"
}

test_codex_at_work_in_two_panes_here_is_not_guessed() {
  mkdir -p "$T/repo"
  agents "p1:codex:working:$T/repo" "p2:codex:blocked:$T/repo"
  process p1 $elsewhere
  process p2 $elsewhere
  local err
  err="$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller 2>&1)"
  eq 1 $? "exit code"
  has "(w1:p1 w1:p2); set DRAFT_AGENT_PANE" "$err" "message"
}

test_codex_with_no_pane_at_work_here_fails() {
  mkdir -p "$T/repo"
  agents "p1:codex:idle:$T/repo"
  process p1 $elsewhere
  local err
  err="$(cd "$T/repo" && HERDR_PANE_ID=w1:p1 CODEX_THREAD_ID=t9 caller 2>&1)"
  eq 1 $? "exit code"
  has "no Codex pane at work in $T/repo" "$err" "message"
}
