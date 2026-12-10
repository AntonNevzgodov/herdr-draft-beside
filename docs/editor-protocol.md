# Editor protocol

What an editor needs to do to be the user's side of a draft. `editor/` (`draft-editor`, Rust) is the reference client; another editor can replace it by doing the same things. It reaches the agent only through herdr's CLI and the files beside the draft.

The agent is whichever coding agent herdr recognises in the pane the draft was opened from: Claude Code or Codex (any other works too, shown by its kind's name). The editor shows its name, colours and mascot, from its profile in `assets/agents.json`.

## Start-up

`scripts/draft-editor open <file>` (run by the agent) opens a herdr pane beside the agent's and starts the editor in it in place of the pane's shell, so quitting the editor closes the pane. Once, the editor offers a checklist of the optional extras (the agent's mascot, offered once per agent, and the service icons) and downloads the ticked ones itself, showing how far it is, into the data folder (`editor/src/extras.rs`). The editor gets:

- the draft file as its argument: `<dir>/<name>.md`, any name (`release-notes.md`); its front matter names the destination (below)
- `DRAFT_AGENT_PANE`: the agent's herdr pane ID
- `DRAFT_SKILL`: the skill's folder, for its scripts, and for the plugin's version (`.claude-plugin/plugin.json` two folders up): an editor of another version offers to download the plugin's and reopen the draft in it
- `DRAFT_AGENT_KIND`: the agent's kind as herdr names it (`claude`, `codex`), empty when herdr didn't recognise one; watching the agent (below) reports any later change

All paths below are relative to the skill folder (`skills/draft-beside/`) unless they name the draft's directory.

## The draft file

The file on disk is the only shared state. The agent edits it with its own file tools at any time.

The draft starts with front matter, `key: value` lines between two `---` lines, the first of them the file's first line. Its `destination` is one of the keys of `assets/destinations.json`, which gives each its label, colour, icon, whether it is Markdown, its `fields` (each a `key`, whether it is `required`, and the `values` it allows, if only some) and the fields the `header` shows. A draft without front matter is plain Markdown. Show the destination's label and the header fields' values at the top; draw the front matter apart from the text, marking a required field that's missing or a value that isn't allowed. The text after it is what goes out; `draft-editor body <file>` prints it.

- **Reload** the agent's changes within about 300 ms, keeping the cursor and scroll, and make each reload one undo step.
- **Autosave** the user's changes silently (on leaving insert mode, after typing pauses, on focus loss). Autosaves send nothing.
- **Explicit save** (the editor's save key, e.g. Ctrl+S) sends a `saved` message.

## Messages to the agent

Send each with `herdr agent prompt "$DRAFT_AGENT_PANE" "<message>"`, after `herdr agent get "$DRAFT_AGENT_PANE"` shows the agent ready for it. The agent receives it as an ordinary prompt, so the shape must match exactly:

| Trigger | Message |
|---|---|
| Explicit save | `[draft] saved "<name>"` |
| Selection + ask key | `[draft] ask "<name>" <where> («<quote>»): <request>` |
| Ask key, no selection | `[draft] note "<name>": <request>` |

- `<name>` is the file name without `.md`.
- `<where>` is the selection's place: `line L:C1-C2` within one line, `lines L1:C1-L2:C2` across lines (columns count characters, from 1, ends inclusive). A client that only selects whole lines may send `lines A-B`.
- `<quote>` is the selected text (whole lines for `lines A-B`), each line trimmed and joined with ` ⏎ `, cut to 160 characters with a trailing `…`. The agent finds the passage by the quote, since positions can shift.
- Autosave before sending an ask or note, so the agent reads what the user sees.

### Changes since the agent's last look (optional)

An editor can save the agent re-reading the whole draft by sending what changed since the agent last saw it. It keeps that text: the draft as opened, then as the agent last wrote it (a change on disk the editor didn't make), then as the last message with a diff described it. On a message, it writes the user's edits since then to `.<name>.diff` next to the draft (a git-style unified diff, `diff --git` header, one line of context) and names the changed lines, numbered in the draft as it is now:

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

Send one message at a time; queue the rest.

## The agent's status and kind

Watch the agent for the editor's lifetime with `herdr agent wait "$DRAFT_AGENT_PANE" --until <status>…`, naming every status but the last one seen: it returns the current one at once the first time, then once per change. Statuses: `idle`, `working`, `blocked`, `done`, `unknown`. Each reply also names the agent's kind (`result.agent.agent`); when it differs from the last one, another kind of agent took over the pane: from then on show that agent's name, colours and mascot. While herdr or the agent is unavailable, retry every 2 s.

Show a working box only for this draft's own requests:

1. When a message goes out, start following the agent and note the time.
2. `working` or `blocked` while following: the agent has picked the request up.
3. Any other status after that: the request is finished; stop following.
4. If the agent never picks it up and stays idle for 10 s, stop following. While the agent is busy with something else, keep waiting.

While following and the status is `working`, show the agent's working line (its profile's `glyph` and `working`: `✻ Working… (12s)` for Claude, `• Working (12s)` for Codex), counting from when the message went out.

## Replies

The agent answers each `[draft]` message in one to three lines, written to `.<name>.reply` next to the draft. When that file's modification time changes, show its non-empty lines (up to 12) for about 12 s, and close the working box. A key shows the last reply again. A plugin hook makes sure the agent writes this file for every `[draft]` message.

## Rich and text mode (Markdown and Slack destinations)

Markdown drafts (`markdown` in `assets/destinations.json`) and Slack drafts open in rich mode, the text formatted in place, and a key switches between it and text mode, the plain text, keeping the scroll and cursor; the file doesn't change. While rich mode is on, the editor shows the format: `markdown`, or `mrkdwn` for Slack, where `*text*` is bold rather than italic.

## Notes to the agent: `⟦…⟧`

A note is the text between `⟦` (U+27E6) and `⟧` (U+27E7) in the draft, inline or across lines. The first `⟧` after a `⟦` closes it; notes don't nest.

- The editor inserts notes (a key inserts `⟦⟧` with the cursor inside, or wraps the selection) and marks them as notes; the brackets stay visible. A bracket without its partner is shown as broken. A selection never holds part of a note: started outside one, it takes in whole notes; started inside, it stays inside. Backspace or Delete into a note's bracket first selects the whole note, and the next one deletes it.
- The agent reads them on a `saved` message, acts on them and removes each note including its brackets.
