# Editor protocol

What an editor needs to do to be the user's side of a draft. `skills/draft-beside/nvim` (Neovim) is the reference client; another editor can replace it by doing the same things. The editor never talks to herdr or Claude directly: it starts processes and reads files.

## Start-up

`scripts/open-draft.sh` opens a herdr pane beside Claude running `scripts/launch.sh`, which shows the destination's icon, name and "Loading…" and then replaces itself with the editor (first it offers to have Claude install jq or Neovim when they're missing, and once a checklist of the optional mascot and service icons), so quitting the editor closes the pane. The editor gets:

- the draft file as its argument: `<dir>/<name>.md`, where `<name>` starts with the destination, one of the keys of `assets/destinations.json` (label, colour, icon and whether it is Markdown), for example `slack #general (release notes).md`
- `DRAFT_AGENT_PANE`: Claude's herdr pane ID

All paths below are relative to the skill folder (`skills/draft-beside/`) unless they name the draft's directory.

## The draft file

The file on disk is the only shared state. Claude edits it with its own file tools at any time.

- **Reload** Claude's changes within about 300 ms, keeping the cursor and scroll, and make each reload one undo step.
- **Autosave** the user's changes silently (on leaving insert mode, after typing pauses, on focus loss). Autosaves send nothing.
- **Explicit save** (the editor's save key, e.g. Ctrl+S) sends a `saved` message.

## Messages to Claude

Send each with `scripts/bridge.sh send "$DRAFT_AGENT_PANE" "<message>"`. Claude receives it as an ordinary prompt, so the shape must match exactly:

| Trigger | Message |
|---|---|
| Explicit save | `[draft] saved "<name>"` |
| Selection + ask key | `[draft] ask "<name>" <where> («<quote>»): <request>` |
| Ask key, no selection | `[draft] note "<name>": <request>` |

- `<name>` is the file name without `.md`.
- `<where>` is the selection's place: `line L:C1-C2` within one line, `lines L1:C1-L2:C2` across lines (columns count characters, from 1, ends inclusive). A client that only selects whole lines may send `lines A-B`.
- `<quote>` is the selected text (whole lines for `lines A-B`), each line trimmed and joined with ` ⏎ `, cut to 160 characters with a trailing `…`. Claude finds the passage by the quote, since positions can shift.
- Autosave before sending an ask or note, so Claude reads what the user sees.

`bridge.sh send` exit codes:

| Code | Meaning | Editor does |
|---|---|---|
| 0 | Sent | Start following Claude (below) |
| 3 | Claude waits on a prompt in its pane | Retry every 3 s, up to 5 min; tell the user once |
| 4 | Claude is still starting | Same as 3 |
| 5 | No agent in that pane | Show the error |
| 1 | Other error | Show the error (stderr has `<code>: <message>`) |

Send one message at a time; queue the rest.

## Claude's status

Run `scripts/bridge.sh watch "$DRAFT_AGENT_PANE"` for the editor's lifetime and restart it if it exits. It prints one status per line: the current one at once, then one per change. Statuses: `idle`, `working`, `blocked`, `done`, `unknown`.

Show a working box only for this draft's own requests:

1. When a message goes out, start following Claude and note the time.
2. `working` or `blocked` while following: Claude has picked the request up.
3. Any other status after that: the request is finished; stop following.
4. If Claude never picks it up and stays idle for 10 s, stop following. While Claude is busy with something else, keep waiting.

While following and the status is `working`, show `✻ Working… (12s)`, counting from when the message went out.

## Replies

Claude answers each `[draft]` message in one to three lines, written to `.<name>.reply` next to the draft. When that file's modification time changes, show its non-empty lines (up to 12) for about 12 s, and close the working box. A key shows the last reply again. A plugin hook makes sure Claude writes this file for every `[draft]` message.

## Rich and text mode (Markdown and Slack destinations)

Markdown drafts (`markdown` in `assets/destinations.json`) and Slack drafts open in rich mode, the text formatted in place, and a key switches between it and text mode, the plain text, keeping the scroll and cursor; the file doesn't change. While rich mode is on, the editor shows the format: `markdown`, or `mrkdwn` for Slack. The Neovim client draws both with a vendored copy of [render-markdown.nvim](https://github.com/MeanderingProgrammer/render-markdown.nvim) (`nvim/vendor/render-markdown.nvim`); for Slack's mrkdwn it shows `*text*` bold rather than italic.

## Notes to Claude: `⟦…⟧`

A note is the text between `⟦` (U+27E6) and `⟧` (U+27E7) in the draft, inline or across lines. The first `⟧` after a `⟦` closes it; notes don't nest.

- The editor inserts notes (a key inserts `⟦⟧` with the cursor inside, or wraps the selection) and marks them as notes; the brackets stay visible. A bracket without its partner is shown as broken. Deleting one bracket of a note removes its partner too, so the note turns back into plain text.
- Claude reads them on a `saved` message, acts on them and removes each note including its brackets.
