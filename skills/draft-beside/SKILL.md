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
| herdr, the network, the clipboard | as usual | blocked by the sandbox: run `scripts/draft-editor`, `herdr`, `pbcopy` and `gh` with escalated permissions |
| `<kind>`: your agent kind | `claude` | `codex` |

If `test "${HERDR_ENV:-}" = 1` fails (in Codex: if `herdr agent list`, run with escalated permissions, fails), you are not inside herdr: create the file anyway and tell the user to open it with `"<skill>/scripts/draft-editor" '<file>'`; requests from it won't reach you, so the user says "edited" in chat. Use the `herdr` skill, if you have it, for any pane work beyond the editor's.

## Destinations

A draft starts with front matter: `key: value` lines between two `---` lines, naming its destination and that destination's details. Write values as they are, without quotes (`channel: #general`). The text after it is what goes out; the editor shows the front matter as a card and marks a required field that's missing or a value that isn't allowed. Name the file after its gist, 2–5 lowercase words joined by hyphens (`release-notes.md`); the file name carries nothing else.

```
---
destination: slack
channel: #general
topic: release notes
---
```

| Destination | Fields (* required) | Format | Finish |
|---|---|---|---|
| `slack`: Slack message | `channel`* (`#channel` or `@person`), `thread` (the thread's link, for a reply), `topic` | Slack mrkdwn (`*bold*`, `_italic_`, `` `code` ``, `>` quotes, `- ` lists), no headings | Save a Slack draft |
| `linear`: Linear comment | `issue`* (`ENG-123`), `topic` | Markdown, no headings unless long | Post, after a yes |
| `linear-issue`: new Linear issue | `title`*, `team`*, `priority` (`urgent`, `high`, `medium`, `low`, `none`), `estimate`, `labels` (`[bug, api]`), `assignee`, `project`, `state` | Markdown: the description | Create it, after a yes |
| `linear-doc`: Linear doc | `title`*, `project` | Markdown with `##` headings | Create or update, after a yes |
| `email`: Email | `to`*, `cc`, `subject`* | Plain text: the body | Copy the body |
| `github`: GitHub | `repo`* (`owner/repo`), `kind`* (`comment`, `description` for a PR's, `issue` for a new one), `number` (the issue or PR), `title` (a new issue's) | GitHub Markdown | Post with `gh`, after a yes |
| `commit`: Commit message | `topic` | Subject of at most 72 columns (50 is ideal), blank line, body wrapped at 72; the repo's own commit conventions win | `git commit`, after a yes |
| `prompt`: Prompt for another agent | `agent`* (its name or pane), `topic` | Markdown, written for an agent: goal, context, constraints, what to report back | Send to that agent, after a yes |
| `notion`: Notion page | `title`*, `parent` | Markdown with `##` headings | Create or update, after a yes |
| `markdown`: Markdown, no destination | `title`, `path` (where it's saved) | Markdown | Save it to `path`, or copy it |
| `text`: Anything else | `target`, `topic` | The target's own conventions | Copy the text |

Pick from the request: a message to a Slack channel or person is `slack`; an issue comment is `linear`; a new Linear issue or ticket is `linear-issue`; a Linear document, spec or proposal is `linear-doc`; an email or email address is `email`; a GitHub comment, PR description or issue is `github`; a commit message is `commit`; a task or prompt for another agent is `prompt`; a Notion page is `notion`; Markdown with no particular destination (notes, a README section, a doc to keep) is `markdown`; everything else (Telegram, a note…) is `text`. If the destination or a required field is unclear, ask one short question first, or leave the field empty for the user to fill in.

In every draft, links are full bare URLs and mentions are `@Name`; conversions happen only when finishing. Lists start each item with `- ` (`1. ` when numbered), nested by indenting to the parent item's text; never `•` or another bullet character, which the editor and Slack show as plain text, not a list.

## Opening

1. Write the front matter and the initial content (or none) to `<drafts>/<file name>`.
2. Run `"<skill>/scripts/draft-editor" open "<full path>"`. It opens the editor beside this pane (further drafts stack below), prints the pane ID and refuses a draft whose front matter doesn't name a known destination. The first time it downloads the editor built for this plugin version. If `open` can't tell which pane you run in (Codex: several Codex panes at work in this directory), ask the user which pane is yours and run it again with `DRAFT_AGENT_PANE=<pane id>` in front. Don't take the ID from your own `$HERDR_PANE_ID`: under Codex's shared daemon it can be another pane's.
3. With several drafts open, say which pane holds which.
4. The first time in a session, give the keys in one line: `Ctrl+Enter` = ask about the selection (or a note on the whole draft), `Ctrl+Shift+Enter` = note to you, `Ctrl+R` = last reply, `Cmd+S` = look at my edits, `Cmd+Z` also undoes your edits, `Cmd+F` = find, `Ctrl+T` = rich / text mode (Markdown and Slack drafts), `Ctrl+Shift+?` = show keybinds.

The editor offers its optional extras (your mascot, the services' own icons) once, in the pane itself, and downloads them there. If the user asks for them later: `"<skill>/scripts/draft-editor" extras icons` downloads the services' site icons onto this machine (`--remove` restores the generic ones), `"<skill>/scripts/draft-editor" extras mascot <kind>` your emoji from slackmojis.com (`--remove` deletes it); say so and run it after a yes. Open drafts show either once reopened.

Markdown drafts (Linear, GitHub, Notion, prompt, markdown) and Slack drafts open in rich mode, the text formatted in place (the editor's header says `markdown` or `mrkdwn`); `Ctrl+T` switches to text mode, the plain text, and back. The file doesn't change, and your edits show in either mode.

## Messages from the editor

- `[draft] saved "<name>"`: the user saved and wants you to look. It can say what changed since your last look, `[draft] saved "<name>": lines 12-15, 40 changed (diff in .<name>.diff)`, or that nothing did, `…: no changes since your last look`.
- `[draft] ask "<name>" <where> («<quote>»): <request>`: about that passage. `<where>` is `line L:C1-C2`, `lines L1:C1-L2:C2` (columns in characters) or `lines A-B`; positions can shift, so find the passage by the quote (the selected text, lines joined with ` ⏎ `, cut at 160 characters).
- `[draft] note "<name>": <request>`: about the whole draft.


An ask or note can carry the changes since your last look before its colon: `[draft] note "<name>" [lines 3-4 changed, diff in .<name>.diff]: <request>`. `.<name>.diff` sits next to the draft: a git-style unified diff, one line of context, of the user's edits since you last saw the draft (your last edit to it, or the last message that sent a diff).

The file is `<drafts>/<name>.md`. "Edited" or "look" in chat counts as a save.

## Handling

1. When a message names a diff, read the diff, not the whole draft; "no changes since your last look" needs no read at all. Before an edit, read only the lines you change (Claude Code: Read with offset and limit; Codex: `apply_patch` needs no read). Without a diff, read the draft right before every edit. The file on disk is the truth; never revert the user's changes. Prefer small edits; if one fails because the editor autosaved, read those lines again and redo it.
2. On a save, `⟦…⟧` passages are notes to you: quote them in chat as a blockquote, act on them, and remove each note including its brackets in the same edit. The removal is expected, so the reply never mentions it. Without notes, respect the user's wording and fix only clear problems.
3. Reply in one to three short lines ("Looks good", what was fixed, or what changed and why), never repeating draft text. Write it to `<drafts>/.<name>.reply` after the last edit: a dot, the draft's file name without `.md`, then `.reply` (`.release-notes.reply`). Name that path literally in the tool call, where the plugin's hook looks for it, and give the same text in chat. Every `[draft]` message gets a reply file for the draft it names (other drafts changed along the way get their own); a request typed in this pane gets a chat answer only.

## Finishing

Never publish on your own: "send it", "post it", "ship it" and the like mean the Finish step above; anything more needs a clear yes. While the draft still contains `⟦` or `⟧`, don't finish: tell the user.

What goes out is the body: `"<skill>/scripts/draft-editor" body "<file>"` prints the draft without its front matter (`<body>` below); never send the front matter itself. The details come from its fields.

- **Slack:** with Claude's Slack connector: `slack_send_message_draft` (load it via ToolSearch) reads standard Markdown, not mrkdwn, so convert a copy of the body first: `*bold*` → `**bold**`, `~strike~` → `~~strike~~`, and a `*` that isn't bold escaped (`2\*3`); `_italic_`, code, quotes and lists stay. Replace each `@Name` with `<@USER_ID>` (`slack_search_users`) and each `#channel` with `<#CHANNEL_ID>` (`slack_search_channels`). Save it with `slack_send_message_draft` to `channel` (a DM's channel is the user's ID; with `thread`, as a reply in it), then give the link `slack://channel?team=<TEAM_ID>&id=<CHANNEL_ID>`, adding `&message=<thread_ts>` for a thread reply. `<TEAM_ID>` (T…) is in the Slack app's `~/Library/Application Support/Slack/storage/root-state.json` (`workspaces`). Post for real only after a clear yes. With other Slack tools (Codex's Slack app), save a draft the same way if they can; if they can only post, ask first. Without Slack tools, `pbcopy` the body and say where it goes.
- **Linear:** ask "Post this as a comment on ENG-123?", "Create this issue in <team>?" (naming its priority, estimate and other fields set) or, for a doc, where it belongs; only after a yes do it with the Linear tools (Claude's connector: `save_comment`, `save_issue` with the fields and the body as its description, `save_document`); then give the link.
- **Email:** `pbcopy` the body and give `to`, `cc` and `subject` in one line.
- **GitHub:** ask first, then by `kind`: `gh issue comment <number> -R <repo> --body-file <(<body>)` for a comment (issues and PRs alike), `gh pr edit <number> -R <repo> --body-file <(<body>)` for a PR description, or `gh issue create -R <repo> --title "<title>" --body-file <(<body>)` for a new issue; then give the link.
- **Commit:** in the session's repo, show what is staged (`git status --short`) and ask "Commit the staged changes with this message?"; then `<body> | git commit -F -` (`--amend` only when asked), and give the commit's short hash.
- **Prompt:** resolve `agent` with `herdr agent list`, ask "Send this to <agent> (<pane>)?", then `herdr agent prompt <pane> "$(<body>)"`.
- **Notion:** ask where it belongs if `parent` is empty, then create or update it with the Notion tools after a yes, and give the link.
- **Text:** `<body> | pbcopy` and say where it was meant to go.
- **Markdown:** with a `path` (or one the user names), write the body there, asking first before overwriting a file; otherwise `<body> | pbcopy`.

Without the tools a finish needs, `<body> | pbcopy` and say what's left to do.

## Cleanup

When the user says it went out ("Sent", "Posted") or you published it: `herdr pane close <pane-id>`, delete the draft and its `.reply` and `.diff`, confirm in one line (ask which if unclear). Done or abandoned without sending: close the pane, keep the file. Quitting the editor (Ctrl+Q) closes its pane itself; skip closing a pane that's already gone. Never close panes this skill didn't create.
