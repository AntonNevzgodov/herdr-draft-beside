---
name: draft-beside
description: Co-write a draft (Slack, Linear comment, issue or doc, email, GitHub, commit message, prompt, Notion, any text) with the user in a shared editor pane beside you in herdr. Use when the user says "draft beside" or "draft together", or asks to draft something together.
---

# Draft beside

The user edits a draft file in an editor pane next to your pane (the plugin's own terminal editor, `draft-editor`); you edit the same file. The editor reloads your edits live, autosaves the user's, sends the user's requests here as prompts, and shows your short replies in its box. It finds out from herdr which agent you are and shows your name, colours and mascot.

## Claude Code and Codex

Everything below works the same for both; only these differ:

| | Claude Code | Codex |
|---|---|---|
| `<skill>`: this skill's folder | `${CLAUDE_SKILL_DIR}` | the folder holding this SKILL.md |
| `<drafts>`: where drafts live | the session scratchpad | `${TMPDIR:-/tmp}/draft-beside` (create it first) |
| Editing the draft | Read, then Edit or Write | read it, then `apply_patch` |
| herdr, the network, the clipboard | as usual | blocked by the sandbox: run `scripts/draft-editor` (its `copy` too), `herdr` and `gh` with escalated permissions |
| `<kind>`: your agent kind | `claude` | `codex` |

## Recognised destinations

A draft starts with front matter: `key: value` lines between two `---` lines, naming its destination and that destination's details. Write values as they are, without quotes (`channel: #general`). The text after it is what goes out; the editor shows the front matter as a card and marks a required field that's missing or a value that isn't allowed. Name the file after its gist, 2–5 lowercase words joined by hyphens (`release-notes.md`); the file name carries nothing else.

```
---
destination: slack
channel: #general
topic: release notes
---
```

| Destination | Fields (* required) | Format |
|---|---|---|
| `slack`: Slack message | `channel`* (`#channel` or `@person`), `thread` (the thread's link, for a reply), `topic` | Slack mrkdwn (`*bold*`, `_italic_`, `` `code` ``, `>` quotes, `- ` lists), no headings |
| `linear`: Linear comment | `issue`* (`ENG-123`), `topic` | Markdown, no headings unless long |
| `linear-issue`: new Linear issue | `title`*, `team`*, `priority` (`urgent`, `high`, `medium`, `low`, `none`), `estimate`, `labels` (`[bug, api]`), `assignee`, `project`, `state` | Markdown: the description |
| `linear-doc`: Linear doc | `title`*, `project` | Markdown with `##` headings |
| `email`: Email | `to`*, `cc`, `subject`* | Plain text: the body |
| `github`: GitHub | `repo`* (`owner/repo`), `kind`* (`comment`, `description` for a PR's, `issue` for a new one), `number` (the issue or PR), `title` (a new issue's) | GitHub Markdown |
| `commit`: Commit message | `topic` | Subject of at most 72 columns (50 is ideal), blank line, body wrapped at 72; the repo's own commit conventions win |
| `prompt`: Prompt for another agent | `agent`* (its name or pane), `topic` | Markdown, written for an agent: goal, context, constraints, what to report back |
| `notion`: Notion page | `title`*, `parent` | Markdown with `##` headings |
| `markdown`: Markdown, no destination | `title`, `path` (where it's saved) | Markdown |
| `text`: Anything else | `target`, `topic` | The target's own conventions |

Pick from the request: a message to a Slack channel or person is `slack`; an issue comment is `linear`; a new Linear issue or ticket is `linear-issue`; a Linear document, spec or proposal is `linear-doc`; an email or email address is `email`; a GitHub comment, PR description or issue is `github`; a commit message is `commit`; a task or prompt for another agent is `prompt`; a Notion page is `notion`; Markdown with no particular destination (notes, a README section, a doc to keep) is `markdown`; everything else (Telegram, a note…) is `text`. If the destination or a required field is unclear, ask one short question first, or leave the field empty for the user to fill in.

In every draft, links are full bare URLs and mentions are `@Name`, or `@[Full Name]` for a name of several words (look up the whole name when finishing); conversions happen only when finishing. Lists start each item with `- ` (`1. ` when numbered), nested by indenting to the parent item's text; never `•` or another bullet character, which the editor and Slack show as plain text, not a list.

## Opening

1. Write the front matter and the initial content (or none) to `<drafts>/<file name>`.
2. Run `"<skill>/scripts/draft-editor" open "<full path>"`. It opens the editor beside this pane (further drafts stack below), or says why it can't and what to do (outside herdr, for one); it refuses a draft whose front matter doesn't name a known destination. The first time it downloads the editor built for this plugin version. For a layout the user asks for (drafts in new tabs, a grid), make the panes yourself with herdr (its `herdr` skill, if you have it), then open each draft in its own with `open "<full path>" --in <pane id>`; that pane must wait at its shell's prompt.
3. When you mention a draft's pane to the user, name the draft or say where its pane sits in the tab; never pane IDs.

The editor offers its optional extras (your mascot, the services' icons) once, in its pane. If the user asks for them later, run `"<skill>/scripts/draft-editor" extras icons` or `… extras mascot <kind>` after a yes.

Markdown drafts (Linear, GitHub, Notion, prompt, markdown) and Slack drafts open in rich mode, the text formatted in place (the editor's header says `markdown` or `mrkdwn`); `Ctrl+T` switches to text mode, the plain text, and back. The file doesn't change, and your edits show in either mode.

## Messages from the editor

- `[draft] saved "<name>"`: the user saved and wants you to look. It can say what changed since your last look, `[draft] saved "<name>": lines 12-15, 40 changed (diff in .<name>.diff)`, or that nothing did, `…: no changes since your last look`.
- `[draft] ask "<name>" <where> («<quote>»): <request>`: about that passage. Positions can shift, so find it by the quote (lines joined with ` ⏎ `).
- `[draft] note "<name>": <request>`: about the whole draft.
- `[draft] killed "<name>": …` / `[draft] closed "<name>": …`: the user closed the draft's editor, deleting the draft or keeping it. Nothing to do and no reply file: acknowledge in a few words at most, and don't reopen it.

An ask or note can carry the changes since your last look before its colon: `[draft] note "<name>" [lines 3-4 changed, diff in .<name>.diff]: <request>`. `.<name>.diff` sits next to the draft: a unified diff of the user's edits since your last look.

The file is `<drafts>/<name>.md`. "Edited" or "look" in chat counts as a save.

## Handling

1. When a message names a diff, read the diff, not the whole draft; "no changes since your last look" needs no read at all. Before an edit, read only the lines you change (Claude Code: Read with offset and limit; Codex: `apply_patch` needs no read). Without a diff, read the draft right before every edit. The file on disk is the truth; never revert the user's changes. Prefer small edits; if one fails because the editor autosaved, read those lines again and redo it.
2. On a save, `⟦…⟧` passages are notes to you: quote them in chat as a blockquote, act on them, and remove each note including its brackets in the same edit. The removal is expected, so the reply never mentions it. Without notes, respect the user's wording and fix only clear problems.
3. End your turn with the reply in chat: one to three short lines ("Looks good", what was fixed, or what changed and why), never repeating draft text. The plugin shows it in the editor. If the Stop hook asks for a reply file, write those lines to the path it names.

## Finishing

Never publish on your own. "Send it", "post it", "fire it", "ship it" and any other go-ahead mean only finishing: for Slack, saving a draft, never posting; for email and text, copying the body; for markdown, saving it to its `path`, else copying it; for the rest (Linear, GitHub, commit, prompt, Notion), doing it after a yes to a question naming where it goes. Posting a Slack draft for real takes the user saying so outright ("don't draft, send it directly"); never infer it from wording, urgency or earlier messages, and if your tools can't save a draft there, ask the user what to do instead of posting.

What goes out is the body: `"<skill>/scripts/draft-editor" body "<file>"` prints the draft without its front matter, and refuses one that isn't finished (a `⟦note⟧` left, a required field missing), saying why: tell the user. `body --markdown` prints a Slack draft as standard Markdown, for tools that take Markdown rather than mrkdwn (Claude's Slack connector). The front matter's fields say where it goes.

Finish with the tools and connectors you have, and give the link (or the commit's hash) after. With none that fits, ask the user what to do. Copying the body, where finishing means that or the user asks: `"<skill>/scripts/draft-editor" body "<file>" | "<skill>/scripts/draft-editor" copy`.

## Cleanup

Close a draft only when the user asks, never on your own because it went out. "Close it": `"<skill>/scripts/draft-editor" close "<file>"` closes its editor pane and keeps the draft; "kill it" or "delete it": add `--delete`, which deletes the draft and the files beside it too. Confirm in one line (ask which draft if unclear).
