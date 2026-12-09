---
name: draft-beside
description: Co-write a draft (Slack, Linear, email, GitHub, commit message, prompt, Notion, any text) with the user in a shared editor pane beside you in herdr. Use when the user says "draft beside" or "draft together", or asks to draft something together.
---

# Draft beside

The user edits a draft file in an editor pane next to your pane (a modeless Neovim); you edit the same file. The editor reloads your edits live, autosaves the user's, sends the user's requests here as prompts, and shows your short replies in its box. It finds out from herdr which agent you are and shows your name, colours and mascot.

## Claude Code and Codex

Everything below works the same for both; only these differ:

| | Claude Code | Codex |
|---|---|---|
| `<skill>`: this skill's folder | `${CLAUDE_SKILL_DIR}` | the folder holding this SKILL.md |
| `<drafts>`: where drafts live | the session scratchpad | `${TMPDIR:-/tmp}/draft-beside` (create it first) |
| Editing the draft | Read, then Edit or Write | read it, then `apply_patch` |
| herdr, the network, the clipboard | as usual | blocked by the sandbox: run `open-draft.sh`, the `fetch-*.sh` scripts, `herdr`, `pbcopy`, `gh` and `brew` with escalated permissions |
| `<kind>`: your agent kind | `claude` | `codex` |

If `test "${HERDR_ENV:-}" = 1` fails (in Codex: if `herdr agent list`, run with escalated permissions, fails), you are not inside herdr: create the file anyway and tell the user to open it with `DRAFT_AGENT_KIND=<kind> nvim --clean -n -i NONE -u "<skill>/nvim/init.lua" '<file>'`; requests from it won't reach you, so the user says "edited" in chat. Use the `herdr` skill, if you have it, for any pane work beyond the scripts.

## Destinations

The file name's first word is the destination. `gist`/`title`/`subject` is 2–5 lowercase words; targets have no spaces.

| Destination | File name | Format | Finish |
|---|---|---|---|
| Slack message | `slack #channel (gist).md`, `slack @person (gist).md` | Slack mrkdwn (`*bold*`, `_italic_`, `` `code` ``, `>` quotes, `- ` lists), no headings | Save a Slack draft |
| Linear comment | `linear ENG-123 (gist).md` | Markdown, no headings unless long | Post, after a yes |
| Linear doc | `linear-doc (title).md` | Markdown with `##` headings | Create or update, after a yes |
| Email | `email @person (subject).md` | Plain text: `To:`, optional `Cc:`, `Subject:`, blank line, body | Copy the body |
| GitHub | `github owner.repo#42 (gist).md` (comment or PR description), `github owner.repo (title).md` (new issue); a dot joins owner and repo, since a file name can't hold `/` | GitHub Markdown | Post with `gh`, after a yes |
| Commit message | `commit (gist).md` | Subject of at most 72 columns (50 is ideal), blank line, body wrapped at 72; the repo's own commit conventions win | `git commit`, after a yes |
| Prompt for another agent | `prompt <agent or pane> (gist).md` | Markdown, written for an agent: goal, context, constraints, what to report back | Send to that agent, after a yes |
| Notion page | `notion (title).md` | Markdown with `##` headings | Create or update, after a yes |
| Anything else | `text (gist).md` or `text <target> (gist).md` | The target's own conventions | Copy the text |

Pick from the request: a message to a Slack channel or person is `slack`; an issue comment is `linear`; a Linear document, spec or proposal is `linear-doc`; an email or email address is `email`; a GitHub comment, PR description or issue is `github`; a commit message is `commit`; a task or prompt for another agent is `prompt`; a Notion page is `notion`; everything else (Telegram, a note…) is `text`. If the destination or target is unclear, ask one short question first.

In every draft, links are full bare URLs and mentions are `@Name`; conversions happen only when finishing. Lists start each item with `- ` (`1. ` when numbered), nested by indenting to the parent item's text; never `•` or another bullet character, which the editor and Slack show as plain text, not a list.

