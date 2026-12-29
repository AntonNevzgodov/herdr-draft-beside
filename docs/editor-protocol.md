# Editor protocol

What an editor needs to do to be the user's side of a draft. `editor/` (`draft-editor`, Rust) is the reference client; another editor can replace it by doing the same things. It reaches the agent only through herdr's CLI and the files beside the draft.

The agent is whichever coding agent herdr recognises in the pane the draft was opened from: Claude Code or Codex (any other works too, shown by its kind's name). The editor shows its name, colours and mascot, from its profile in `assets/agents.json`.

## Start-up

`scripts/draft-editor open <file>` (run by the agent) opens a herdr pane beside the agent's (further drafts stack below the panes the running editors recorded, in that tab), and starts the editor in it in place of the pane's shell, so quitting the editor closes the pane. With `--in <pane>` it uses that pane instead, one the agent made for a layout of its own: it must wait at its shell's prompt, and the editor's command, settings included, is typed into it. Once, the editor offers a checklist of the optional extras (the agent's mascot, offered once per agent, and the service icons) and downloads the ticked ones itself, showing how far it is, into the data folder (`editor/src/extras.rs`). The editor gets:

- the draft file as its argument: `<dir>/<name>.md`, any name (`release-notes.md`); its front matter names the destination (below)
- `DRAFT_AGENT_PANE`: the agent's herdr pane ID
- `DRAFT_SKILL`: the skill's folder, for its scripts, and for the plugin's version (`.claude-plugin/plugin.json` two folders up): an editor of another version offers to download the plugin's and reopen the draft in it
- `DRAFT_AGENT_KIND`: the agent's kind as herdr names it (`claude`, `codex`), empty when herdr didn't recognise one; watching the agent (below) reports any later change
- `DRAFT_FILE`: the draft again, which tells the editor `open` started it; its own pane is then herdr's `HERDR_PANE_ID`

While it runs, the editor records itself in the data folder, in `editors/<pid>`: `{"draft": <absolute path>, "pane": <its own pane, empty unless open started it>, "agent": <DRAFT_AGENT_PANE>}`. It removes that file when it ends, panics included. One killed with its pane leaves the file behind: readers skip a file whose draft is gone, and starting an editor or `draft-editor close` drops the files of editors no longer running. The plugin's hook finds a request's editor here (see [Replies](#replies)), and `draft-editor close` the panes it closes.

All paths below are relative to the skill folder (`skills/draft-beside/`) unless they name the draft's directory.

## The draft file

The file on disk is the only shared state. The agent edits it with its own file tools at any time.

The draft starts with front matter, `key: value` lines between two `---` lines, the first of them the file's first line. Its `destination` is one of the keys of `assets/destinations.json`, which gives each its label, colour, icon, whether it is Markdown, its `fields` (each a `key`, whether it is `required`, and the `values` it allows, if only some) and the fields the `header` shows. A draft without front matter is plain Markdown. Show the destination's label and the header fields' values at the top; draw the front matter apart from the text, marking a required field that's missing or a value that isn't allowed. The text after it is what goes out; `draft-editor body <file>` prints it, and `draft-editor body --markdown <file>` prints a Slack draft's mrkdwn as standard Markdown (`*bold*` → `**bold**`, `~strike~` → `~~strike~~`, any other `*` escaped; code and URLs left as they are), any other draft as `body` does. Both refuse an unfinished draft, exiting 1 with the reason on stderr: a `⟦note⟧` or a lone bracket left, front matter without a known destination, a required field missing or empty, or a value the destination doesn't allow.

`draft-editor close <file> [--delete]` closes the panes of the editors recorded for the draft (only those; one already gone is skipped), forgets them, waits briefly for them to end, and deletes `.<name>.reply` and `.<name>.diff`; with `--delete`, the draft too.

- **Reload** the agent's changes within about 300 ms, keeping the cursor and scroll, and make each reload one undo step. Read the file once its size and time have held still for a moment, so a write under way isn't read half done. With unsaved edits, merge: take every change of the agent's, and keep the user's side only where the two overlap.
- **Autosave** the user's changes silently (on leaving insert mode, after typing pauses, on focus loss). Autosaves send nothing. Write a file beside the draft and rename it over it, so the agent never reads half a draft. When a save fails, say so once and try again a few seconds later.
- **Explicit save** (the editor's save key, e.g. Ctrl+S) sends a `saved` message.

## Messages to the agent

Send each with `herdr agent prompt "$DRAFT_AGENT_PANE" "<message>"`, after `herdr agent get "$DRAFT_AGENT_PANE"` shows the agent ready for it. The agent receives it as an ordinary prompt, so the shape must match exactly:

| Trigger | Message |
|---|---|
| Explicit save | `[draft] saved "<name>"` |
| Selection + ask key | `[draft] ask "<name>" <where> («<quote>»): <request>` |
| Ask key, no selection | `[draft] note "<name>": <request>` |
| Closed, draft deleted | `[draft] killed "<name>": the user closed its editor and deleted the draft and the files beside it; no reply needed` |
| Closed, draft kept | `[draft] closed "<name>": the user closed its editor and kept the draft; no reply needed` |

The editor's quit key asks how to close: kill (delete the draft, `.<name>.reply` and `.<name>.diff`) or keep (save, then end). The closing message is sent once, as the editor ends; one the agent can't take then (blocked, starting) is dropped, not retried.

- `<name>` is the file name without `.md`.
- `<where>` is the selection's place: `line L:C1-C2` within one line, `lines L1:C1-L2:C2` across lines (columns count characters, from 1, ends inclusive). A client that only selects whole lines may send `lines A-B`.
- `<quote>` is the selected text (whole lines for `lines A-B`), each line trimmed and joined with ` ⏎ `, cut to 160 characters with a trailing `…`. The agent finds the passage by the quote, since positions can shift.
- Autosave before sending an ask or note, so the agent reads what the user sees.

### Changes since the agent's last look (optional)

An editor can save the agent re-reading the whole draft by sending what changed since the agent last saw it. It keeps that text: the draft as opened, then, once the agent replies (the reply file changes to something non-empty), as described by the newest message that reached the agent before the reply was written: one turn can answer several messages with one reply. A message reaches the agent when its `herdr agent prompt` succeeds. Each change on disk the editor didn't make is the agent's, and it applies only that change to the text, since the agent reads only the lines it edits. Until the agent replies, each message's diff is from the same text, so the latest diff covers every message the agent hasn't answered. A message that doesn't go out (no agent linked, or its send given up on) changes nothing: the next message's diff takes in its changes. On a message, it writes the user's edits since then to `.<name>.diff` next to the draft (a git-style unified diff, `diff --git` header, one line of context) and names the changed lines, numbered in the draft as it is now:

| Trigger | Message |
|---|---|
| Explicit save, with changes | `[draft] saved "<name>": lines 12-15, 40 changed (diff in .<name>.diff)` |
| Explicit save, none | `[draft] saved "<name>": no changes since your last look` |
| Ask or note, with changes | `[draft] ask "<name>" <where> («<quote>») [lines 3-4 changed, diff in .<name>.diff]: <request>` (a note likewise, after `"<name>"`) |

The agent then reads the diff instead of the draft, and only the lines it edits.

Never type a prompt into a dialog the agent waits on. What `agent get` (and a failed `agent prompt`, whose error is `{"error": {"code", "message"}}` on stderr) says decides:

| herdr says | Meaning | Editor does |
|---|---|---|
| sent | | Start following the agent (below) |
| `agent_status` is `blocked` | The agent waits on a prompt in its pane | Retry every 3 s, up to 5 min; tell the user once |
| `launch_pending` is set (not null or false), or the error `agent_not_ready` or `agent_pane_busy` | The agent is still starting | Same as blocked |
| the error `agent_not_found` or `pane_not_found` | No agent in that pane | Show the error |
| any other error | | Show it, naming the agent |

Send one message at a time; queue the rest. A message that fails is dropped on its own; the rest still go out.

## The agent's status and kind

Watch the agent for the editor's lifetime with `herdr agent wait "$DRAFT_AGENT_PANE" --until <status>…`, naming every status but the last one seen: it returns the current one at once the first time, then once per change. Statuses: `idle`, `working`, `blocked`, `done`, `unknown`. Each reply also names the agent's kind (`result.agent.agent`); when it differs from the last one, another kind of agent took over the pane: from then on show that agent's name, colours and mascot. While herdr or the agent is unavailable, retry every 2 s.

Show a working box only for this draft's own requests:

1. When a message goes out, start following the agent and note the time.
2. `working` or `blocked` while following: the agent has picked the request up.
3. Any other status after that: the request is finished; stop following.
4. If the agent never picks it up and stays idle for 10 s, stop following. While the agent is busy with something else, keep waiting.

While following and the status is `working`, show the agent's working line (its profile's `glyph` and `working`: `✻ Working… (12s)` for Claude, `• Working (12s)` for Codex), counting from when the message went out.

## Replies

The agent answers each `[draft]` message in chat, in one to three lines, and the reply lands in `.<name>.reply` next to the draft. When that file's modification time changes and it holds more than whitespace, show its non-empty lines (up to 12) for about 12 s, and close the working box; an empty file is no reply. A key shows the last reply again.

The plugin's hook (`hooks/hooks.json`, `draft-editor hook`) writes that file; Claude Code and Codex run it alike:

- `UserPromptSubmit`: a prompt whose first line is `[draft] saved|ask|note "<name>"…` is recorded as awaiting a reply, per session (in `$CLAUDE_PLUGIN_DATA/pending/<session>`, else `$TMPDIR/draft-beside/pending/`). A draft's name never holds a `"`: `draft-editor open` refuses such a file.
- `Stop`: for each draft awaiting a reply, the hook looks up the recorded editors that are still running and whose draft has that name and still exists. It takes those beside the agent's pane (`$HERDR_PANE_ID`), or else the only one (under Codex's shared daemon the hook's pane can be another one's). The agent's last message (`last_assistant_message`), trimmed, is written to each one's `.<name>.reply`, whole to a temporary file in the same folder and then renamed into place. Without that message, without such an editor, or when it can't tell which editor is this agent's (a pane known but none beside it, or several with no pane known), the hook sends the agent back once (`{"decision": "block"}`), with a reason naming the reply files it could be, to write the reply to the right one itself. A stop the hook already sent back (`stop_hook_active`) only forgets the request. The reply is written at the first stop after a request, even when another plugin's Stop hook then sends the agent back to keep working.

`hooks/draft-reply.sh` hands each event to the installed editor, but leaves before starting anything for a prompt without `[draft] ` in it and for a stop with no request pending, since both hooks run on every prompt and stop of every session. A plain skill install has no hooks, so no reply shows in the editor.

## Rich and text mode (Markdown and Slack destinations)

Markdown drafts (`markdown` in `assets/destinations.json`) and Slack drafts open in rich mode, the text formatted in place, and a key switches between it and text mode, the plain text, keeping the scroll and cursor; the file doesn't change. While rich mode is on, the editor shows the format: `markdown`, or `mrkdwn` for Slack, where `*text*` is bold rather than italic.

## Notes to the agent: `⟦…⟧`

A note is the text between `⟦` (U+27E6) and `⟧` (U+27E7) in the draft, inline or across lines. The first `⟧` after a `⟦` closes it; notes don't nest.

- The editor inserts notes (a key inserts `⟦⟧` with the cursor inside, or wraps the selection) and marks them as notes; the brackets stay visible. A bracket without its partner is shown as broken. A selection never holds part of a note: started outside one, it takes in whole notes; started inside, it stays inside. Backspace or Delete into a note's bracket first selects the whole note, and the next one deletes it.
- The agent reads them on a `saved` message, acts on them and removes each note including its brackets.
