---
name: draft-beside
description: Live co-editing of a draft with the user in an editor pane beside Claude inside herdr, for any destination (chat message, Linear comment or doc, email); the user talks to Claude from the editor. Use when the user says "draft beside", "draft together", asks to draft a message, comment, doc or email together in a shared editor, or invokes /draft-beside.
---

# Draft beside

The user and Claude edit the same file at once: the user in a modeless Neovim editor in a herdr pane (`nvim/init.lua`; the vim client `vim/collab.vim` with `DRAFT_EDITOR=vim`), Claude with Read/Edit/Write. The editor reloads Claude's edits within ~300ms, autosaves the user's edits silently, and sends the user's requests to this Claude pane as ordinary prompts via `herdr agent prompt`. Claude's short replies go to a reply file that the editor shows in its Claude box.

## Requirements

- Run `test "${HERDR_ENV:-}" = 1`. If it fails, Claude is not inside herdr: create the file anyway and tell the user to open it with `nvim --clean -n -i NONE -u "${CLAUDE_SKILL_DIR}/nvim/init.lua" '<file>'` (requests from the editor will not reach Claude; they say "edited" in chat instead).
- Load the `herdr` skill rules for any pane work beyond what the script does.

## Destinations

Every draft has a destination, named by the first word of its file name. It decides the formatting while editing and the step that finishes the draft.

| Destination | File name | Format |
|---|---|---|
| Chat message (Slack) | `slack #channel (gist).md`, or `slack @person (gist).md` for a DM | Slack mrkdwn: `*bold*`, `_italic_`, `` `code` ``, `>` quotes, `•`/`-` bullets, no headings |
| Linear comment | `linear ENG-123 (gist).md` | Markdown: `**bold**`, `*italic*`, lists, code blocks; no headings unless the comment is long |
| Linear doc | `linear-doc (title).md` | Markdown with `##` headings |
| Email | `email @person (subject).md` | Plain text. Header lines `To:`, optional `Cc:`, `Subject:` at the top, a blank line, then the body. No Markdown markup |

- `gist`/`title`/`subject` is 2–5 lowercase words. Channel and person names have no spaces.
- Drafts live in the session scratchpad directory.

### Picking the destination

Read it from the request:
- A message to a channel or a person ("draft a message in #general", "a message to Alex", "reply in that thread") is a chat message: `slack` is the default for messages.
- A comment on an issue ("comment on ENG-123") is `linear`; a document, spec, runbook or proposal for Linear is `linear-doc`.
- An email, or an email address as the recipient, is `email`.

If the destination or the target (channel, person, issue, doc title) is still unclear, ask in one short question before creating the file.

### Rules for every destination

- Links are full bare URLs, never hidden behind link text.
- Mentions are written `@Name` (display name) so the draft stays readable. Any conversion a destination needs happens only when finishing (see below); the file keeps `@Name`.

## Opening a draft

1. Write the initial content (or an empty file) to `<scratchpad>/<file name>`.
2. Run `"${CLAUDE_SKILL_DIR}/scripts/open-draft.sh" "<full path>"`. It prints the new pane ID, refuses names without a known destination prefix, labels the pane `✎ draft` (the editor shows the full name in a coloured header), and links the editor to this Claude pane. It opens Neovim when installed, vim otherwise; `DRAFT_EDITOR=vim` or `nvim` picks one. The first draft splits the Claude pane right; further drafts stack down the right column. Focus stays on the Claude pane.
3. When more than one draft is open, tell the user which pane holds which.
4. The first time in a session, tell the user the keys in one line: `Option+Enter` = ask about the selection (a note on the whole draft with nothing selected), `Option+R` = last reply, `Ctrl+S`/`Cmd+S` = look at my edits, `Ctrl+Z`/`Cmd+Z` also undoes Claude's edits, and for Linear drafts `Ctrl+P` = preview. Everything else types like any editor. (In the vim client: select + `Enter` = ask, `Enter` = note, `Tab` = reply, `:w` = look, `u` = undo.)

## Preview (Linear drafts)

`Ctrl+P` in the editor runs `scripts/preview.sh`: a glow pane takes the Claude pane's place and the Claude pane moves to a side tab labelled `⏸ claude (preview)`. Claude keeps running there, so requests from the editor and replies (its Claude box) work as usual, and glow reloads on every save. `Ctrl+P` again, or `q`/`Ctrl-C` in glow, moves Claude back to the same spot. While `.<name>.preview` exists next to a draft the preview is on: don't open new drafts then (they would land in the side tab); finish or ask the user to leave preview first. If the glow pane is closed some other way, Claude stays in the side tab; move it back with `herdr pane move <claude-pane> --tab <original tab> --split right --target-pane <a pane there>` or tell the user to drag it back.

