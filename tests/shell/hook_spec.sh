# hooks/draft-reply.sh: every [draft] request gets its reply file before the
# agent stops. Claude Code and Codex send the same hook events, with their
# own tool inputs (Codex edits files with apply_patch, whose input is the patch).

hook() {
  CLAUDE_PLUGIN_DATA="$T/plugin" "$REPO/hooks/draft-reply.sh" "$1"
}

prompt() {
  jq -n --arg p "$1" '{session_id: "s1", hook_event_name: "UserPromptSubmit", prompt: $p}' | hook prompt
}

tool() {
  jq -n --arg n "$1" --argjson i "$2" '{session_id: "s1", hook_event_name: "PostToolUse", tool_name: $n, tool_input: $i}' | hook tool
}

stop() {
  jq -n --argjson a "${1:-false}" '{session_id: "s1", hook_event_name: "Stop", stop_hook_active: $a}' | hook stop
}

test_stop_sends_the_agent_back_for_a_missing_reply() {
  prompt '[draft] saved "slack #general (release notes)"'
  local out
  out="$(stop)"
  eq block "$(jq -r .decision <<<"$out")" "decision"
  has '"slack #general (release notes)"' "$(jq -r .reason <<<"$out")" "reason"
}

test_messages_naming_a_diff_are_requests_too() {
  prompt '[draft] saved "text (a)": lines 3-4 changed (diff in .text (a).diff)'
  prompt '[draft] saved "text (b)": no changes since your last look'
  prompt '[draft] note "text (c)" [lines 2 changed, diff in .text (c).diff]: shorter'
  local out
  out="$(stop)"
  has '"text (a)", "text (b)", "text (c)"' "$(jq -r .reason <<<"$out")" "reason"
}

test_stop_lets_the_agent_stop_once_it_was_sent_back() {
  prompt '[draft] note "text (x)": shorter'
  eq "" "$(stop true)" "output"
  eq "" "$(stop)" "output on the next stop"
}

test_claude_write_of_the_reply_clears_it() {
  prompt '[draft] ask "email @ann (hi)" line 1:1-3 («Hi»): warmer?'
  tool Write '{"file_path": "/tmp/s/.email @ann (hi).reply", "content": "Warmer now."}'
  eq "" "$(stop)" "output"
}

test_codex_apply_patch_of_the_reply_clears_it() {
  prompt '[draft] saved "github owner.repo#42 (fix)"'
  tool apply_patch "$(jq -n '{command: "*** Begin Patch\n*** Add File: /tmp/d/.github owner.repo#42 (fix).reply\n+Looks good.\n*** End Patch\n"}')"
  eq "" "$(stop)" "output"
}

test_codex_shell_write_of_the_reply_clears_it() {
  prompt '[draft] saved "commit (hook)"'
  tool Bash '{"command": "printf %s\\\\n Done > /tmp/d/.commit\\\\ \\\\(hook\\\\).reply"}'
  eq "" "$(stop)" "output"
}

test_only_the_draft_written_is_cleared() {
  prompt '[draft] saved "text (a)"'
  prompt '[draft] saved "text (b)"'
  tool Write '{"file_path": "/tmp/s/.text (a).reply"}'
  has '"text (b)"' "$(stop | jq -r .reason)" "reason"
}

test_other_prompts_and_tools_change_nothing() {
  prompt 'please look at the draft'
  eq "" "$(stop)" "output without a request"
  prompt '[draft] saved "text (a)"'
  tool Write '{"file_path": "/tmp/s/text (a).md"}'
  eq block "$(stop | jq -r .decision)" "the draft itself isn't the reply"
}

test_sessions_are_kept_apart() {
  prompt '[draft] saved "text (a)"'
  eq "" "$(jq -n '{session_id: "s2", stop_hook_active: false}' | hook stop)" "another session's stop"
}
