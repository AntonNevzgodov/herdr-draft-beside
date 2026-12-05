# herdr-draft-beside

Co-write a draft live with [Claude Code](https://code.claude.com). You edit in vim in a [herdr](https://herdr.dev) pane; Claude edits the same file from its pane beside you. You talk to Claude without leaving the editor: select a passage and ask about it, leave a note on the whole draft, or save to have Claude look at your edits. Claude's edits appear in your buffer as they land, and `u` undoes any of them.

A draft is a chat message, a Linear comment or doc, or an email. The destination sets the formatting and what "finish" means: a saved Slack draft, a Linear comment or document (posted only after you confirm), or the email body on your clipboard. Nothing is sent without you.

## How it works

```
             draft file (.md) ◄── both sides read and write ──►
 ┌──────────┐                                            ┌──────────┐
 │ vim pane │ ── bridge.sh send "[draft] …" ───────────► │  Claude  │
 │          │ ◄── .<name>.reply (short reply popup) ──── │   pane   │
 │          │ ◄── bridge.sh watch (status, working box)  │          │
 └──────────┘                                            └──────────┘
```

- The file on disk is the only shared state. vim reloads Claude's edits within 300 ms and autosaves yours silently; `:w` is the explicit "look at this" signal.
- Requests from vim reach Claude as ordinary prompts, in a fixed `[draft] …` format the skill teaches Claude to handle. `scripts/bridge.sh` is the editor's only link to Claude's pane: `send` checks Claude is ready and sends the prompt through herdr, `watch` streams Claude's status.
- Claude answers each request in one to three lines, written to a reply file that vim shows in a box. A plugin Stop hook sends Claude back if it finishes a request without writing that reply.
- While Claude works on a request, the same box shows "✻ Working… (12s)". The status comes from herdr's agent status; Claude's screen is never read.

The editor side is specified in [docs/editor-protocol.md](docs/editor-protocol.md), so another editor can stand in for vim.

## In the editor

| Key | Does |
|---|---|
| select + `Enter` | Ask Claude about the selected lines |
| `Enter` | Note on the whole draft |
| `:w` | Ask Claude to look at your edits |
| `// …` line | Note to Claude, picked up on the next `:w` and then removed |
| `Tab` | Show Claude's last reply again |
| `u` | Undo Claude's last edit |
| `Ctrl-P` | Rendered Markdown preview (Linear drafts) |

## Requirements

- Claude Code running in a herdr pane (tested with herdr 0.9.5)
- Vim 9.1 with `+popupwin` and `+textprop`
- `jq`
- macOS for the email destination (`pbcopy`)
- Optional: [glow](https://github.com/charmbracelet/glow) for the preview; a terminal with kitty graphics Unicode placeholders (Ghostty, kitty) for destination logos and the mascot; ImageMagick to build mascot frames
- For the Slack and Linear finishing steps, the matching Claude connectors (Slack, Linear)

## Install

As a Claude Code plugin:

```
/plugin marketplace add AntonNevzgodov/herdr-draft-beside
/plugin install draft-beside@herdr-draft-beside
```

Or as a plain skill: copy or symlink `skills/draft-beside` to `~/.claude/skills/draft-beside`. A plain skill has no hooks, so nothing checks that each request gets its reply.

## Use

Ask Claude to draft something together, for example "let's draft a reply in #general beside me", or run `/draft-beside:draft-beside` (`/draft-beside` when installed as a plain skill). Claude creates the draft, opens it in a vim pane to its right, and you both start editing.

## Mascot

vim can show a small animated mascot on Claude's box. No images ship with this repo; see [skills/draft-beside/assets/mascot/README.md](skills/draft-beside/assets/mascot/README.md) to add your own.

## License

MIT