## Messages from the editor

They arrive as user prompts in this exact shape:

- `[draft] saved "<name>"`: the user saved and wants Claude to look.
- `[draft] ask "<name>" <where> («<quote>»): <request>`: act on that passage. `<where>` is `line L:C1-C2` (part of one line), `lines L1:C1-L2:C2` (across lines; columns count characters, ends inclusive) or `lines A-B` (whole lines). `<quote>` is the selected text (whole lines for `lines A-B`), each line trimmed, joined with ` ⏎ `, cut at 160 characters. Positions can shift if the user kept typing; locate the passage by the quote, and treat exactly the quoted text as what the request is about.
- `[draft] note "<name>": <request>`: a request about the whole draft.

`<name>` is the file name without `.md`; the file is `<scratchpad>/<name>.md`. The user can also say "edited", "look", or similar in chat; handle it like a save.

## Handling a message

1. Read the draft. The on-disk change notice shows what the user changed.
2. For a save, collect every line starting with `//`: notes to Claude, not part of the draft. Quote them verbatim in chat as a blockquote first (they vanish from the file), act on them, and remove all `//` lines in the same edit. Ask and note requests are already in the chat history and need no quoting.
3. With no `//` notes on a save, the user saved their own edits: respect their wording, fix only clear problems (typos, broken formatting for the destination, inconsistencies the edit introduced). Never rewrite text the user just wrote.
4. Reply (see below).

## Replying

Every handled message ends with a reply of one to three short lines: "Looks good", what was fixed, or for a non-trivial change (restructuring, tone, cuts, a judgement call) what changed and why. Never repeat draft text; the user sees every edit live.

Write the reply to `<scratchpad>/.<name>.reply` (overwrite, plain text) after the last Edit of the draft, so the editor shows it once the edits have landed, and give the same text as the chat reply. When the skill runs as a plugin, a Stop hook sends Claude back once if a `[draft]` request ended without its reply file.

Which drafts get a reply file:
- A `[draft]` message from the editor: the draft it names. If handling it also changed other drafts, each of those gets its own reply about its own changes, never a copy of another draft's reply.
- A request typed in the Claude pane: no reply files; answer in chat only. The user is looking at the Claude pane, and the editor only shows Claude's working state for requests it sent itself.

## Editing protocol

- Read the draft immediately before every Edit; the user may have changed it. On-disk content is the truth; never revert the user's changes.
- Prefer small Edits over full rewrites so the user's cursor context survives the reload.
- If an Edit fails because the file changed after the Read (the editor autosaved), Read again and redo the edit against the new content.
- Format for the draft's destination (table above).

## Finishing

Never publish anything on your own. "Send it", "post it", "ship it", "draft it", "save it" and similar mean "do the destination's finishing step below"; anything beyond that needs a clear yes to an explicit question.

| Destination | Finishing step | Publishes? |
|---|---|---|
| Chat message (Slack) | Save as a Slack draft in the channel or DM from the file name | No: the user posts it |
| Linear comment | `save_comment` on the issue | Yes, so ask first |
| Linear doc | `save_document` (create, or `patch` an existing doc) | Yes, so ask first |
| Email | Copy the body to the clipboard | No: the user sends it |

Details per destination:
- **Chat message (Slack):** use `slack_send_message_draft` (load via ToolSearch). Before saving, replace every `@Name` with `<@USER_ID>`, looking up unknown IDs with `slack_search_users`. Then give a one-click link: for a thread reply the parent message's permalink `https://<workspace>.slack.com/archives/<channel_id>/p<thread_ts without the dot>`, otherwise the `channel_link` the tool returns; `<workspace>` is the subdomain from Slack links in the conversation. Don't ask whether to post: the user posts from Slack. If the user asks Claude to actually post, ask first and post only after a clear yes.
- **Linear comment:** Linear comments have no draft state. Ask "Post this as a comment on ENG-123?", call `save_comment` only after a clear yes, then give the issue link.
- **Linear doc:** ask where it belongs (project or issue) if unknown, ask before `save_document`, then give the doc link.
- **Email:** copy the body (everything after the header block) with `pbcopy`, then give the `To:`/`Cc:`/`Subject:` values in one chat line for the user to paste.

## Cleanup

- When the user says the draft went out ("Sent", "Posted", or after Claude published it), clean up without asking: close its pane with `herdr pane close <pane-id>`, delete the draft file and its `.reply` file, and confirm in one line. If several drafts are open and it is unclear which one, ask. "Sent both" cleans up each.
- If the user says a draft is done or abandoned without it going out, close its pane but keep the file unless they ask to delete it. The editor autosaves, so the file survives the close.
- Never close panes this skill did not create, and never split the Claude pane downward or a second time.
