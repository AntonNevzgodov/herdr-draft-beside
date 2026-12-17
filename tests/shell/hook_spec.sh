# hooks/draft-reply.sh: hands a hook event to the installed editor, but
# leaves before starting anything when there's nothing to do, since every
# prompt and stop of every session runs it.

# A copy of the plugin in $T/plugin whose installed editor records each run:
# its arguments in $T/runs, its stdin in $T/stdin
setup() {
  mkdir -p "$T/plugin/.claude-plugin" "$T/plugin/hooks" "$T/plugin/skills/draft-beside/scripts"
  printf '{\n  "name": "draft-beside",\n  "version": "1.2.3"\n}\n' >"$T/plugin/.claude-plugin/plugin.json"
  cp "$REPO/hooks/draft-reply.sh" "$T/plugin/hooks/"
  cp "$SKILL/scripts/install.sh" "$T/plugin/skills/draft-beside/scripts/"
  bin="$T/data/draft-beside/bin/1.2.3"
  mkdir -p "$bin"
  printf '#!/bin/sh\necho "$*" >>"%s/runs"\ncat >"%s/stdin"\n' "$T" "$T" >"$bin/draft-editor"
  chmod +x "$bin/draft-editor"
  export CLAUDE_PLUGIN_DATA="$T/plugin-data"
}

hook() {
  "$T/plugin/hooks/draft-reply.sh" "$@"
}

runs() {
  cat "$T/runs" 2>/dev/null
}

test_a_prompt_that_isnt_a_draft_request_starts_nothing() {
  setup
  hook prompt <<<'{"session_id":"s1","prompt":"fix the [draft]s folder"}'
  eq 0 $? "exit code"
  eq "" "$(runs)" "editor runs"
}

test_a_draft_request_reaches_the_editor_as_it_came() {
  setup
  input='{"session_id":"s1","prompt":"[draft] saved \"notes\": no changes since your last look"}'
  hook prompt <<<"$input"
  eq "hook prompt" "$(runs)" "editor runs"
  eq "$input" "$(cat "$T/stdin")" "its stdin"
}

test_a_stop_with_no_request_pending_starts_nothing() {
  setup
  hook stop <<<'{"session_id":"s1","last_assistant_message":"Done."}'
  mkdir -p "$CLAUDE_PLUGIN_DATA/pending"
  hook stop <<<'{"session_id":"s1","last_assistant_message":"Done."}'
  eq "" "$(runs)" "editor runs"
}

test_a_stop_with_a_request_pending_reaches_the_editor() {
  setup
  mkdir -p "$CLAUDE_PLUGIN_DATA/pending"
  echo notes >"$CLAUDE_PLUGIN_DATA/pending/s1"
  hook stop <<<'{"session_id":"s1","last_assistant_message":"Done."}'
  eq "hook stop" "$(runs)" "editor runs"
  has '"last_assistant_message":"Done."' "$(cat "$T/stdin")" "its stdin"
}

test_without_plugin_data_the_pending_requests_are_in_the_temp_folder() {
  setup
  unset CLAUDE_PLUGIN_DATA
  export TMPDIR="$T/tmp/"
  mkdir -p "$T/tmp/draft-beside/pending"
  hook stop <<<'{}'
  eq "" "$(runs)" "nothing pending"
  echo notes >"$T/tmp/draft-beside/pending/s1"
  hook stop <<<'{}'
  eq "hook stop" "$(runs)" "a request pending"
}

test_another_event_starts_nothing() {
  setup
  mkdir -p "$CLAUDE_PLUGIN_DATA/pending"
  echo notes >"$CLAUDE_PLUGIN_DATA/pending/s1"
  hook tool <<<'{"session_id":"s1"}'
  eq "" "$(runs)" "editor runs"
}