## Opening

1. Write the initial content (or nothing) to `<drafts>/<file name>`.
2. Run `"<skill>/scripts/open-draft.sh" "<full path>"`. It opens the editor beside this pane (further drafts stack below), prints the pane ID and refuses unknown destination prefixes. A missing jq or Neovim, and the one-time offer of optional extras, are handled in the pane itself: the editor opens once the user has answered. If it can't tell which pane you run in (Codex: several Codex panes at work in this directory), ask the user which pane is yours and run it again with `DRAFT_AGENT_PANE=<pane id>` in front. Don't take the ID from your own `$HERDR_PANE_ID`: under Codex's shared daemon it can be another pane's.
3. With several drafts open, say which pane holds which.
4. The first time in a session, give the keys in one line: `Ctrl+Enter` = ask about the selection (or a note on the whole draft), `Ctrl+Shift+Enter` = note to you, `Ctrl+R` = last reply, `Cmd+S` = look at my edits, `Cmd+Z` also undoes your edits, `Ctrl+T` = rich / text mode (Markdown and Slack drafts), `Ctrl+Shift+?` = show keybinds.

If the user asks for the services' real icons or logos, say it downloads their site icons onto this machine, and after a yes run `"<skill>/scripts/fetch-icons.sh"` (`--remove` restores the generic icons). Likewise for your mascot: if the user asks for it, say it downloads your emoji from slackmojis.com onto this machine (needs Python 3), and after a yes run `"<skill>/scripts/fetch-mascot.sh" <kind>` (`<kind> --remove` deletes it). Open drafts show either once reopened.

