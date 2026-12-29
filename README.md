# herdr-draft-beside

Co-write a draft live with [Claude Code](https://code.claude.com) or [Codex](https://developers.openai.com/codex). You edit in a [herdr](https://herdr.dev) pane, in the plugin's own terminal editor with the keys you know from any macOS editor; the agent edits the same file from its pane beside you. You talk to the agent without leaving the editor: select a passage and ask about it, leave a note on the whole draft, or save to have the agent look at your edits. Its edits appear in your text as they land, and Ctrl+Z / Cmd+Z undoes any of them.

The editor finds out from herdr which agent it's beside and takes on its name, colours and mascot: Claude's orange box and ✻, or Codex's blue one and •. If another agent takes over the pane, the editor follows.

A draft is a chat message, a Linear comment, issue or doc, an email, a GitHub comment, PR description or issue, a commit message, a prompt for another agent, a Notion page, plain Markdown with no destination, or any other text. Its front matter names the destination and its details (a Slack channel, an email's recipients and subject, a Linear issue's team and priority), shown as a card at the top of the draft that you edit like any other line. The destination sets the formatting and what "finish" means: a saved Slack draft; a Linear comment, issue or document, a GitHub post, a commit, a prompt sent to another herdr agent or a Notion page (each only after you confirm); or the email body or the text on your clipboard. Nothing is sent without you.

## Quick install

Run the agent inside a [herdr](https://herdr.dev) pane. That's all: the first draft downloads the editor, a single binary.

**Claude Code**, in a session:

```
/plugin marketplace add AntonNevzgodov/herdr-draft-beside
/plugin install draft-beside@herdr-draft-beside
/reload-plugins
```

**Codex**, in a shell:

```
codex plugin marketplace add AntonNevzgodov/herdr-draft-beside
codex plugin add draft-beside@herdr-draft-beside
```

Then start Codex, choose *Review hooks* (or `/hooks`) and trust the two `draft-beside` hooks.

Then ask the agent to "draft beside: a reply in #general". [Install](#install) has updating, installing as a plain skill and the rest of Codex's setup; [Requirements](#requirements) has the full list.

## How it works

```
             draft file (.md) ◄── both sides read and write ──►
 ┌──────────┐                                            ┌──────────┐
 │  editor  │ ── herdr agent prompt "[draft] …" ───────► │  agent   │
 │          │ ◄── .<name>.reply (short reply popup) ──── │   pane   │
 │          │ ◄── herdr agent wait (status, agent kind)  │          │
 └──────────┘                                            └──────────┘
```

- The file on disk is the only shared state. The editor reloads the agent's edits within 300 ms and autosaves yours silently; Ctrl+S / Cmd+S is the explicit "look at this" signal.
- The agent opens a draft with one command, `draft-editor open <file>`: the editor finds the agent's pane, places its own pane beside it and starts there.
- Requests from the editor reach the agent as ordinary prompts, in a fixed `[draft] …` format the skill teaches it to handle. The editor checks through herdr that the agent is ready for a prompt (never typing into a permission dialog) and follows its status and kind.
- The agent answers each request in chat, in one to three lines, and the editor shows that reply in a box. The plugin's hooks carry it over: one notes each `[draft]` request, and when the agent stops, the other writes its last message to the reply file beside the draft, which the editor watches. Without a message or an open editor for the draft, the Stop hook sends the agent back once to write the reply file itself. Claude Code and Codex run the same hooks, and they leave at once in turns without a request.
- When you ask, `draft-editor close <file>` closes the draft's pane (`--delete` deletes it too), and `draft-editor body <file>` refuses a draft with a `⟦note⟧` or a required field left; `--markdown` turns a Slack draft into standard Markdown.
- While the agent works on a request, the same box shows its working line, "✻ Working… (12s)" for Claude. The status comes from herdr's agent status; the agent's screen is never read.
- Each agent's look is a profile in `skills/draft-beside/assets/agents.json`. An agent herdr recognises without a profile there gets neutral colours under its own name.

The editor side is specified in [docs/editor-protocol.md](docs/editor-protocol.md). The editor (`editor/`, Rust with [ratatui](https://ratatui.rs)) lays out every row itself: Markdown drawn as it reads, the cursor's line as typed, so scrolling, clicks and wrapping follow what's on screen. It also carries the plugin's reply hook (`draft-editor hook`), so the plugin needs no `jq`.

## In the editor

The editor is modeless: you're always typing, and the usual macOS keys work (Shift+arrows select, Option+arrows move by word, Cmd+arrows to the line start/end, Option/Cmd+Backspace, Cmd+C/X/V, Cmd+Z / Cmd+Shift+Z, Cmd+F to find, with ↓ / ↑ in the find box or F3 / Shift+F3 for the next / previous match). Typing over a selection replaces it. Some of the Cmd keys need a line of terminal setup first; see [Terminal setup](#terminal-setup).

Off macOS (Linux, WSL), Ctrl stands in for Cmd and Alt for Option, Ctrl+A selects all and Home / End go to the line start / end. Ctrl+Enter, Ctrl+Shift+Enter and Ctrl+Shift+? need a terminal that speaks the kitty keyboard protocol; elsewhere they arrive as plain keys.

| Key | Does |
|---|---|
| `Ctrl+Enter` | Ask the agent about the selection; with nothing selected, a note on the whole draft |
| `Ctrl+R` | Show the agent's last reply again |
| `Ctrl+S` / `Cmd+S` | Ask the agent to look at your edits |
| `Ctrl+Shift+Enter` | Insert a note to the agent, shown in its colour after its mascot (wraps a selection); the agent acts on it at the next save and removes it |
| `Ctrl+Z` / `Cmd+Z` | Undo, including the agent's edits; `Ctrl+Shift+Z` / `Cmd+Shift+Z` redo |
| `Ctrl+T` | Switch between rich mode, the text formatted in place (the header says `markdown` or `mrkdwn`), and text mode, the plain text. Markdown (Linear, GitHub, Notion, prompt, markdown) and Slack drafts open in rich mode |
| `Ctrl+Q` | Close the draft: then `Q` kills it (deletes it and the files beside it), `H` keeps it |
| `Ctrl+Shift+?` | Show keybinds: these keys in a popup; the status line only shows this one |

## Requirements

- Claude Code or Codex running in a herdr pane (tested with herdr 0.9.5 and Codex CLI 0.174)
- macOS (Apple silicon or Intel) or Linux (x86_64 or arm64), where the first draft downloads the editor built for this plugin version from its GitHub release, checked against its checksum, into `~/.local/share/draft-beside/bin/<version>/` (`skills/draft-beside/scripts/install.sh`, with `curl`). Elsewhere, build it from source in a checkout of this repository: `cargo build --release` in `editor/`; the plugin then uses that build
- A terminal that passes Cmd and Option keys through to herdr (tested with [Ghostty](https://ghostty.org); see [Terminal setup](#terminal-setup))
- A clipboard tool for the email, text and markdown destinations and for copying out of the editor: built in on macOS (`pbcopy`) and under WSL (`clip.exe`, with Windows interop on, the default); `wl-clipboard`, `xclip` or `xsel` on Linux. Without one, the editor still copies and pastes within itself and sends copies to the terminal by OSC 52, which works where the terminal and herdr pass it through
- On Windows: WSL, where herdr and the Linux build run
- For the finishing steps: the agent's Slack, Linear and Notion connectors for those destinations, and the [GitHub CLI](https://cli.github.com) (`gh`) for GitHub
- For rich mode's link and checkbox icons, the [Nerd Font](https://www.nerdfonts.com) symbols (Ghostty and kitty include them)
- Optional: a terminal with kitty graphics Unicode placeholders (Ghostty, kitty) for destination logos and the mascot

## Install

### Claude Code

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

Or as a plain skill: copy or symlink `skills/draft-beside` to `~/.claude/skills/draft-beside`. A plain skill has no hooks, so the agent's replies show only in chat, never in the editor.

### Codex

Codex reads the same plugin, from its Claude-compatible `.claude-plugin` layout. Codex 0.174 doesn't load a plugin's hooks when it has a portable root `plugin.json`, so the repo has none; `.agents/plugins/marketplace.json` lists it for Codex's marketplace layout.

```
codex plugin marketplace add AntonNevzgodov/herdr-draft-beside
codex plugin add draft-beside@herdr-draft-beside
```

To update later, `codex plugin marketplace upgrade herdr-draft-beside`, then `codex plugin add draft-beside@herdr-draft-beside` again.

Then, in Codex:

- **Trust the plugin's hooks.** Codex runs a plugin's hooks only once you trust them, and asks again after every update. At start it says hooks need review: choose *Review hooks* (or type `/hooks`) and trust the two from `draft-beside@herdr-draft-beside` (`UserPromptSubmit`, `Stop`).
- **Approve the herdr commands.** Codex's sandbox blocks herdr's socket and the network, so Codex asks before it opens a draft pane (`scripts/draft-editor open`, which downloads the editor the first time), or closes a pane. *Yes, and don't ask again* for `scripts/draft-editor` saves the question next time.
- **Which pane is Codex's.** By default Codex runs every session's commands in one shared background daemon, which keeps the herdr pane ID of whichever pane started it ([herdr#4649](https://github.com/herdrdev/herdr/issues/4649)), so `draft-editor open` can't go by that ID. It takes the Codex pane running `codex resume` for this session, else the Codex pane at work in the session's directory; of several, the focused one, else the one that started working last. Nothing to set up for this. Optionally, to have the pane found exactly whatever else is running, turn the daemon off as herdr suggests, in `~/.codex/config.toml`:

  ```toml
  [features]
  daemon_auto_start = false
  ```

  A daemon that's already running keeps serving new sessions until it stops; start Codex with `codex --no-daemon` until then. Codex's remote control needs the daemon, so leave it on if you use that.

As a plain skill: copy or symlink `skills/draft-beside` to `~/.codex/skills/draft-beside`, without hooks as for Claude Code, so replies show only in chat.

## Terminal setup

Ghostty keeps a few Cmd keys for itself (undo, redo, find), so the editor never sees them. To hand them to the editor, add to Ghostty's config (`~/.config/ghostty/config`, or `~/Library/Application Support/com.mitchellh.ghostty/config.ghostty` on macOS):

```
keybind = cmd+z=unbind
keybind = cmd+shift+z=unbind
keybind = cmd+f=unbind
```

This also turns those keys off in your other Ghostty panes and windows, where Ghostty's search and undo then aren't on Cmd. Without it, use Ctrl+Z / Ctrl+Shift+Z to undo and redo; Ctrl+F finds. Other terminals are untested; any that already passes these keys through needs nothing.

## Use

Ask the agent to draft something together, for example "draft beside: a reply in #general". In Claude Code you can also run `/draft-beside:draft-beside` (`/draft-beside` when installed as a plain skill); in Codex, `$draft-beside`. The agent creates the draft, opens it in an editor pane to its right, and you both start editing. Further drafts stack below the first one; ask for another layout (drafts in new tabs, say) and the agent makes the panes with herdr and opens a draft in each.

The first draft downloads the editor into `~/.local/share/draft-beside/bin/<version>/` (under `$XDG_DATA_HOME` when it's set), outside the plugin's folder, whose contents Codex checks before it runs the plugin's hooks; a plugin update downloads its own version. A draft that's open across a plugin update notices the editor is another version than the plugin and offers to update it: Enter downloads the plugin's version, with a progress bar, and reopens the draft in it.

The first draft also offers the optional extras that aren't set up yet, as a checklist over the draft with everything ticked: the agent's mascot and the services' own icons (see [Mascot](#mascot) and [Icons](#icons)). ↑/↓ and Space change the selection, Enter downloads the ticked ones, with their progress in the checklist, and shows them at once; Esc goes on without them. Either way it doesn't ask again, except for the mascot of an agent you haven't drafted beside before.

## Icons

The header shows a small icon for the draft's destination: generic ones drawn for this repo (`skills/draft-beside/assets/logos`: `slack.png`, `linear.png`, `gmail.png`, `github.png`, `commit.png`, `prompt.png`, `notion.png`, `text.png`). To use other images, put a PNG with the same name in `~/.local/share/draft-beside/icons/` (under `$XDG_DATA_HOME` when it's set). Being outside the plugin, it survives updates.

For the services' own icons, run `skills/draft-beside/scripts/draft-editor extras icons`: it downloads Slack's, Linear's, Gmail's, GitHub's and Notion's site icons into that folder (`--force` downloads them again, `--remove` goes back to the generic icons). Or ask the agent to "use the real logos".

## Mascot

The editor can show a small animated mascot on the agent's box, one per agent. No images ship with this repo; they live in `~/.local/share/draft-beside/mascot/<agent>/` (`claude/`, `codex/`; under `$XDG_DATA_HOME` when it's set), outside the plugin, so they survive updates.

To use the agents' mascots, run `skills/draft-beside/scripts/draft-editor extras mascot` (or `… extras mascot claude`, `… extras mascot codex` for one): it downloads their emoji from [slackmojis.com](https://slackmojis.com) into that folder and builds the sprite sheets the editor shows (`--force` downloads them again, `--remove` deletes them). Or ask the agent to "set up the mascot".

To use your own images instead, put one per state in `mascot/<agent>/src/` there, each a still PNG or an animated GIF:

- `idle`: the request input box
- `working`: while the agent works on a request
- `done`: a reply from the agent
- `fail`: a send error or a pending approval

Then run `skills/draft-beside/scripts/draft-editor extras mascot <agent> --build`. It writes a sprite sheet per state to `sheets/` and lists them in `sheets.json`, next to `src/`; the editor loads them on start. An animation keeps at most 64 frames.

## Tests

The editor has Rust tests: editing, selection and notes, the Markdown layout, scrolling (against recorded touchpad gestures), the agent's box, the messages it sends and the diffs beside them, opening a pane and finding the agent's (Codex's too), the extras checklist, downloading and building them, reading images (against ImageMagick's reading of the files in `editor/tests/images`, which `make.sh` there writes again; it needs ImageMagick, the tests don't), the reply hook and the registry of running editors it reads, closing a draft, a Slack draft as Markdown, refusing an unfinished draft, and that the skill's destinations table matches `destinations.json`. The herdr ones run against a fake herdr (`tests/fake-herdr`); nothing reaches a real agent or pane.

```
cd editor && cargo test
```

The scripts have shell tests, against a temporary data folder: the editor's download, the hook script's early exits, and the plugin manifests.

```
tests/shell/run.sh
```

`tests/shell/run.sh install` (or `hook`, `manifest`) runs one spec. They need `jq`. They print a PASS/FAIL line per test and exit non-zero on any failure.

## Releases

`scripts/release.sh`, run on macOS, tags the commit `v<version>` (the version in `.claude-plugin/plugin.json`, the same as `editor/Cargo.toml`'s), builds the editor for macOS and Linux from a clean checkout of the tag, and attaches each build, with its checksum, to that release. `install.sh` downloads from there. On the tag, GitHub Actions checks the versions agree and runs the tests on Linux (`.github/workflows/release.yml`).

## License

MIT.
