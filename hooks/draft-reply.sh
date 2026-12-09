#!/usr/bin/env bash
# The plugin's hook (hooks.json): hands the event to the draft editor, which
# makes sure every [draft] request gets a reply file before the agent stops
# (`draft-editor hook`). Without the editor installed no draft can be open,
# so there's nothing to do.
# Usage (from hooks.json): draft-reply.sh prompt|tool|stop, hook JSON on stdin
editor="$("$(dirname "$0")/../skills/draft-beside/scripts/install.sh" --installed 2>/dev/null)" || exit 0
exec "$editor" hook "${1:?usage: draft-reply.sh prompt|tool|stop}"
