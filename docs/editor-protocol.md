# Editor protocol

What an editor needs to do to be the user's side of a draft. `skills/draft-beside/nvim` (Neovim) is the reference client; another editor can replace it by doing the same things. The editor never talks to herdr or the agent directly: it starts processes and reads files.

The agent is whichever coding agent herdr recognises in the pane the draft was opened from: Claude Code or Codex (any other works too, shown by its kind's name). The editor shows its name, colours and mascot, from its profile in `assets/agents.json`.

## Start-up

`scripts/open-draft.sh` opens a herdr pane beside the agent running `scripts/launch.sh`, which shows the destination's icon, name and "Loading…" and then replaces itself with the editor (first it offers to have the agent install jq or Neovim when they're missing, and once a checklist of the optional extras: the agent's mascot, offered once per agent, and the service icons), so quitting the editor closes the pane. The editor gets:

- the draft file as its argument: `<dir>/<name>.md`, where `<name>` starts with the destination, one of the keys of `assets/destinations.json` (label, colour, icon and whether it is Markdown), for example `slack #general (release notes).md`
- `DRAFT_AGENT_PANE`: the agent's herdr pane ID
- `DRAFT_AGENT_KIND`: the agent's kind as herdr names it (`claude`, `codex`), empty when herdr didn't recognise one; `watch` (below) reports any later change

All paths below are relative to the skill folder (`skills/draft-beside/`) unless they name the draft's directory.

## The draft file

The file on disk is the only shared state. The agent edits it with its own file tools at any time.

- **Reload** the agent's changes within about 300 ms, keeping the cursor and scroll, and make each reload one undo step.
- **Autosave** the user's changes silently (on leaving insert mode, after typing pauses, on focus loss). Autosaves send nothing.
- **Explicit save** (the editor's save key, e.g. Ctrl+S) sends a `saved` message.

## Messages to the agent

Send each with `scripts/bridge.sh send "$DRAFT_AGENT_PANE" "<message>"`. The agent receives it as an ordinary prompt, so the shape must match exactly:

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

`bridge.sh send` exit codes:

| Code | Meaning | Editor does |
|---|---|---|
| 0 | Sent | Start following the agent (below) |
| 3 | The agent waits on a prompt in its pane | Retry every 3 s, up to 5 min; tell the user once |
| 4 | The agent is still starting | Same as 3 |
| 5 | No agent in that pane | Show the error |
| 1 | Other error | Show the error (stderr has `<code>: <message>`, the message naming the agent) |

Send one message at a time; queue the rest.

## The agent's status and kind

Run `scripts/bridge.sh watch "$DRAFT_AGENT_PANE"` for the editor's lifetime and restart it if it exits. It prints one status per line: the current one at once, then one per change. Statuses: `idle`, `working`, `blocked`, `done`, `unknown`. Before the first status, and whenever another kind of agent takes over the pane, it prints `agent <kind>` (`agent codex`): from then on show that agent's name, colours and mascot.

`scripts/bridge.sh agent "$DRAFT_AGENT_PANE"` prints the kind once, for an editor started without `DRAFT_AGENT_KIND`; it fails like `send`.

Show a working box only for this draft's own requests:

1. When a message goes out, start following the agent and note the time.
2. `working` or `blocked` while following: the agent has picked the request up.
3. Any other status after that: the request is finished; stop following.
4. If the agent never picks it up and stays idle for 10 s, stop following. While the agent is busy with something else, keep waiting.

While following and the status is `working`, show the agent's working line (its profile's `glyph` and `working`: `✻ Working… (12s)` for Claude, `• Working (12s)` for Codex), counting from when the message went out.

## Replies

The agent answers each `[draft]` message in one to three lines, written to `.<name>.reply` next to the draft. When that file's modification time changes, show its non-empty lines (up to 12) for about 12 s, and close the working box. A key shows the last reply again. A plugin hook makes sure the agent writes this file for every `[draft]` message.

## Rich and text mode (Markdown and Slack destinations)

Markdown drafts (`markdown` in `assets/destinations.json`) and Slack drafts open in rich mode, the text formatted in place, and a key switches between it and text mode, the plain text, keeping the scroll and cursor; the file doesn't change. While rich mode is on, the editor shows the format: `markdown`, or `mrkdwn` for Slack. The Neovim client draws both with a vendored copy of [render-markdown.nvim](https://github.com/MeanderingProgrammer/render-markdown.nvim) (`nvim/vendor/render-markdown.nvim`); for Slack's mrkdwn it shows `*text*` bold rather than italic.

## Notes to the agent: `⟦…⟧`

A note is the text between `⟦` (U+27E6) and `⟧` (U+27E7) in the draft, inline or across lines. The first `⟧` after a `⟦` closes it; notes don't nest.

- The editor inserts notes (a key inserts `⟦⟧` with the cursor inside, or wraps the selection) and marks them as notes; the brackets stay visible. A bracket without its partner is shown as broken. Deleting one bracket of a note removes its partner too, so the note turns back into plain text.
- The agent reads them on a `saved` message, acts on them and removes each note including its brackets.
