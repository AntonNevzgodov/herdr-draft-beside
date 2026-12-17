#!/usr/bin/env bash
# The plugin's hook (hooks.json): hands the event to the draft editor, which
# shows the agent's reply to every [draft] request in the editor that sent
# it (`draft-editor hook`). Without the editor installed no draft can be
# open, so there's nothing to do.
# Usage (from hooks.json): draft-reply.sh prompt|stop, hook JSON on stdin
#
# Both hooks run on every prompt and stop of every session, so each leaves
# before anything is started when it has nothing to do: a prompt that isn't
# a [draft] request, a stop with no request awaiting a reply (the pending
# folder is draft-editor's pending_dir()).
case "${1:-}" in
  prompt)
    # cat reads the pipe in blocks, where read takes it a byte at a time;
    # the trailing newlines it drops are only JSON whitespace
    input="$(cat)"
    [[ "$input" == *'[draft] '* ]] || exit 0
    ;;
  stop)
    shopt -s nullglob
    pending=("${CLAUDE_PLUGIN_DATA:-${TMPDIR:-/tmp}/draft-beside}"/pending/*)
    ((${#pending[@]})) || exit 0
    ;;
  *)
    exit 0
    ;;
esac
editor="$("$(dirname "$0")/../skills/draft-beside/scripts/install.sh" --installed 2>/dev/null)" || exit 0
if [[ "$1" == prompt ]]; then
  printf '%s' "$input" | "$editor" hook prompt
  exit
fi
exec "$editor" hook stop
