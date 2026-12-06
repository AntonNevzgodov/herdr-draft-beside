# herdr-draft-beside

Co-write a draft live with [Claude Code](https://code.claude.com). You edit in a [herdr](https://herdr.dev) pane, in a modeless Neovim editor with the keys you know from any macOS editor; Claude edits the same file from its pane beside you. You talk to Claude without leaving the editor: select a passage and ask about it, leave a note on the whole draft, or save to have Claude look at your edits. Claude's edits appear in your text as they land, and Ctrl+Z / Cmd+Z undoes any of them.

A draft is a chat message, a Linear comment or doc, an email, a GitHub comment, PR description or issue, a commit message, a prompt for another agent, a Notion page, or any other text. The destination sets the formatting and what "finish" means: a saved Slack draft; a Linear comment or document, a GitHub post, a commit, a prompt sent to another herdr agent or a Notion page (each only after you confirm); or the email body or the text on your clipboard. Nothing is sent without you.

## How it works

```
             draft file (.md) ◄── both sides read and write ──►
 ┌──────────┐                                            ┌──────────┐
 │  editor  │ ── bridge.sh send "[draft] …" ───────────► │  Claude  │
 │          │ ◄── .<name>.reply (short reply popup) ──── │   pane   │
 │          │ ◄── bridge.sh watch (status, working box)  │          │
 └──────────┘                                            └──────────┘
```

- The file on disk is the only shared state. The editor reloads Claude's edits within 300 ms and autosaves yours silently; Ctrl+S / Cmd+S is the explicit "look at this" signal.
- Requests from the editor reach Claude as ordinary prompts, in a fixed `[draft] …` format the skill teaches Claude to handle. `scripts/bridge.sh` is the editor's only link to Claude's pane: `send` checks Claude is ready and sends the prompt through herdr, `watch` streams Claude's status.
- Claude answers each request in one to three lines, written to a reply file that the editor shows in a box. A plugin Stop hook sends Claude back if it finishes a request without writing that reply.
- While Claude works on a request, the same box shows "✻ Working… (12s)". The status comes from herdr's agent status; Claude's screen is never read.

The editor side is specified in [docs/editor-protocol.md](docs/editor-protocol.md). The Neovim client (`skills/draft-beside/nvim`) is built from two layers: a standalone modeless editing layer (`lua/modeless`, one key table for typing and selecting) and the draft and Claude flow on top (`lua/draft_beside`).

## In the editor

The editor is modeless: you're always typing, and the usual macOS keys work (Shift+arrows select, Option+arrows move by word, Cmd+arrows to the line start/end, Option/Cmd+Backspace, Cmd+C/X/V, Cmd+Z / Cmd+Shift+Z, Cmd+F to find with Cmd+G / Cmd+Shift+G or F3 / Shift+F3 for the next / previous match). Typing over a selection replaces it. Some of the Cmd keys need a line of terminal setup first; see [Terminal setup](#terminal-setup).

| Key | Does |
|---|---|
| `Option+Enter` | Ask Claude about the selection; with nothing selected, a note on the whole draft |
| `Option+R` | Show Claude's last reply again |
| `Ctrl+S` / `Cmd+S` | Ask Claude to look at your edits |
| `Shift+Option+Enter` | Insert a note to Claude, shown in Claude's orange after the mascot (wraps a selection); Claude acts on it at the next save and removes it |
| `Ctrl+Z` / `Cmd+Z` | Undo, including Claude's edits |
| `Ctrl+P` | Switch between the rendered view, which Markdown (Linear, GitHub, Notion, prompt) and Slack drafts open in, and the raw text |
| `Ctrl+Q` | Close the draft (saves first) |

## Requirements

- Claude Code running in a herdr pane (tested with herdr 0.9.5)
- Neovim 0.12 or newer and `jq` (without them, a draft pane offers to have Claude install them)
- A terminal that passes Cmd and Option keys through to herdr (tested with [Ghostty](https://ghostty.org); see [Terminal setup](#terminal-setup))
- macOS for the email destination (`pbcopy`)
- For the finishing steps: the Slack, Linear and Notion Claude connectors for those destinations, and the [GitHub CLI](https://cli.github.com) (`gh`) for GitHub
- For the preview's link and checkbox icons, the [Nerd Font](https://www.nerdfonts.com) symbols (Ghostty and kitty include them)
- Optional: a terminal with kitty graphics Unicode placeholders (Ghostty, kitty) for destination logos and the mascot; ImageMagick and Python 3 to build the mascot

## Install

As a Claude Code plugin:

```
/plugin marketplace add AntonNevzgodov/herdr-draft-beside
/plugin install draft-beside@herdr-draft-beside
/reload-plugins
```

To update later:

```
/plugin marketplace update herdr-draft-beside
/reload-plugins
```

Or as a plain skill: copy or symlink `skills/draft-beside` to `~/.claude/skills/draft-beside`. A plain skill has no hooks, so nothing checks that each request gets its reply.

## Terminal setup

Ghostty keeps a few Cmd keys for itself (undo, redo, find, find next and previous), so the editor never sees them. To hand them to the editor, add to Ghostty's config (`~/.config/ghostty/config`, or `~/Library/Application Support/com.mitchellh.ghostty/config.ghostty` on macOS):

```
keybind = cmd+z=unbind
keybind = cmd+shift+z=unbind
keybind = cmd+f=unbind
keybind = cmd+g=unbind
keybind = cmd+shift+g=unbind
```

This also turns those keys off in your other Ghostty panes and windows, where Ghostty's search and undo then aren't on Cmd. Without it, use Ctrl+Z / Ctrl+Shift+Z to undo and redo, and F3 / Shift+F3 for the next / previous match; find itself has no other key. Other terminals are untested; any that already passes these keys through needs nothing.

## Use

Ask Claude to draft something together, for example "draft beside: a reply in #general", or run `/draft-beside:draft-beside` (`/draft-beside` when installed as a plain skill). Claude creates the draft, opens it in an editor pane to its right, and you both start editing. Further drafts stack below the first one.

The first time, the pane may say that it needs Neovim 0.12 or newer or `jq`. Press Enter and Claude installs what's missing (with Homebrew on macOS); the editor opens by itself once it's there. Esc closes the pane instead.

Once after that, the pane offers the optional extras that aren't set up yet, as a checklist with everything ticked: Claude's mascot and the services' own icons (see [Mascot](#mascot) and [Icons](#icons)). ↑/↓ and Space change the selection, Enter has Claude set up the ticked ones and the editor opens with them, Esc opens the draft without them. Either way it doesn't ask again.

## Icons

The header shows a small icon for the draft's destination: generic ones drawn for this repo (`skills/draft-beside/assets/logos`: `slack.png`, `linear.png`, `gmail.png`, `github.png`, `commit.png`, `prompt.png`, `notion.png`, `text.png`). To use other images, put a PNG with the same name in `~/.local/share/draft-beside/icons/` (under `$XDG_DATA_HOME` when it's set). Being outside the plugin, it survives updates.

For the services' own icons, run `skills/draft-beside/scripts/fetch-icons.sh`: it downloads Slack's, Linear's, Gmail's, GitHub's and Notion's site icons into that folder (`--force` refetches, `--remove` goes back to the generic icons). Or ask Claude to "use the real logos".

## Mascot

The editor can show a small animated mascot on Claude's box. No images ship with this repo; they live in `~/.local/share/draft-beside/mascot/` (under `$XDG_DATA_HOME` when it's set), outside the plugin, so they survive updates.

To use Claude's mascot, run `skills/draft-beside/scripts/fetch-mascot.sh`: it downloads the Claude emoji from [slackmojis.com](https://slackmojis.com) into that folder and builds the frames the editor shows (`--force` refetches, `--remove` deletes the mascot). Or ask Claude to "set up the mascot".

To use your own images instead, put one per state in `mascot/src/` there, each a still PNG or an animated GIF:

- `idle`: the request input box
- `working`: while Claude works on a request
- `done`: a reply from Claude
- `fail`: a send error or a pending approval

Then run `python3 skills/draft-beside/scripts/build-mascot.py` (needs ImageMagick). It writes `frames/` and `frames.json` next to `src/`, which the editor loads on start.

## Tests

The Neovim client (`skills/draft-beside/nvim`) has headless interaction tests: they type real keys into Neovim and check the text, cursor, selection, mode, clipboard, Claude boxes and the messages sent to Claude (recorded; nothing reaches a Claude pane).

```
tests/nvim/run.sh
```

`tests/nvim/modeless_spec.lua` covers the modeless editing layer on its own; `tests/nvim/draft_spec.lua` covers the draft client on top of it; `tests/nvim/run.sh draft` (or `modeless`) runs just one of them. The script prints a PASS/FAIL line per test and exits non-zero on any failure. It needs Neovim 0.12 or later on `PATH` and leaves no Neovim state behind.

## License

MIT. The editor includes a modified copy of [render-markdown.nvim](https://github.com/MeanderingProgrammer/render-markdown.nvim) (MIT, by MeanderingProgrammer) in `skills/draft-beside/nvim/vendor/render-markdown.nvim`, with its LICENSE; `VENDORED.md` there says what we changed.