Markdown drafts (Linear, GitHub, Notion, prompt) and Slack drafts open in rich mode, the text formatted in place (the editor's header says `markdown` or `mrkdwn`); `Ctrl+T` switches to text mode, the plain text, and back. The file doesn't change, and your edits show in either mode.

## Messages from the editor

- `[draft] saved "<name>"`: the user saved and wants you to look. It can say what changed since your last look, `[draft] saved "<name>": lines 12-15, 40 changed (diff in .<name>.diff)`, or that nothing did, `…: no changes since your last look`.
- `[draft] ask "<name>" <where> («<quote>»): <request>`: about that passage. `<where>` is `line L:C1-C2`, `lines L1:C1-L2:C2` (columns in characters) or `lines A-B`; positions can shift, so find the passage by the quote (the selected text, lines joined with ` ⏎ `, cut at 160 characters).
- `[draft] note "<name>": <request>`: about the whole draft.

An ask or note can carry the changes since your last look before its colon: `[draft] note "<name>" [lines 3-4 changed, diff in .<name>.diff]: <request>`. `.<name>.diff` sits next to the draft: a git-style unified diff, one line of context, of the user's edits since you last saw the draft (your last edit to it, or the last message that sent a diff).
- `[draft] setup "<name>": <what's missing>`: the draft's pane needs jq and/or Neovim 0.12 or newer and the user pressed Enter to have you install them, which is their go-ahead. On macOS install what's missing with `brew install jq neovim` (or `brew upgrade neovim`); without Homebrew, say how to install it. The pane starts the editor by itself once all is there; confirm in chat, no reply file.
- `[draft] extras "<name>": <what they want>`: on its one-time checklist the user ticked your mascot and/or the services' own icons, and pressed Enter, which is their go-ahead. For the mascot run `"<skill>/scripts/fetch-mascot.sh" <kind>` (if it says Python 3 is required, install it first: on macOS `xcode-select --install`, Apple's command line tools, or `brew install python`; on Linux the system's `python3` package); for the icons run `"<skill>/scripts/fetch-icons.sh"`. The pane starts the editor by itself once they're there; confirm in chat, no reply file.

The file is `<drafts>/<name>.md`. "Edited" or "look" in chat counts as a save.

## Handling

1. When a message names a diff, read the diff, not the whole draft; "no changes since your last look" needs no read at all. Before an edit, read only the lines you change (Claude Code: Read with offset and limit; Codex: `apply_patch` needs no read). Without a diff, read the draft right before every edit. The file on disk is the truth; never revert the user's changes. Prefer small edits; if one fails because the editor autosaved, read those lines again and redo it.
2. On a save, `⟦…⟧` passages are notes to you: quote them in chat as a blockquote, act on them, and remove each note including its brackets in the same edit. The removal is expected, so the reply never mentions it. Without notes, respect the user's wording and fix only clear problems.
3. Reply in one to three short lines ("Looks good", what was fixed, or what changed and why), never repeating draft text. Write it to `<drafts>/.<name>.reply` after the last edit: a dot, the draft's file name without `.md`, then `.reply` (`.slack #general (release notes).reply`). Name that path literally in the tool call, where the plugin's hook looks for it, and give the same text in chat. Every `[draft]` message gets a reply file for the draft it names (other drafts changed along the way get their own); a request typed in this pane gets a chat answer only.

## Finishing

Never publish on your own: "send it", "post it", "ship it" and the like mean the Finish step above; anything more needs a clear yes. While the draft still contains `⟦` or `⟧`, don't finish: tell the user.

- **Slack:** with Claude's Slack connector: `slack_send_message_draft` (load it via ToolSearch) reads standard Markdown, not mrkdwn, so convert a copy of the text first: `*bold*` → `**bold**`, `~strike~` → `~~strike~~`, and a `*` that isn't bold escaped (`2\*3`); `_italic_`, code, quotes and lists stay. Replace each `@Name` with `<@USER_ID>` (`slack_search_users`) and each `#channel` with `<#CHANNEL_ID>` (`slack_search_channels`). Save it with `slack_send_message_draft` (a DM's channel is the user's ID), then give the link `slack://channel?team=<TEAM_ID>&id=<CHANNEL_ID>`, adding `&message=<thread_ts>` for a thread reply. `<TEAM_ID>` (T…) is in the Slack app's `~/Library/Application Support/Slack/storage/root-state.json` (`workspaces`). Post for real only after a clear yes. With other Slack tools (Codex's Slack app), save a draft the same way if they can; if they can only post, ask first. Without Slack tools, `pbcopy` the text and say where it goes.
- **Linear:** ask "Post this as a comment on ENG-123?" (or, for a doc, where it belongs) and only after a yes post it with the Linear tools (Claude's connector: `save_comment` / `save_document`); then give the link.
- **Email:** `pbcopy` the body and give `To:`/`Cc:`/`Subject:` in one line.
- **GitHub:** ask first, then `gh issue comment 42 -R owner/repo --body-file <file>` for a comment (issues and PRs alike), `gh pr edit 42 -R owner/repo --body-file <file>` for a PR description, or for a new issue `gh issue create -R owner/repo --title "<title>" --body-file <file>` (the title from the file name unless the user gives one); then give the link.
- **Commit:** in the session's repo, show what is staged (`git status --short`) and ask "Commit the staged changes with this message?"; then `git commit -F <file>` (`--amend` only when asked), and give the commit's short hash.
- **Prompt:** resolve the target with `herdr agent list`, ask "Send this to <agent> (<pane>)?", then `herdr agent prompt <pane> "$(cat <file>)"`.
- **Notion:** ask where it belongs (parent page) if unknown, then create or update it with the Notion tools after a yes, and give the link.
- **Text:** `pbcopy` the whole file and say where it was meant to go.

Without the tools a finish needs, `pbcopy` the text and say what's left to do.

## Cleanup

When the user says it went out ("Sent", "Posted") or you published it: `herdr pane close <pane-id>`, delete the draft and its `.reply` and `.diff`, confirm in one line (ask which if unclear). Done or abandoned without sending: close the pane, keep the file. Quitting the editor (Ctrl+Q) closes its pane itself; skip closing a pane that's already gone. Never close panes this skill didn't create.
