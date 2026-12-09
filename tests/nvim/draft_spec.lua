-- The draft client (init.lua) on top of modeless editing: the agent's keys,
-- the ask/note box, the reply box, saving and reloads. It starts beside Claude;
-- the agent tests switch to Codex and others. Messages to the agent are
-- recorded instead of going through bridge.sh, except in the tests that run
-- bridge.sh against the fake herdr. Run through tests/nvim/run.sh.
local here = vim.fn.fnamemodify(debug.getinfo(1, 'S').source:sub(2), ':p:h')
package.path = here .. '/?.lua;' .. package.path
local T = require('harness')
local clip = T.fake_clipboard()

local api = vim.api
local dir = vim.env.TEST_TMP .. '/drafts'
vim.fn.mkdir(dir, 'p')
local NAME = 'slack @test (spec)'
local path = dir .. '/' .. NAME .. '.md'
vim.fn.writefile({ '' }, path)

vim.o.columns = 80
vim.o.lines = 24
vim.cmd('edit ' .. vim.fn.fnameescape(path))

local d = require('draft_beside.draft')
local link = require('draft_beside.link')
local ask = require('draft_beside.ask')
d.agent = 'test-pane'
local reply_file = d.side_file('reply')

local sent = {}
local real_send = link.send
link.send = function(msg)
  sent[#sent + 1] = msg
end
local rich = require('draft_beside.rich')
local real_toggle = rich.toggle
local toggles = 0
rich.toggle = function()
  toggles = toggles + 1
end
-- First poll notes the reply file's state
link.poll()

local draft_win = api.nvim_get_current_win()

-- The floating boxes on screen: title and text. A box is a bordered float;
-- the ask box's input is a borderless float inside it, and counts as that
-- box (`win` is then the input window, `frame` the bordered one).
local find = require('modeless.find')

-- The Claude boxes on screen (not the editor's find box): title and text
local function boxes()
  local out, by_win = {}, {}
  local function text(w)
    return vim.trim(table.concat(api.nvim_buf_get_lines(api.nvim_win_get_buf(w), 0, -1, false), '\n'))
  end
  local inner = {}
  for _, w in ipairs(api.nvim_list_wins()) do
    local cfg = api.nvim_win_get_config(w)
    if cfg.relative == 'win' then
      inner[#inner + 1] = { win = w, parent = cfg.win }
    elseif cfg.relative ~= '' and api.nvim_win_get_buf(w) ~= find.buf() then
      local title = ''
      for _, chunk in ipairs(cfg.title or {}) do
        title = title .. chunk[1]
      end
      local b = { win = w, frame = w, title = vim.trim(title), text = text(w) }
      out[#out + 1] = b
      by_win[w] = b
    end
  end
  for _, i in ipairs(inner) do
    local b = by_win[i.parent]
    if b then
      b.win, b.text = i.win, text(i.win)
    end
  end
  return out
end

local function box_texts()
  return vim.tbl_map(function(b)
    return b.text
  end, boxes())
end

local function write_reply(lines)
  vim.fn.writefile(lines, reply_file)
end

local function in_draft()
  T.eq(draft_win, api.nvim_get_current_win(), 'current window is the draft')
end

-- The note extmarks in the draft, as sorted strings: "bracket R:C-C" (a
-- bracket in the box border colour), "virt R:C <text>", "<group> R:C-R:C"
-- (rows from 1, byte columns from 0)
local notes = require('draft_beside.notes')
local box = require('draft_beside.box')
local function note_marks(buf)
  local out = {}
  for _, m in ipairs(api.nvim_buf_get_extmarks(buf or d.buf, notes.ns, 0, -1, { details = true })) do
    local row, col, det = m[2] + 1, m[3], m[4]
    if det.hl_group == 'DraftBesideNoteBracket' then
      out[#out + 1] = ('bracket %d:%d-%d'):format(row, col, det.end_col)
    elseif det.virt_text then
      local t = ''
      for _, c in ipairs(det.virt_text) do
        t = t .. c[1]
      end
      out[#out + 1] = ('virt %d:%d %s'):format(row, col, t)
    else
      out[#out + 1] = ('%s %d:%d-%d:%d'):format(det.hl_group, row, col, det.end_row + 1, det.end_col)
    end
  end
  table.sort(out)
  return out
end

-- Note marks against a list in any order
local function marks_eq(want, what)
  want = vim.deepcopy(want)
  table.sort(want)
  T.eq(want, note_marks(), what)
end

-- The cursor's screen cell in the draft window
local function cell()
  vim.cmd('redraw')
  return { vim.fn.winline(), vim.fn.wincol() }
end

-- The draft window's first text line on screen
local function screen_row(width)
  vim.cmd('redraw')
  local pos = api.nvim_win_get_position(draft_win)
  local info = vim.fn.getwininfo(draft_win)[1]
  local row = ''
  for c = 1, width do
    row = row .. vim.fn.screenstring(pos[1] + 2, pos[2] + info.textoff + c)
  end
  return row
end

T.before_each = function()
  sent = {}
  toggles = 0
  if api.nvim_get_current_win() ~= draft_win then
    api.nvim_set_current_win(draft_win)
  end
end

T.after_each = function()
  if find.is_open() then
    find.cancel()
    T.wait()
  end
  if ask.is_open() then
    ask.cancel()
    T.wait(80)
  end
  for _, b in ipairs(boxes()) do
    pcall(api.nvim_win_close, b.win, true)
    pcall(api.nvim_win_close, b.frame, true)
  end
  os.remove(reply_file)
  link.poll()
  T.wait()
end

-- ── saving ─────────────────────────────────────────────────────────────────
T.test('Ctrl+S typing saves and tells Claude', function()
  T.set('ab|c')
  T.press('<C-s>')
  T.expect('ab|c')
  T.eq({ '[draft] saved "' .. NAME .. '"' }, sent, 'messages')
  T.eq({ 'abc' }, vim.fn.readfile(path), 'file')
end)
T.test('Cmd+S saves and tells Claude, typing and selecting', function()
  T.set('ab|c')
  T.press('<D-s>')
  T.set('a[b>c')
  T.press('<D-s>')
  T.expect('a[b>c')
  T.eq({ '[draft] saved "' .. NAME .. '"', '[draft] saved "' .. NAME .. '"' }, sent, 'messages')
end)
T.test('Ctrl+S selecting saves, tells Claude and keeps the selection', function()
  T.set('a[bc>d')
  T.press('<C-s>')
  T.expect('a[bc>d')
  T.eq({ '[draft] saved "' .. NAME .. '"' }, sent, 'messages')
end)
T.test('autosave after a pause in typing sends nothing', function()
  T.set('ab|')
  T.type('cd')
  T.wait(600)
  T.eq({ 'abcd' }, vim.fn.readfile(path), 'file')
  T.eq({}, sent, 'messages')
  T.expect('abcd|')
end)
T.test('Ctrl+Q autosaves then quits, typing and selecting', function()
  local qall = vim.cmd.qall
  local quits = 0
  vim.cmd.qall = function() quits = quits + 1 end
  T.set('ab|')
  T.type('Q1')
  T.press('<C-q>')
  T.eq({ 'abQ1' }, vim.fn.readfile(path), 'file after typing Ctrl+Q')
  T.set('[ab>')
  T.type('Q2')
  T.press('<S-Left><C-q>')
  T.eq({ 'Q2' }, vim.fn.readfile(path), 'file after selecting Ctrl+Q')
  vim.cmd.qall = qall
  T.eq(2, quits, 'quits')
  T.eq({}, sent, 'messages')
end)

-- ── Ctrl+T ───────────────────────────────────────────────────────────────
T.test('Ctrl+T typing switches between rich and text mode', function()
  T.set('ab|c')
  T.press('<C-t>')
  T.expect('ab|c')
  T.eq(1, toggles, 'switches')
end)
T.test('Ctrl+T selecting switches modes and keeps the selection', function()
  T.set('a[bc>d')
  T.press('<C-t>')
  T.expect('a[bc>d')
  T.eq(1, toggles, 'switches')
end)

-- ── Ctrl+Enter: note and ask ─────────────────────────────────────────────
T.test('Ctrl+Enter typing opens the note box; Enter sends a note', function()
  T.set('hello world|')
  T.press('<C-CR>')
  local b = boxes()
  T.eq(1, #b, 'boxes')
  T.eq('Claude', b[1].title, 'title')
  T.eq(b[1].win, api.nvim_get_current_win(), 'box has focus')
  T.type('make it shorter')
  T.expect('make it shorter|')
  T.press('<CR>', 80)
  T.eq({ '[draft] note "' .. NAME .. '": make it shorter' }, sent, 'messages')
  T.eq({}, boxes(), 'boxes')
  in_draft()
  T.expect('hello world|')
end)
T.test('Ctrl+Enter selecting opens the ask box for the selection', function()
  T.set('first\nsecond\nabcd[efghijkl>mn')
  T.press('<C-CR>')
  local b = boxes()
  T.eq(1, #b, 'boxes')
  T.eq('Claude · 3:5-12', b[1].title, 'title')
  T.type('fix it')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" line 3:5-12 («efghijkl»): fix it' }, sent, 'messages')
  in_draft()
  T.expect('first\nsecond\nabcdefghijkl|mn')
end)
T.test('Ctrl+Enter on a selection made backwards', function()
  T.set('ab<cd]e')
  T.press('<C-CR>')
  T.eq('Claude · 1:3-4', boxes()[1].title, 'title')
  T.type('q')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" line 1:3-4 («cd»): q' }, sent, 'messages')
  T.expect('ab|cde')
end)
T.test('ask columns count characters (é, Ü)', function()
  T.set('é Ü [abc> x')
  T.press('<C-CR>')
  T.eq('Claude · 1:5-7', boxes()[1].title, 'title')
  T.type('q')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" line 1:5-7 («abc»): q' }, sent, 'messages')
end)
T.test('ask on one character', function()
  T.set('ab[c>d')
  T.press('<C-CR>')
  T.type('q')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" line 1:3 («c»): q' }, sent, 'messages')
end)
T.test('ask across lines', function()
  T.set('ab[c\n  de>f')
  T.press('<C-CR>')
  T.eq('Claude · 1:3-2:4', boxes()[1].title, 'title')
  T.type('q')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" lines 1:3-2:4 («c ⏎ de»): q' }, sent, 'messages')
end)
T.test('Esc in the ask box cancels and goes back to the selection\'s end', function()
  T.set('one [two> three')
  T.press('<C-CR>')
  T.type('never mind')
  T.press('<Esc>', 80)
  T.eq({}, sent, 'messages')
  T.eq({}, boxes(), 'boxes')
  in_draft()
  T.expect('one two| three')
end)
T.test('Ctrl+C in the ask box cancels', function()
  T.set('ab|c')
  T.press('<C-CR>')
  T.type('x')
  T.press('<C-c>', 80)
  T.eq({}, sent, 'messages')
  in_draft()
  T.expect('ab|c')
end)
T.test('an empty request sends nothing', function()
  T.set('ab|c')
  T.press('<C-CR>')
  T.press('<CR>', 80)
  T.eq({}, sent, 'messages')
  T.expect('ab|c')
end)
T.test('app keys do nothing inside the ask box', function()
  T.set('ab|c')
  T.press('<C-CR>')
  T.type('abc')
  T.press('<C-CR><C-S-CR><C-r><C-s><C-t><C-f><M-x><D-s><D-f><D-k><D-S-k>')
  T.expect('abc|')
  T.eq(1, #boxes(), 'boxes')
  T.eq({}, sent, 'messages')
  T.eq(0, toggles, 'mode switches')
  T.press('<D-g><F3><D-S-g><D-G><S-F3>')
  T.expect('abc|')
  T.press('<S-Left><C-CR><C-S-CR><C-r><C-s><C-t><D-f><C-f><D-g><F3><D-S-g><S-F3>')
  T.expect('ab<c]')
  T.eq(1, #boxes(), 'boxes')
  T.eq({}, sent, 'messages')
  T.eq(0, toggles, 'mode switches')
end)
T.test('typing keys work in the ask box', function()
  T.set('|')
  T.press('<C-CR>')
  T.type('one two three')
  T.press('<M-b>')
  T.expect('one two |three')
  T.press('<M-BS>')
  T.expect('one |three')
  T.press('<M-f>')
  T.expect('one three|')
  T.press('<C-a>')
  T.expect('|one three')
  T.press('<C-e>')
  T.expect('one three|')
  T.press('<M-S-Left>')
  T.expect('one <three]')
  T.type('four')
  T.expect('one four|')
  T.press('<C-u>')
  T.expect('|')
  T.type('ok')
  T.press('<CR>', 80)
  T.eq({ '[draft] note "' .. NAME .. '": ok' }, sent, 'messages')
end)

-- ── the reply box ──────────────────────────────────────────────────────────
T.test('Ctrl+R typing shows the last reply until the next typed key; ↑ then moves', function()
  write_reply({ 'Done: shortened it.', '', 'Second line' })
  T.set('one\ntw|o')
  T.press('<C-r>')
  T.eq({ 'Done: shortened it.\n Second line' }, box_texts(), 'boxes')
  T.expect('one\ntw|o')
  -- A pause (CursorHoldI, autosave) doesn't close it
  T.wait(500)
  T.eq(1, #boxes(), 'boxes after a pause')
  T.press('<Up>')
  T.eq({}, boxes(), 'boxes')
  T.expect('on|e\ntwo')
end)
T.test('Ctrl+R: the next letter closes the reply and is typed', function()
  write_reply({ 'Reply' })
  T.set('ab|')
  T.press('<C-r>')
  T.eq(1, #boxes(), 'boxes')
  T.type('x')
  T.eq({}, boxes(), 'boxes')
  T.expect('abx|')
end)
T.test('Ctrl+R: ↓ closes the reply and moves', function()
  write_reply({ 'Reply' })
  T.set('a|b\ncd')
  T.press('<C-r>')
  T.press('<Down>')
  T.eq({}, boxes(), 'boxes')
  T.expect('ab\nc|d')
end)
T.test('Ctrl+R selecting shows the reply and keeps the selection; → then drops it', function()
  write_reply({ 'Reply' })
  T.set('a[bc>d')
  T.press('<C-r>')
  T.eq({ 'Reply' }, box_texts(), 'boxes')
  T.expect('a[bc>d')
  T.press('<Right>')
  T.eq({}, boxes(), 'boxes')
  T.expect('abc|d')
end)
T.test('Ctrl+R with no reply yet says so', function()
  T.set('ab|')
  T.press('<C-r>')
  T.eq({ 'No reply from Claude yet' }, box_texts(), 'boxes')
  T.expect('ab|')
end)
T.test('a new reply file shows in the box', function()
  T.set('ab|')
  write_reply({ 'Fresh reply' })
  link.poll()
  T.eq({ 'Fresh reply' }, box_texts(), 'boxes')
  T.expect('ab|')
end)
T.test('opening the ask box closes the reply box', function()
  write_reply({ 'Reply' })
  T.set('ab|')
  T.press('<C-r>')
  T.press('<C-CR>')
  local b = boxes()
  T.eq(1, #b, 'boxes')
  T.eq(b[1].win, api.nvim_get_current_win(), 'the ask box')
end)
T.test('a reply arriving during the ask box is held, then shown when the ask is cancelled', function()
  T.set('ab|')
  T.press('<C-CR>')
  write_reply({ 'Held reply' })
  link.poll()
  T.eq({ '' }, box_texts(), 'only the (empty) ask box')
  T.press('<Esc>', 80)
  T.eq({ 'Held reply' }, box_texts(), 'boxes')
  in_draft()
  T.expect('ab|')
end)
T.test('a reply held during the ask box is dropped when the ask is sent', function()
  T.set('ab|')
  T.press('<C-CR>')
  write_reply({ 'Held reply' })
  link.poll()
  T.type('go')
  T.press('<CR>', 80)
  T.eq({}, box_texts(), 'boxes')
  T.eq(1, #sent, 'messages')
end)

-- ── the editor's find box next to Claude's boxes ──────────────────────────
T.test('draft keys do nothing in the find box', function()
  write_reply({ 'Reply' })
  T.set('one |two')
  T.press('<D-f>')
  T.type('two')
  T.press('<C-CR><C-S-CR><C-r><C-s><D-s><C-t>')
  T.eq(true, find.is_open(), 'find box open')
  T.eq(find.buf(), api.nvim_get_current_buf(), 'find box focused')
  T.expect('two|')
  T.eq({}, boxes(), 'Claude boxes')
  T.eq({}, sent, 'messages')
  T.eq(0, toggles, 'mode switches')
  T.press('<CR>')
  in_draft()
  T.expect('one [two>')
end)
T.test('a reply arriving while the find box is open shows beside it', function()
  T.set('one |two')
  T.press('<D-f>')
  T.type('tw')
  write_reply({ 'Fresh reply' })
  link.poll()
  T.eq({ 'Fresh reply' }, box_texts(), 'Claude boxes')
  T.eq(find.buf(), api.nvim_get_current_buf(), 'find box keeps focus')
  T.wait(500)
  T.eq('i', api.nvim_get_mode().mode, 'mode')
  T.eq(find.buf(), api.nvim_get_current_buf(), 'find box keeps focus after a pause')
  T.press('<Esc>')
  in_draft()
  T.expect('one |two')
  T.eq({ 'Fresh reply' }, box_texts(), 'Claude boxes')
end)
T.test('Cmd+F closes the reply box like any typed key and opens find', function()
  write_reply({ 'Reply' })
  T.set('ab|')
  T.press('<C-r>')
  T.eq(1, #boxes(), 'reply box')
  T.press('<D-f>')
  T.eq({}, boxes(), 'Claude boxes')
  T.eq(true, find.is_open(), 'find box open')
end)
-- The destination's colour: this draft is a Slack one
local SLACK = tonumber(d.dests.slack[2]:sub(2), 16)

T.test("the find box uses the destination's colour", function()
  T.set('ab|')
  T.press('<D-f>')
  T.eq('NormalFloat:ModelessFindText,FloatBorder:ModelessFindBorder,FloatTitle:ModelessFindTitle',
    vim.wo.winhighlight, 'winhighlight')
  T.eq(SLACK, api.nvim_get_hl(0, { name = 'ModelessFindBorder' }).fg, 'border')
  T.eq(SLACK, api.nvim_get_hl(0, { name = 'ModelessFindTitle' }).fg, 'title')
  T.eq(0xe0e2ea, api.nvim_get_hl(0, { name = 'ModelessFindText' }).fg, 'text')
end)

T.test("the current match is drawn in the destination's colour, unlike the other matches", function()
  T.eq(SLACK, api.nvim_get_hl(0, { name = 'ModelessFindCurrent' }).bg, 'current match colour')
  T.set('beta |x beta y beta')
  T.press('<D-f>beta')
  vim.cmd.redraw()
  local function cell(col)
    local p = vim.fn.screenpos(draft_win, 1, col + 1)
    return vim.fn.screenattr(p.row, p.col)
  end
  T.eq(true, cell(7) ~= cell(0), 'current differs from the first match')
  T.eq(cell(0), cell(14), 'the others look alike')
  T.press('<CR>')
  T.expect('beta x [beta> y beta')
  vim.cmd.redraw()
  T.eq(true, cell(7) ~= cell(0) and cell(7) ~= cell(5), 'the selection shows on the match')
end)

-- ── one-line inputs (the ask box) ──────────────────────────────────────────
for _, k in ipairs({ '<S-CR>', '<C-CR>', '<C-S-CR>', '<M-CR>', '<M-S-CR>', '<D-CR>', '<C-j>' }) do
  T.test(k .. ' in the ask box adds no line break and sends nothing', function()
    T.set('ab|')
    T.press('<C-CR>')
    T.type('a')
    T.press(k)
    T.type('b')
    T.eq({ 'ab' }, api.nvim_buf_get_lines(0, 0, -1, false), 'one line')
    T.eq({}, sent, 'messages')
    T.press('<CR>', 80)
    T.eq({ '[draft] note "' .. NAME .. '": ab' }, sent, 'messages')
  end)
end
T.test('pasting lines into the ask box joins them with spaces', function()
  vim.fn.setreg('+', { 'one', 'two' }, 'V')
  T.set('ab|')
  T.press('<C-CR><D-v>')
  T.eq({ 'one two' }, api.nvim_buf_get_lines(0, 0, -1, false), 'one line')
end)

-- ── Claude's edits ─────────────────────────────────────────────────────────
T.test('Claude\'s edit reloads as its own undo step', function()
  T.set('hello|')
  T.wait(500)
  T.type(' you')
  T.wait(500)
  T.eq({ 'hello you' }, vim.fn.readfile(path), 'autosaved')
  vim.fn.writefile({ 'hello you', 'from claude' }, path)
  link.poll()
  T.eq({ 'hello you', 'from claude' }, api.nvim_buf_get_lines(0, 0, -1, false), 'reloaded')
  T.eq('i', api.nvim_get_mode().mode, 'mode')
  T.press('<C-z>')
  T.expect('hello you|')
  T.press('<C-z>')
  T.expect('hello|')
  T.eq({}, sent, 'messages')
end)

T.test('highlighting survives Claude\'s edit', function()
  T.set('a|')
  T.wait(500)
  vim.fn.writefile({ 'see https://x.io', 'a ⟦note⟧' }, path)
  link.poll()
  T.wait()
  T.eq('DraftBesideUrl', vim.fn.synIDattr(vim.fn.synID(1, 6, 1), 'name'), 'url')
  marks_eq({ 'DraftBesideNote 2:5-2:9', 'bracket 2:2-5', 'bracket 2:9-12', 'virt 2:2 ✻ ' }, 'note')
end)


-- ── notes to Claude: ⟦…⟧ ───────────────────────────────────────────────────
-- Byte columns: ⟦ and ⟧ are 3 bytes each, so in "ab⟦note⟧cd" the ⟦ is 2-5,
-- the text 5-9 and the ⟧ 9-12.
local NOTE = { 'DraftBesideNote 1:5-1:9', 'bracket 1:2-5', 'bracket 1:9-12', 'virt 1:2 ✻ ' }

T.test('Ctrl+Shift+Enter typing inserts an empty note with the cursor in it', function()
  T.set('ab|cd')
  T.press('<C-S-CR>')
  T.expect('ab⟦|⟧cd')
  T.type('note')
  T.expect('ab⟦note|⟧cd')
  marks_eq(NOTE, 'marks')
end)
T.test('one Ctrl+Z removes an inserted note', function()
  T.set('ab|')
  T.type('xy')
  T.press('<C-S-CR>')
  T.expect('abxy⟦|⟧')
  T.press('<C-z>')
  T.eq({ 'abxy' }, api.nvim_buf_get_lines(0, 0, -1, false), 'text')
  marks_eq({}, 'marks')
  T.press('<C-y>')
  T.eq({ 'abxy⟦⟧' }, api.nvim_buf_get_lines(0, 0, -1, false), 'text after redo')
  marks_eq({ 'bracket 1:4-7', 'bracket 1:7-10', 'virt 1:4 ✻ ' }, 'marks after redo')
end)
T.test('Ctrl+Shift+Enter on a selection wraps it, typing before the ⟧', function()
  T.set('a[bc>d')
  T.press('<C-S-CR>')
  T.expect('a⟦bc|⟧d')
  T.type('!')
  T.expect('a⟦bc!|⟧d')
  T.set('a<bc]d')
  T.press('<C-S-CR>')
  T.expect('a⟦bc|⟧d')
end)
T.test('wrapping a selection across lines', function()
  T.set('a[b\nc>d')
  T.press('<C-S-CR>')
  T.expect('a⟦b\nc|⟧d')
  marks_eq({ 'DraftBesideNote 1:4-2:1', 'bracket 1:1-4', 'bracket 2:1-4', 'virt 1:1 ✻ ' }, 'marks')
end)
T.test('one Ctrl+Z removes a wrap', function()
  T.set('a[bc>d')
  T.press('<C-S-CR>')
  T.press('<C-z>')
  T.eq({ 'abcd' }, api.nvim_buf_get_lines(0, 0, -1, false), 'text')
  T.eq('i', api.nvim_get_mode().mode, 'mode')
end)
T.test('Ctrl+Shift+Enter inside a note does nothing', function()
  for _, s in ipairs({ 'ab⟦|note⟧', 'ab⟦no|te⟧', 'ab⟦note|⟧', 'ab⟦|⟧' }) do
    T.set(s)
    T.press('<C-S-CR>')
    T.expect(s, s)
  end
end)
T.test('Ctrl+Shift+Enter on a selection in, across or around a note does nothing', function()
  for _, s in ipairs({ 'ab⟦n[ot>e⟧', 'ab⟦[note>⟧', 'a[b⟦no>te⟧', 'ab⟦no[te⟧c>d', 'a[b⟦note⟧c>d', 'a[⟦⟧>b', 'a[b⟧>c' }) do
    T.set(s)
    T.press('<C-S-CR>')
    T.expect(s, s)
  end
end)
T.test('a note right after another one', function()
  T.set('⟦a⟧|')
  T.press('<C-S-CR>')
  T.expect('⟦a⟧⟦|⟧')
end)

T.test('note rendering: brackets in the box border colour, text in its text colour, ✻ without mascot images', function()
  T.set('ab⟦note⟧cd|')
  marks_eq(NOTE, 'marks')
  T.eq(0, vim.wo[draft_win].conceallevel, 'conceallevel')
  local bracket = api.nvim_get_hl(0, { name = 'DraftBesideNoteBracket', link = false })
  T.eq({ 0xd77757, nil }, { bracket.fg, bracket.bg }, 'bracket colours')
  local hl = api.nvim_get_hl(0, { name = 'DraftBesideNote', link = false })
  local box_text = api.nvim_get_hl(0, { name = 'DraftBesideBoxText', link = false })
  T.eq({ box_text.fg, nil }, { hl.fg, hl.bg }, 'note colours: the box text colour, no background')
  T.eq('ab✻ ⟦note⟧cd', screen_row(12), 'screen')
end)
T.test('note rendering with mascot images: the idle frame as placeholder cells', function()
  local still = box.mascot_still
  box.mascot_still = function(state)
    return state == 'idle' and { id = 0x4d0200, cols = 3 } or nil
  end
  T.set('ab⟦note⟧cd|')
  notes.render(d.buf, true)
  box.mascot_still = still
  local m = api.nvim_buf_get_extmarks(d.buf, notes.ns, { 0, 2 }, { 0, 2 }, { details = true })
  local virt
  for _, x in ipairs(m) do
    virt = x[4].virt_text or virt
  end
  T.eq({ { require('draft_beside.kitty').cells(3), 'DraftBesideNoteMascot4d0200' }, { ' ', 'DraftBesideNote' } },
    virt, 'virt text')
  T.eq({ fg = 0x4d0200 }, api.nvim_get_hl(0, { name = 'DraftBesideNoteMascot4d0200' }), 'cell colours')
  notes.render(d.buf, true)
end)
T.test('note rendering: two notes on a line, line start and end', function()
  T.set('⟦a⟧ x ⟦b⟧|')
  marks_eq({ 'DraftBesideNote 1:3-1:4', 'DraftBesideNote 1:13-1:14', 'bracket 1:0-3', 'bracket 1:10-13',
    'bracket 1:14-17', 'bracket 1:4-7', 'virt 1:0 ✻ ', 'virt 1:10 ✻ ' }, 'marks')
end)
T.test('note rendering: across lines, an empty line, the end of the buffer', function()
  T.set('a⟦one\n\ntwo⟧\n⟦⟧|')
  marks_eq({ 'DraftBesideNote 1:4-3:3', 'bracket 1:1-4', 'bracket 3:3-6', 'bracket 4:0-3', 'bracket 4:3-6',
    'virt 1:1 ✻ ', 'virt 4:0 ✻ ' }, 'marks')
end)
T.test('note rendering: a long note wrapping across screen lines', function()
  local long = string.rep('word ', 30)
  T.set('x ⟦' .. long .. '⟧ y|')
  marks_eq({ ('DraftBesideNote 1:5-1:%d'):format(5 + #long), 'bracket 1:2-5',
    ('bracket 1:%d-%d'):format(5 + #long, 8 + #long), 'virt 1:2 ✻ ' }, 'marks')
end)
T.test('broken notes: an unclosed ⟦ or a stray ⟧ shows red, nothing else coloured', function()
  T.set('ab⟦cd\nef|')
  marks_eq({ 'DraftBesideNoteBroken 1:2-1:5' }, 'unclosed')
  T.set('ab⟧cd|')
  marks_eq({ 'DraftBesideNoteBroken 1:2-1:5' }, 'stray')
  T.set('⟦a⟦b⟧|')
  marks_eq({ 'DraftBesideNote 1:7-1:8', 'DraftBesideNoteBroken 1:0-1:3', 'bracket 1:4-7', 'bracket 1:8-11',
    'virt 1:4 ✻ ' }, 'second ⟦ before the ⟧')
  T.set('⟦a⟧ ⟦b|')
  marks_eq({ 'DraftBesideNote 1:3-1:4', 'DraftBesideNoteBroken 1:8-1:11', 'bracket 1:0-3', 'bracket 1:4-7',
    'virt 1:0 ✻ ' }, 'unclosed after a note')
  local hl = api.nvim_get_hl(0, { name = 'DraftBesideNoteBroken' })
  T.eq(0xff5f5f, hl.fg, 'red')
end)
T.test('notes re-render after Claude rewrites the file', function()
  T.set('a|')
  T.wait(500)
  vim.fn.writefile({ 'ab⟦note⟧cd' }, path)
  link.poll()
  T.wait()
  marks_eq(NOTE, 'marks')
end)
T.test('Claude removing the note the cursor is in: text and cursor stay sensible', function()
  T.set('ab⟦no|te⟧cd')
  T.wait(500)
  vim.fn.writefile({ 'abcd' }, path)
  link.poll()
  T.wait()
  marks_eq({}, 'marks')
  T.expect('abcd|')
  T.set('xy ab⟦no|te⟧cd')
  T.wait(500)
  vim.fn.writefile({ 'xy ab⟦note changed by Claude⟧cd' }, path)
  link.poll()
  T.wait()
  T.expect('xy ab⟦no|te changed by Claude⟧cd')
  T.eq(4, #note_marks(), 'marks')
end)
T.test('notes re-render after undo and redo', function()
  T.set('ab|')
  T.wait(400)
  T.type('⟦x⟧')
  marks_eq({ 'DraftBesideNote 1:5-1:6', 'bracket 1:2-5', 'bracket 1:6-9', 'virt 1:2 ✻ ' }, 'typed')
  T.press('<C-z>')
  T.eq({ 'ab' }, api.nvim_buf_get_lines(0, 0, -1, false), 'undone')
  marks_eq({}, 'after undo')
  T.press('<C-y>')
  T.eq(4, #note_marks(), 'after redo')
end)
T.test('pasting a note renders it; a lone bracket shows red', function()
  clip['+'] = { { 'x ⟦p⟧ y' }, 'v' }
  T.set('ab|')
  T.press('<D-v>')
  marks_eq({ 'DraftBesideNote 1:7-1:8', 'bracket 1:4-7', 'bracket 1:8-11', 'virt 1:4 ✻ ' }, 'note')
  clip['+'] = { { '⟧' }, 'v' }
  T.set('ab|')
  T.press('<D-v>')
  marks_eq({ 'DraftBesideNoteBroken 1:2-1:5' }, 'bracket')
end)
T.test('Enter inside a note makes it multi-line', function()
  T.set('ab⟦no|te⟧')
  T.press('<CR>')
  T.expect('ab⟦no\n|te⟧')
  marks_eq({ 'DraftBesideNote 1:5-2:2', 'bracket 1:2-5', 'bracket 2:2-5', 'virt 1:2 ✻ ' }, 'marks')
end)
T.test('// lines are plain text', function()
  T.set('// hello|')
  T.eq('', vim.fn.synIDattr(vim.fn.synID(1, 4, 1), 'name'), 'syntax')
  marks_eq({}, 'marks')
end)

-- The brackets are ordinary characters for the cursor
local function steps(start, key, want)
  T.set(start)
  for _, w in ipairs(want) do
    T.press(key)
    T.expect(w, key .. ' to ' .. w)
  end
end
T.test('→ steps one character at a time across brackets, also out of a note ending the line', function()
  steps('a|b⟦no⟧c', '<Right>', { 'ab|⟦no⟧c', 'ab⟦|no⟧c', 'ab⟦n|o⟧c', 'ab⟦no|⟧c', 'ab⟦no⟧|c', 'ab⟦no⟧c|' })
  steps('a⟦n|o⟧\nx', '<Right>', { 'a⟦no|⟧\nx', 'a⟦no⟧|\nx' })
  steps('a|⟦⟧b', '<Right>', { 'a⟦|⟧b', 'a⟦⟧|b', 'a⟦⟧b|' })
end)
T.test('← steps one character at a time across brackets, into a note from the right', function()
  steps('ab⟦no⟧c|', '<Left>', { 'ab⟦no⟧|c', 'ab⟦no|⟧c', 'ab⟦n|o⟧c', 'ab⟦|no⟧c', 'ab|⟦no⟧c', 'a|b⟦no⟧c' })
  steps('a⟦⟧b|', '<Left>', { 'a⟦⟧|b', 'a⟦|⟧b', 'a|⟦⟧b' })
end)
T.test('every ←/→ press moves the cursor one cell on screen', function()
  local text = 'ab⟦no⟧c⟦⟧d'
  T.set('|' .. text)
  local last = cell()
  for i = 1, vim.fn.strchars(text) do
    T.press('<Right>')
    local now = cell()
    -- the mascot (✻ and a space) stands between the positions before and after a ⟦
    T.eq(true, now[2] > last[2], ('→ %d moves (%s)'):format(i, T.render()))
    last = now
  end
  T.expect(text .. '|')
  for i = 1, vim.fn.strchars(text) do
    T.press('<Left>')
    local now = cell()
    T.eq(true, now[2] < last[2], ('← %d moves (%s)'):format(i, T.render()))
    last = now
  end
  T.expect('|' .. text)
end)
T.test('Shift+←/→ select one character at a time across brackets', function()
  steps('ab⟦no|⟧cd', '<S-Right>', { 'ab⟦no[⟧>cd', 'ab⟦no[⟧c>d' })
  steps('ab⟦|no⟧cd', '<S-Left>', { 'ab<⟦]no⟧cd', 'a<b⟦]no⟧cd' })
end)
T.test('Backspace or Delete in an empty note removes both brackets', function()
  T.set('ab⟦|⟧cd')
  T.press('<BS>')
  T.expect('ab|cd')
  T.set('ab⟦|⟧cd')
  T.press('<Del>')
  T.expect('ab|cd')
  T.eq({}, note_marks(), 'marks')
end)
T.test('Backspace/Delete on a note bracket unwrap the note, one Ctrl+Z restores it', function()
  T.set('ab⟦note⟧|cd')
  T.wait(400)
  T.press('<BS>')
  T.expect('abnote|cd')
  T.eq({}, note_marks(), 'no marks left')
  T.press('<C-z>')
  T.eq({ 'ab⟦note⟧cd' }, api.nvim_buf_get_lines(0, 0, -1, false), 'undo restores the note')
  T.set('ab⟦|note⟧cd')
  T.press('<BS>')
  T.expect('ab|notecd')
  T.set('ab|⟦note⟧cd')
  T.press('<Del>')
  T.expect('ab|notecd')
  T.set('ab⟦note|⟧cd')
  T.press('<Del>')
  T.expect('abnote|cd')
  T.set('ab⟦⟧|cd')
  T.press('<BS>')
  T.expect('ab|cd')
  T.set('a⟦one\ntwo⟧|b')
  T.press('<BS>')
  T.expect('aone\ntwo|b')
end)
T.test('Cmd+Backspace through a note bracket removes its partner too; one Ctrl+Z restores', function()
  T.set('ab ⟦no|te⟧ cd')
  T.wait(400)
  T.press('<C-u>')
  T.expect('|te cd')
  T.press('<C-z>')
  T.eq({ 'ab ⟦note⟧ cd' }, api.nvim_buf_get_lines(0, 0, -1, false), 'undo restores')
  T.set('x ⟦a⟧ y ⟦b|c⟧')
  T.press('<D-BS>')
  T.expect('|c')
  T.set('ab ⟦note⟧ c|d')
  T.press('<C-u>')
  T.expect('|d')
end)
T.test('deleting or cutting a selection with one note bracket removes its partner', function()
  T.set('a[b⟦c>d⟧e')
  T.press('<BS>')
  T.expect('a|de')
  T.set('a⟦b[c⟧d>e')
  T.press('<Del>')
  T.expect('ab|e')
  T.set('a[b⟦c>d⟧e')
  T.press('<D-x>')
  T.expect('a|de')
  T.eq({ 'b⟦c' }, clip['+'][1], 'cut text on the clipboard')
  T.set('a[b⟦c⟧>e')
  T.press('<BS>')
  T.expect('a|e')
end)
T.test('Backspace/Delete on an unpaired bracket delete just it', function()
  T.set('ab⟦|note')
  T.press('<BS>')
  T.expect('ab|note')
  T.set('ab note⟧|')
  T.press('<BS>')
  T.expect('ab note|')
end)
T.test('Option+Backspace deletes a word with the bracket next to it, unwrapping the note', function()
  steps('ab⟦one two⟧|', '<M-BS>', { 'abone |', '|' })
  steps('ab⟦one two|⟧', '<M-BS>', { 'ab⟦one |⟧', 'ab⟦|⟧', '|' })
end)
-- One Ctrl+Z after a deletion that took a note's partner bracket too
-- restores the whole note, and Ctrl+Y redoes it without a half note between
local function undo_redo(before_text, after_text)
  T.press('<C-z>')
  T.eq(vim.split(before_text, '\n'), api.nvim_buf_get_lines(0, 0, -1, false), 'after Ctrl+Z')
  T.press('<C-y>')
  T.eq(vim.split(after_text, '\n'), api.nvim_buf_get_lines(0, 0, -1, false), 'after Ctrl+Y')
  T.press('<C-z>')
  T.eq(vim.split(before_text, '\n'), api.nvim_buf_get_lines(0, 0, -1, false), 'after Ctrl+Z again')
end
local function pause_set(text)
  T.set(text)
  T.wait(400)
end
T.test('typing over a selection with one note bracket removes its partner; undo/redo whole', function()
  pause_set('a[b⟦c>d⟧e')
  T.type('X')
  T.expect('aX|de')
  undo_redo('ab⟦cd⟧e', 'aXde')
  pause_set('a⟦b[c⟧d>e')
  T.type('Y')
  T.expect('abY|e')
  undo_redo('a⟦bc⟧de', 'abYe')
end)
T.test('pasting over a selection with one note bracket removes its partner', function()
  clip['+'] = { { 'P' }, 'v' }
  pause_set('a[b⟦c>d⟧e')
  T.press('<D-v>')
  T.expect('aP|de')
  undo_redo('ab⟦cd⟧e', 'aPde')
  pause_set('a⟦b[c⟧d>e')
  -- A terminal paste arrives as a paste event, which Neovim hands to vim.paste
  T.press('<Cmd>lua vim.paste({ "Q" }, -1)<CR>')
  local with_note = T.render()
  marks_eq({}, 'no broken bracket left')
  pause_set('ab[cd>e')
  T.press('<Cmd>lua vim.paste({ "Q" }, -1)<CR>')
  T.eq(T.render(), with_note, 'the same as pasting over plain text')
end)
T.test('Backspace/Delete on either bracket: one Ctrl+Z restores, Ctrl+Y redoes', function()
  for _, c in ipairs({ { 'ab⟦|note⟧cd', '<BS>', 'ab|notecd' }, { 'ab⟦note⟧|cd', '<BS>', 'abnote|cd' },
    { 'ab|⟦note⟧cd', '<Del>', 'ab|notecd' }, { 'ab⟦note|⟧cd', '<Del>', 'abnote|cd' } }) do
    pause_set(c[1])
    T.press(c[2])
    T.expect(c[3], c[2] .. ' at ' .. c[1])
    undo_redo('ab⟦note⟧cd', 'abnotecd')
  end
end)
T.test('Option+Backspace through a bracket: one Ctrl+Z restores the note', function()
  pause_set('x ⟦one two⟧|')
  T.press('<M-BS>')
  T.expect('x one |')
  undo_redo('x ⟦one two⟧', 'x one ')
end)
T.test('Cmd+Backspace through a bracket: one Ctrl+Z restores the note', function()
  pause_set('ab ⟦no|te⟧ cd')
  T.press('<D-BS>')
  T.expect('|te cd')
  undo_redo('ab ⟦note⟧ cd', 'te cd')
end)
T.test('cutting a selection with one bracket: the clipboard holds exactly the selection', function()
  pause_set('a⟦b[c⟧d>e')
  T.press('<C-x>')
  T.expect('ab|e')
  T.eq({ 'c⟧d' }, clip['+'][1], 'clipboard')
  undo_redo('a⟦bc⟧de', 'abe')
end)
T.test('multi-line notes: deleting a bracket on another line removes its partner', function()
  pause_set('a⟦one\ntwo⟧|b')
  T.press('<BS>')
  T.expect('aone\ntwo|b')
  undo_redo('a⟦one\ntwo⟧b', 'aone\ntwob')
  pause_set('a⟦one\n[two\nthr>ee⟧b')
  T.press('<BS>')
  T.expect('a⟦one\n|ee⟧b')
  pause_set('a⟦on[e\ntwo⟧>b')
  T.press('<BS>')
  T.expect('aon|b')
  undo_redo('a⟦one\ntwo⟧b', 'aonb')
end)
T.test('Claude\'s rewrite leaving a single bracket is kept as written', function()
  T.set('ab⟦no|te⟧cd')
  T.wait(500)
  vim.fn.writefile({ 'abnote⟧cd' }, path)
  link.poll()
  T.wait(100)
  T.eq({ 'abnote⟧cd' }, api.nvim_buf_get_lines(0, 0, -1, false), 'text')
  marks_eq({ 'DraftBesideNoteBroken 1:6-1:9' }, 'red bracket')
  T.wait(500)
  T.eq({ 'abnote⟧cd' }, vim.fn.readfile(path), 'file')
end)
T.test('undo back to a single typed bracket keeps it', function()
  pause_set('a⟦b|')
  T.type('⟧')
  T.wait(400)
  T.expect('a⟦b⟧|')
  T.press('<C-z>')
  T.eq({ 'a⟦b' }, api.nvim_buf_get_lines(0, 0, -1, false), 'after Ctrl+Z')
  T.press('<C-y>')
  T.eq({ 'a⟦b⟧' }, api.nvim_buf_get_lines(0, 0, -1, false), 'after Ctrl+Y')
end)
T.test('the find box edits as plain text', function()
  T.set('ab ⟦x⟧ cd|')
  T.press('<C-f>')
  T.type('⟦y⟧')
  T.press('<Left><BS>')
  T.eq('⟦⟧', api.nvim_get_current_line(), 'find box text')
  T.press('<Esc>', 80)
  T.eq({ 'ab ⟦x⟧ cd' }, api.nvim_buf_get_lines(d.buf, 0, -1, false), 'draft')
end)
T.test('Option+←/→ treat brackets as word ends', function()
  steps('one |ab⟦note⟧cd two', '<M-f>', { 'one ab|⟦note⟧cd two', 'one ab⟦note|⟧cd two', 'one ab⟦note⟧cd| two' })
  steps('one ab⟦note⟧cd| two', '<M-b>', { 'one ab⟦note⟧|cd two', 'one ab⟦|note⟧cd two', 'one |ab⟦note⟧cd two' })
  T.set('one |ab⟦note⟧cd two')
  T.press('<M-S-Right>')
  T.expect('one [ab>⟦note⟧cd two')
  T.press('<M-S-Right>')
  T.expect('one [ab⟦note>⟧cd two')
end)
T.test('selecting and deleting a whole note, or half of one', function()
  T.set('a[b⟦note⟧c>d')
  T.press('<BS>')
  T.expect('a|d')
  marks_eq({}, 'marks')
  T.set('ab⟦no[te⟧c>d')
  T.press('<BS>')
  T.expect('abno|d')
  marks_eq({}, 'no broken bracket left')
end)
T.test('Ctrl+Enter asks about a selection with a note in it', function()
  T.set('x [⟦ab⟧> y')
  T.press('<C-CR>')
  T.eq('Claude · 1:3-6', boxes()[1].title, 'title')
  T.type('q')
  T.press('<CR>', 80)
  T.eq({ '[draft] ask "' .. NAME .. '" line 1:3-6 («⟦ab⟧»): q' }, sent, 'messages')
  T.set('x ⟦a[b> c⟧')
  T.press('<C-CR>')
  T.type('q')
  T.press('<CR>', 80)
  T.eq('[draft] ask "' .. NAME .. '" line 1:5 («b»): q', sent[2], 'inside a note')
end)
T.test('Ctrl+S inside a note saves as usual', function()
  T.set('ab⟦no|te⟧')
  T.press('<C-s>')
  T.eq({ '[draft] saved "' .. NAME .. '"' }, sent, 'messages')
  T.expect('ab⟦no|te⟧')
end)
T.test('a reply box closes on Ctrl+Shift+Enter, which inserts the note', function()
  write_reply({ 'Reply' })
  T.set('ab|')
  T.press('<C-r>')
  T.eq(1, #boxes(), 'boxes')
  T.press('<C-S-CR>')
  T.eq({}, boxes(), 'boxes')
  T.expect('ab⟦|⟧')
  write_reply({ 'Reply' })
  T.press('<C-r>')
  T.type('x')
  T.eq({}, boxes(), 'boxes after typing')
  T.expect('ab⟦x|⟧')
end)
T.test('in the ask box: Ctrl+Shift+Enter does nothing, brackets are plain text', function()
  T.set('ab|')
  T.press('<C-CR>')
  T.type('a')
  T.press('<C-S-CR>')
  T.expect('a|')
  T.type('⟦x⟧')
  T.expect('a⟦x⟧|')
  T.press('<Left>')
  T.expect('a⟦x|⟧')
  T.press('<BS><Del>')
  T.expect('a⟦|')
  T.eq({}, note_marks(api.nvim_get_current_buf()), 'no note marks in the box')
  T.press('<S-Left><C-S-CR>')
  T.expect('a<⟦]')
  T.eq(1, #boxes(), 'boxes')
  T.eq({}, sent, 'messages')
end)

-- ── look ───────────────────────────────────────────────────────────────────
T.test('draft syntax uses the DraftBeside highlight groups', function()
  T.set('see https://x.io @anton *bold* :wave:|')
  local function group(col)
    return vim.fn.synIDattr(vim.fn.synID(1, col, 1), 'name')
  end
  T.eq('DraftBesideUrl', group(6), 'url')
  T.eq('DraftBesideMention', group(18), 'mention')
  T.eq('DraftBesideSlackBold', group(25), 'bold')
  T.eq('DraftBesideSlackEmoji', group(32), 'emoji')
  for _, name in ipairs({ 'DraftBesideBox', 'DraftBesideBoxText', 'DraftBesideHead', 'DraftBesideStatusText' }) do
    T.eq(1, vim.fn.hlexists(name), name)
  end
end)
T.test('header and status line', function()
  T.set('héllo|')
  local look = require('draft_beside.look')
  local header, status = look.header(), look.status()
  T.eq(true, header:find('SLACK', 1, true) ~= nil and header:find('@test', 1, true) ~= nil
    and header:find('spec', 1, true) ~= nil, 'header ' .. header)
  T.eq(true, status:find(' 5 chars ', 1, true) ~= nil and status:find('Ctrl+Shift+? Show keybinds', 1, true) ~= nil, 'status ' .. status)
end)
T.test('on a narrow window the status line keeps the keybinds hint over the count', function()
  T.set('héllo|')
  local look = require('draft_beside.look')
  local width = api.nvim_win_get_width(0)
  local function at(w)
    api.nvim_win_set_width(0, w)
    vim.g.statusline_winid = api.nvim_get_current_win()
    local s = look.status()
    vim.g.statusline_winid = nil
    return s:match('Ctrl%+Shift%+%? [%a ]*keybinds') or false, s:find('5 chars', 1, true) ~= nil
  end
  vim.cmd('vsplit')
  local ok, err = pcall(function()
    T.eq({ 'Ctrl+Shift+? Show keybinds', true }, { at(60) }, 'both')
    T.eq({ 'Ctrl+Shift+? Show keybinds', false }, { at(36) }, 'hint only')
    T.eq({ 'Ctrl+Shift+? keybinds', false }, { at(28) }, 'the short hint')
    T.eq({ false, true }, { at(20) }, 'too narrow for any hint: the count alone')
  end)
  vim.cmd('close')
  api.nvim_win_set_width(0, width)
  assert(ok, err)
end)

-- The keybinds popup's window, if open
local function help_win()
  for _, w in ipairs(api.nvim_list_wins()) do
    local c = api.nvim_win_get_config(w)
    if c.relative ~= '' and c.title and c.title[1] and c.title[1][1] == ' Keybinds ' then
      return w
    end
  end
end

T.test('Ctrl+Shift+? shows the keybinds in a popup framed in the destination colour', function()
  T.set('ab|')
  T.press('<C-S-/>')
  local w = help_win()
  T.eq(true, w ~= nil, 'open')
  local text = table.concat(api.nvim_buf_get_lines(api.nvim_win_get_buf(w), 0, -1, false), '\n')
  for _, k in ipairs({ 'Ctrl+Enter', 'Ctrl+Shift+Enter', 'Ctrl+R', 'Ctrl+S', 'Ctrl+T', 'Ctrl+Shift+?' }) do
    T.eq(true, text:find(k, 1, true) ~= nil, k)
  end
  T.eq(true, text:find('ask Claude about the selection', 1, true) ~= nil, "the agent's name")
  T.eq(0xc49bd6, api.nvim_get_hl(0, { name = 'DraftBesideHelpBorder' }).fg, "Slack's colour")
  T.eq(true, vim.wo[w].winhighlight:find('FloatBorder:DraftBesideHelpBorder', 1, true) ~= nil, 'border')
  T.press('<C-S-/>')
  T.eq(nil, help_win(), 'Ctrl+Shift+? again closes it')
  T.expect('ab|')
end)
T.test('the keybinds popup closes on the next key, which does its usual job', function()
  T.set('ab|')
  T.press('<C-S-/>')
  T.type('c')
  T.wait()
  T.eq(nil, help_win(), 'closed')
  T.expect('abc|')
end)
T.test('the keybinds popup is a table whose descriptions wrap, laid out again on resize', function()
  local help = require('draft_beside.help')
  -- Narrower than the longest row: a long description wraps in its own
  -- column, pushing the next key down
  local lines = help.layout(60)
  local keyw = #'Ctrl+Z / Ctrl+Shift+Z' + 3
  local head = ' Ctrl+Enter' .. string.rep(' ', keyw - #'Ctrl+Enter')
  T.eq(head, lines[1]:sub(1, #head), 'key column')
  T.eq(string.rep(' ', keyw + 1), lines[2]:sub(1, keyw + 1), 'continuation under the descriptions')
  local parts, next_key = { vim.trim(lines[1]:sub(#head + 1)) }, 2
  while lines[next_key]:sub(1, 2) == '  ' do
    parts[#parts + 1] = vim.trim(lines[next_key])
    next_key = next_key + 1
  end
  T.eq('ask Claude about the selection, or a note on the draft', table.concat(parts, ' '), 'the description, wrapped')
  T.eq(' Ctrl+Shift+Enter', lines[next_key]:sub(1, 17), 'next key after the wrapped rows')
  -- Too narrow for two columns: descriptions under their keys
  local narrow = help.layout(30)
  T.eq({ ' Ctrl+Enter', '   ask Claude about the' }, { narrow[1], narrow[2] }, 'stacked')
  for _, set in ipairs({ { lines, 60 }, { narrow, 30 } }) do
    for _, l in ipairs(set[1]) do
      T.eq(true, vim.fn.strdisplaywidth(l) <= set[2] - 4, 'fits in ' .. set[2] .. ': ' .. l)
    end
  end
  -- Wide: one row per key
  T.eq(#help.entries(), #(help.layout(200)), 'one row each')
  -- The open box follows the editor's size and stays centred
  local columns = vim.o.columns
  T.set('ab|')
  T.press('<C-S-/>')
  local function box()
    local c = api.nvim_win_get_config(help_win())
    return c.width, c.col, api.nvim_buf_line_count(api.nvim_win_get_buf(help_win()))
  end
  local wide_w, wide_col, wide_rows = box()
  for _, narrow_cols in ipairs({ 60, 30 }) do
    vim.o.columns = narrow_cols
    vim.cmd.doautocmd('VimResized')
    local w, col, rows = box()
    T.eq(true, w <= narrow_cols - 4 and rows > wide_rows, 'narrower and taller at ' .. narrow_cols)
    T.eq(math.floor((narrow_cols - w) / 2) - 1, col, 'centred at ' .. narrow_cols)
  end
  vim.o.columns = columns
  vim.cmd.doautocmd('VimResized')
  T.eq({ wide_w, wide_col, wide_rows }, { box() }, 'back as before')
  T.press('<C-S-/>')
end)
T.test('text destination: header label, target and gist', function()
  local d = require('draft_beside.draft')
  local look = require('draft_beside.look')
  -- The draft's path stands in for another file name; renaming the buffer
  -- itself would leave Neovim refusing a plain :write afterwards
  local real = d.path
  d.path = function()
    return vim.fn.fnamemodify(real(), ':h') .. '/text github#42 (spec note).md'
  end
  local ok, header = pcall(look.header)
  d.path = real
  assert(ok, header)
  T.eq(true, header:find('TEXT', 1, true) ~= nil and header:find('github#42', 1, true) ~= nil
    and header:find('spec note', 1, true) ~= nil, 'header ' .. header)
  T.eq({ 'TEXT', '#b0b4bc' }, d.dests.text, 'text destination')
end)
T.test('Claude boxes use the box colours', function()
  write_reply({ 'Reply' })
  T.set('ab|')
  T.press('<C-r>')
  local b = boxes()[1]
  T.eq('NormalFloat:DraftBesideBoxText,FloatBorder:DraftBesideBox,FloatTitle:DraftBesideBox',
    vim.wo[b.win].winhighlight, 'winhighlight')
end)

T.test('ask box: one column of padding each side, height includes the cursor slot', function()
  T.set('ab|')
  T.press('<C-CR>')
  local b = boxes()[1]
  local frame = api.nvim_win_get_config(b.frame)
  local input = api.nvim_win_get_config(b.win)
  T.eq({ 'win', b.frame, 1 }, { input.relative, input.win, input.col }, 'input sits inside the box, one column in')
  -- The box grows with the text up to its maximum width, then wraps; at the
  -- maximum the input holds "› " + text + one cell for the cursor
  local inner = require('draft_beside.box').max_width() - 2
  for _, case in ipairs({ { inner - 3, 1 }, { inner - 2, 2 }, { inner + 10, 2 } }) do
    local n, h = case[1], case[2]
    -- Replace the text the way typing does, so the cursor's slot at the end
    -- of the line stays there
    local buf = api.nvim_win_get_buf(b.win)
    api.nvim_buf_set_text(buf, 0, 0, 0, #api.nvim_buf_get_lines(buf, 0, 1, false)[1], { '' })
    api.nvim_buf_set_text(buf, 0, 0, 0, 0, { string.rep('x', n) })
    api.nvim_win_set_cursor(b.win, { 1, n })
    vim.api.nvim_exec_autocmds('TextChangedI', { buffer = api.nvim_win_get_buf(b.win) })
    T.wait(60)
    input = api.nvim_win_get_config(b.win)
    frame = api.nvim_win_get_config(b.frame)
    T.eq(h, input.height, n .. ' characters: height')
    T.eq(frame.width - 2, input.width, n .. ' characters: padding')
    local view = api.nvim_win_call(b.win, vim.fn.winsaveview)
    T.eq({ 1, 0 }, { view.topline, view.skipcol or 0 }, n .. ' characters: nothing scrolled out of view')
  end
end)
T.test('Ctrl+S / Cmd+S save without printing the file report', function()
  T.set('saved text|')
  vim.cmd('messages clear')
  T.press('<D-s>')
  local msgs = vim.fn.execute('messages')
  T.eq(nil, msgs:find('%d+L, %d+B'), 'no file report: ' .. msgs)
  T.eq({ 'saved text' }, vim.fn.readfile(path), 'file written')
end)
T.test('header logo: a file in the data folder\'s icons/ takes the place of the generic icon', function()
  local d = require('draft_beside.draft')
  local look = require('draft_beside.look')
  local kitty = require('draft_beside.kitty')
  local root, data = vim.fn.tempname(), vim.fn.tempname()
  vim.fn.mkdir(root .. '/assets/logos', 'p')
  vim.fn.mkdir(data .. '/icons', 'p')
  vim.fn.writefile({ 'icon' }, root .. '/assets/logos/slack.png')
  local real_root, real_data, real_send, sent_file = d.root, d.data, kitty.send_image, nil
  kitty.send_image = function(file)
    sent_file = file
    return false
  end
  d.root, d.data = root, data
  local ok, err = pcall(function()
    look.send_logo()
    T.eq(root .. '/assets/logos/slack.png', sent_file, 'generic icon')
    vim.fn.writefile({ 'logo' }, data .. '/icons/slack.png')
    look.send_logo()
    T.eq(data .. '/icons/slack.png', sent_file, 'own icon')
  end)
  d.root, d.data, kitty.send_image = real_root, real_data, real_send
  vim.fn.delete(root, 'rf')
  vim.fn.delete(data, 'rf')
  assert(ok, err)
end)
T.test('github, commit, prompt and notion destinations: label, icon, Markdown', function()
  local d = require('draft_beside.draft')
  local root = d.root
  for dest, md in pairs({ github = true, commit = false, prompt = true, notion = true }) do
    T.eq(dest:upper(), d.dests[dest][1], dest .. ' label')
    T.eq(md, d.markdown(dest), dest .. ' Markdown')
  end
  for _, f in ipairs({ 'github', 'commit', 'prompt', 'notion' }) do
    T.eq(1, vim.fn.filereadable(root .. '/assets/logos/' .. f .. '.png'), f .. '.png')
  end
end)

-- ── rich mode (vendored render-markdown.nvim) ──────────────────────────────
local rm_ns = api.nvim_create_namespace('render-markdown.nvim')
local mrkdwn_ns = api.nvim_create_namespace('draft_beside_mrkdwn')

-- Runs fn with the real toggle on this draft: a Slack draft, or one taken as
-- `as` ('markdown', 'email'). Afterwards rich mode is off and the draft's
-- look restored.
local function with_rich(as, fn)
  local real_markdown, real_dest = d.markdown, d.dest
  if as == 'markdown' then
    d.markdown = function()
      return true
    end
  elseif as then
    d.dest = function()
      return as
    end
  end
  local ok, err = pcall(fn)
  if rich.on then
    rich.set(false)
  end
  d.markdown, d.dest = real_markdown, real_dest
  require('draft_beside.look').setup(d.buf)
  assert(ok, err)
end

local function rendered_marks()
  T.wait(50)
  return #api.nvim_buf_get_extmarks(d.buf, rm_ns, 0, -1, {})
end

T.test('Rich mode: Markdown and Slack drafts open in it, others in text mode', function()
  for as, want in pairs({ markdown = true, slack = true, email = false }) do
    with_rich(as ~= 'slack' and as or nil, function()
      rich.start()
      T.eq(want, rich.on, as)
    end)
  end
end)

T.test('Rich mode: Ctrl+T switches to it in place and back to text mode', function()
  with_rich('markdown', function()
    T.set('# Title\n\nSome `code` and **bold** text.\n\n- one\n- two|')
    real_toggle()
    T.eq(true, rich.on, 'on')
    T.eq(true, rendered_marks() > 0, 'rendered')
    T.eq(true, vim.treesitter.highlighter.active[d.buf] ~= nil, 'treesitter highlighting while rendered')
    T.eq(true, require('draft_beside.look').header():find('markdown', 1, true) ~= nil, 'header says markdown')
    T.expect('# Title\n\nSome `code` and **bold** text.\n\n- one\n- two|', 'text and cursor')
    real_toggle()
    T.eq(false, rich.on, 'off')
    T.eq(nil, require('draft_beside.look').header():find('markdown', 1, true), 'no format in the header')
    T.eq(0, rendered_marks(), 'raw again')
    T.eq(true, vim.treesitter.highlighter.active[d.buf] == nil, 'regex syntax again')
    T.eq('markdown', vim.bo[d.buf].syntax, 'syntax')
  end)
end)

T.test('Rich mode: Slack drafts render like Markdown, with *text* bold and _text_ italic', function()
  local function captures(col)
    vim.treesitter.get_parser(d.buf):parse(true)
    return vim.tbl_map(function(c)
      return c.capture
    end, vim.treesitter.get_captures_at_pos(d.buf, 0, col))
  end
  with_rich(nil, function()
    T.set('a *bold* and _it_ and `code`\nx|')
    real_toggle()
    T.eq(true, rendered_marks() > 0, 'rendered')
    T.eq(mrkdwn_ns, api.nvim_get_hl_ns({ winid = draft_win }), "the Slack window's highlights")
    T.eq(true, require('draft_beside.look').header():find('mrkdwn', 1, true) ~= nil, 'header says mrkdwn')
    T.eq(true, vim.tbl_contains(captures(3), 'mrkdwn.bold'), '*bold* captured as bold')
    T.eq(true, vim.tbl_contains(captures(14), 'mrkdwn.italic'), '_it_ captured as italic')
    T.eq(true, api.nvim_get_hl(mrkdwn_ns, { name = '@mrkdwn.bold' }).bold, 'bold look')
    T.eq(true, api.nvim_get_hl(mrkdwn_ns, { name = '@mrkdwn.italic' }).italic, 'italic look')
    T.eq(nil, api.nvim_get_hl(mrkdwn_ns, { name = '@markup.italic' }).italic, "Markdown's italic off")
    real_toggle()
    T.eq(0, api.nvim_get_hl_ns({ winid = draft_win }), 'global highlights again')
  end)
end)

T.test('Rich mode: a ~ meaning "about" is no strikethrough; ~text~ still is', function()
  -- The captures at a column of the line: struck and/or concealed
  local function at(line, col)
    T.set(line .. '\nx|')
    vim.treesitter.get_parser(d.buf):parse(true)
    local got = {}
    for _, c in ipairs(vim.treesitter.get_captures_at_pos(d.buf, 0, col)) do
      got[c.capture] = true
    end
    return got['markup.strikethrough'] == true, got['conceal'] == true
  end
  local function check(kind, cases)
    for _, c in ipairs(cases) do
      local line, col, want = c[1], c[2], c[3]
      local struck, concealed = at(line, col)
      T.eq(want, struck, kind .. ' struck at ' .. col .. ': ' .. line)
      if line:sub(col + 1, col + 1) == '~' then
        T.eq(want, concealed, kind .. ' ~ concealed at ' .. col .. ': ' .. line)
      end
    end
  end
  local both = {
    { 'between ~3 and ~4 hours, ~5 total', 15, false },
    { 'between ~3 and ~4 hours, ~5 total', 20, false },
    { 'between ~3 and ~4 hours, ~5 total', 25, false },
    { 'real ~gone~ here', 5, true },
    { 'real ~gone~ here', 7, true },
    { 'real ~gone~ here', 10, true },
  }
  with_rich(nil, function()
    real_toggle()
    check('slack', both)
    check('slack', { { 'a~b~c', 1, false }, { 'a~b~c', 2, false } })
  end)
  with_rich('markdown', function()
    real_toggle()
    check('markdown', both)
  end)
end)

T.test('Text mode: Slack strikethrough only around words, not a ~ meaning "about"', function()
  local function group(line, col)
    T.set(line .. '|')
    return vim.fn.synIDattr(vim.fn.synID(1, col, 1), 'name')
  end
  T.eq('DraftBesideSlackStrike', group('real ~gone~ here', 8), 'struck')
  T.eq('', group('between ~3 and ~4 hours, ~5 total', 20), 'about')
  T.eq('', group('a~b~c', 3), 'inside a word')
  T.eq('', group('~10min/~20min', 4), 'closing ~ before a digit')
end)

T.test('Rich mode: nested lists as in Slack: labels by depth across kinds, text at a column per depth', function()
  local lines = {
    '- one', '  1. two', '  2. two', '     - three', '       1. four', '', '3. three', '4. four', '   1. a', '      1. i', '      2. ii', '', 'x',
  }
  with_rich('markdown', function()
    api.nvim_buf_set_lines(d.buf, 0, -1, false, lines)
    api.nvim_win_set_cursor(draft_win, { #lines, 0 })
    real_toggle()
    T.wait(50)
    local labels = {}
    for _, m in ipairs(api.nvim_buf_get_extmarks(d.buf, rm_ns, 0, -1, { details = true })) do
      local text = m[4].virt_text and m[4].virt_text[1][1]
      if text and text:match('%S') then
        labels[#labels + 1] = (m[2] + 1) .. ':' .. vim.trim(text)
      end
    end
    T.eq({ '1:●', '2:a.', '3:b.', '4:■', '5:1.', '7:3.', '8:4.', '9:a.', '10:i.', '11:ii.' }, labels, 'labels')
    -- Where each item's text starts on screen, read from the screen cells
    -- (screenpos() doesn't count the markers a wider label hides)
    vim.cmd('redraw')
    local info = vim.fn.getwininfo(draft_win)[1]
    local columns = {}
    for row, line in ipairs(lines) do
      local text = line:match('^%s*[-*+]%s+(.*)') or line:match('^%s*%d+[.)]%s+(.*)')
      if text then
        local screen_row = vim.fn.screenpos(draft_win, row, 1).row
        local cells = {}
        for col = info.wincol + info.textoff, info.wincol + info.width - 1 do
          cells[#cells + 1] = vim.fn.screenstring(screen_row, col)
        end
        local shown = table.concat(cells):gsub('%s+$', '')
        columns[#columns + 1] = vim.fn.strchars(shown) - vim.fn.strchars(text)
      end
    end
    T.eq({ 3, 7, 7, 11, 15, 3, 3, 7, 11, 11 }, columns, 'text columns')
  end)
end)

-- The draft window's screen rows from line 1's first on, trailing blanks cut
local function window_rows(count)
  vim.cmd('redraw')
  local info = vim.fn.getwininfo(draft_win)[1]
  local first = vim.fn.screenpos(draft_win, 1, 1).row
  local rows = {}
  for row = first, first + count - 1 do
    local cells = {}
    for col = info.wincol + info.textoff, info.wincol + info.width - 1 do
      cells[#cells + 1] = vim.fn.screenstring(row, col)
    end
    rows[#rows + 1] = (table.concat(cells):gsub('%s+$', ''))
  end
  return rows
end

T.test('Rich mode: quotes keep their bar on wrapped rows; Slack folds nested ones into one', function()
  -- A quote line wrapping onto a second row, whatever the window's width
  local info = vim.fn.getwininfo(draft_win)[1]
  local words = {}
  while #table.concat(words, ' ') < info.width - info.textoff do
    words[#words + 1] = 'wrap'
  end
  local lines = { '> ' .. table.concat(words, ' ') .. ' end', '>> two', '> > three', '', 'x' }
  local function shown(as)
    local rows
    with_rich(as, function()
      api.nvim_buf_set_lines(d.buf, 0, -1, false, lines)
      api.nvim_win_set_cursor(draft_win, { #lines, 0 })
      real_toggle()
      T.wait(50)
      rows = window_rows(4)
    end)
    return rows
  end
  local slack = shown(nil)
  T.eq('▎ wrap', slack[1]:sub(1, #'▎ wrap'), 'slack: first row')
  T.eq('▎ wrap', slack[2]:sub(1, #'▎ wrap'), 'slack: wrapped row')
  T.eq('end', slack[2]:match('%S+$'), 'slack: the quote line ends on the wrapped row')
  T.eq({ '▎ two', '▎ three' }, { slack[3], slack[4] }, 'slack: nested quotes')
  local markdown = shown('markdown')
  T.eq('▎ wrap', markdown[2]:sub(1, #'▎ wrap'), 'markdown: wrapped row')
  T.eq({ '▎▎ two', '▎ ▎ three' }, { markdown[3], markdown[4] }, 'markdown: nested quotes')
end)

T.test('Rich mode: links show in full, URL and brackets, after their icon', function()
  local rows
  with_rich('markdown', function()
    api.nvim_buf_set_lines(d.buf, 0, -1, false,
      { 'See [the doc](https://x.io/a) and <https://y.io/b>', '![pic](https://z.io/c.png)', 'x' })
    api.nvim_win_set_cursor(draft_win, { 3, 0 })
    real_toggle()
    T.wait(50)
    rows = window_rows(2)
  end)
  T.eq(true, rows[1]:find('[the doc](https://x.io/a)', 1, true) ~= nil, 'the link in full: ' .. rows[1])
  T.eq(true, rows[1]:find('<https://y.io/b>', 1, true) ~= nil, 'the autolink with its brackets')
  T.eq(true, rows[2]:find('![pic](https://z.io/c.png)', 1, true) ~= nil, 'the image in full: ' .. rows[2])
  T.eq(true, rows[1]:find('See %S+ %[the doc%]') ~= nil, 'an icon before the link')
end)

T.test('Rich mode: a click on a wide table row puts the cursor on the text it hit, the view kept', function()
  local words = {}
  for i = 1, 30 do
    words[#words + 1] = 'm' .. i
  end
  local row = '| Internal route | ' .. table.concat(words, ' ') .. ' |'
  local lines = { 'top', '', '| Term | Meaning |', '| -- | -- |', '| Gateway | short |', row }
  -- rows enough that the line the table's rows sit above is off screen
  for i = 1, 10 do
    lines[#lines + 1] = '| Filler ' .. i .. ' | ' .. table.concat(words, ' ') .. ' |'
  end
  vim.list_extend(lines, { '', 'x' })
  local got, top = {}, {}
  with_rich('markdown', function()
    api.nvim_buf_set_lines(d.buf, 0, -1, false, lines)
    api.nvim_win_set_cursor(draft_win, { #lines, 0 })
    api.nvim_win_set_cursor(draft_win, { 1, 0 })
    real_toggle()
    T.wait(50)
    local all = window_rows(20)
    local info = vim.fn.getwininfo(draft_win)[1]
    local first = vim.fn.screenpos(draft_win, 1, 1).row
    -- the row's first line, on "route"; its second line, on its first word
    local targets = {}
    for r, text in ipairs(all) do
      if text:find('Internal route', 1, true) then
        targets[#targets + 1] = { r, 'route' }
        targets[#targets + 1] = { r + 1, all[r + 1]:match('m%d+') }
        break
      end
    end
    for _, t in ipairs(targets) do
      api.nvim_win_set_cursor(draft_win, { 1, 0 })
      T.wait(50)
      local text = window_rows(t[1])[t[1]]
      local at = text:find(t[2], 1, true)
      local col = info.wincol - 1 + info.textoff + vim.fn.strdisplaywidth(text:sub(1, at - 1))
      local w0 = vim.fn.line('w0', draft_win)
      api.nvim_input_mouse('left', 'press', '', 0, first - 1 + t[1] - 1, col)
      T.wait()
      api.nvim_input_mouse('left', 'release', '', 0, first - 1 + t[1] - 1, col)
      T.wait(80)
      got[#got + 1] = api.nvim_win_get_cursor(draft_win)
      top[#top + 1] = vim.fn.line('w0', draft_win) == w0
    end
    T.eq({ 6, (row:find('route', 1, true)) - 1 }, got[1], 'the first line: its word')
    T.eq(true, got[2] ~= nil, 'a second line')
  end)
  T.eq(6, got[2][1], 'the second line: its row')
  T.eq(' m', row:sub(got[2][2], got[2][2] + 1), 'the second line: its word')
  T.eq({ true, true }, top, 'the view stays')
end)

T.test('Rich mode: the wheel scrolls up past redrawn rows to the top', function()
  local info = vim.fn.getwininfo(draft_win)[1]
  local width = info.width - info.textoff
  local url = 'https://example.com/' .. ('x'):rep(width)
  local lines = { 'top' }
  for i = 1, 6 do
    lines[#lines + 1] = 'Line ' .. i .. ' with [a link](' .. url .. ') and words enough to wrap onto a second row of the window'
  end
  lines[#lines + 1] = ''
  lines[#lines + 1] = '| Term | Meaning |'
  lines[#lines + 1] = '| -- | -- |'
  for i = 1, 3 do
    lines[#lines + 1] = '| Row ' .. i .. ' | ' .. ('meaning '):rep(math.ceil(width / 6)) .. '|'
  end
  for i = 1, 40 do
    lines[#lines + 1] = 'after ' .. i
  end
  local tops = {}
  with_rich('markdown', function()
    api.nvim_buf_set_lines(d.buf, 0, -1, false, lines)
    api.nvim_win_set_cursor(draft_win, { #lines, 0 })
    real_toggle()
    T.wait(50)
    for _ = 1, 40 do
      api.nvim_input_mouse('wheel', 'up', '', 0, info.winrow + 2, 10)
      T.wait(30)
      tops[#tops + 1] = vim.fn.line('w0', draft_win)
    end
  end)
  local back = nil
  for i = 2, #tops do
    if tops[i] > tops[i - 1] then
      back = back or ('step ' .. i .. ': ' .. tops[i - 1] .. ' -> ' .. tops[i])
    end
  end
  T.eq(nil, back, 'never scrolls back down')
  T.eq(1, tops[#tops], 'reaches the top')
end)

T.test('Rich mode: URLs, mentions, channels and emoji names keep their colours, outside code', function()
  with_rich(nil, function()
    T.set('see https://x.io/a, @anton in #general :wave: `@not` mail@x.io\nx|')
    real_toggle()
    local line = api.nvim_buf_get_lines(d.buf, 0, 1, false)[1]
    local found = vim.tbl_map(function(t)
      return line:sub(t[1] + 1, t[2]) .. ' ' .. t[3]
    end, rich.tokens(d.buf, 0, line, true))
    T.eq({
      'https://x.io/a DraftBesideUrl',
      '@anton DraftBesideMention',
      '#general DraftBesideMention',
      ':wave: DraftBesideSlackEmoji',
    }, found, 'tokens')
    T.eq('#1d9bd1', ('#%06x'):format(api.nvim_get_hl(mrkdwn_ns, { name = 'DraftBesideMention' }).fg), "Slack's blue")
  end)
end)

T.test('Rich mode: a table row too wide for the window keeps its ⟦note⟧ with mascot, and its mention', function()
  -- The text of the redrawn cells' chunks carrying a highlight group
  local function chunks_with(group)
    local found = {}
    for _, m in ipairs(api.nvim_buf_get_extmarks(d.buf, rm_ns, 0, -1, { details = true })) do
      for _, line in ipairs(m[4].virt_lines or {}) do
        for _, chunk in ipairs(line) do
          if vim.tbl_contains(type(chunk[2]) == 'table' and chunk[2] or { chunk[2] }, group) then
            found[#found + 1] = vim.trim(chunk[1])
          end
        end
      end
    end
    return found
  end
  with_rich('markdown', function()
    -- Set directly: T.set reads | as the cursor
    api.nvim_buf_set_lines(d.buf, 0, -1, false,
      { '| Key | Does |', '|---|---|', '| a | ' .. string.rep('word ', 30) .. '⟦a note⟧ @anton end |', '', 'x' })
    api.nvim_win_set_cursor(draft_win, { 5, 0 })
    real_toggle()
    T.wait(50)
    T.eq({ '✻', 'a note' }, chunks_with('DraftBesideNote'), 'mascot and note text in the redrawn cell')
    T.eq({ '⟦', '⟧' }, chunks_with('DraftBesideNoteBracket'), 'brackets in the redrawn cell')
    T.eq({ '@anton' }, chunks_with('DraftBesideMention'), 'mention in the redrawn cell')
  end)
end)

-- ── the agent: Claude, Codex and others ────────────────────────────────────
local agent = require('draft_beside.agent')

-- Runs fn beside another agent, then goes back to Claude
local function beside(kind, fn)
  agent.set(kind)
  local ok, err = pcall(fn)
  agent.set('claude')
  assert(ok, err)
end

local function fg(group)
  return api.nvim_get_hl(0, { name = group, link = false }).fg
end

T.test('Claude is the agent open-draft.sh named: its name, colours and ✻', function()
  T.eq({ 'claude', 'Claude', '✻' }, { agent.kind, agent.name, agent.glyph }, 'profile')
  T.eq({ 0xd77757, 0xeb9f7f }, { fg('DraftBesideBox'), fg('DraftBesideBoxText') }, 'box colours')
end)
T.test('Codex: its name in the boxes, notices and keys popup, its colours in boxes and notes', function()
  beside('codex', function()
    T.set('ab⟦note⟧cd|')
    T.eq({ 0x7f8cff, 0xb8c1ff }, { fg('DraftBesideBox'), fg('DraftBesideBoxText') }, 'box colours')
    T.eq(0x7f8cff, fg('DraftBesideNoteBracket'), 'note brackets')
    T.eq(0xb8c1ff, fg('DraftBesideNote'), 'note text')
    T.eq('ab• ⟦note⟧cd', screen_row(12), 'note marker: its glyph without mascot images')
    T.press('<C-r>')
    T.eq({ 'No reply from Codex yet' }, box_texts(), 'notice')
    T.press('<Right>')
    T.set('a[bc>d')
    T.press('<C-CR>')
    T.eq('Codex · 1:2-3', boxes()[1].title, 'ask box title')
    T.press('<Esc>', 80)
    T.eq('ask Codex about the selection, or a note on the draft', require('draft_beside.help').entries()[1][2],
      'keys popup')
  end)
  T.set('ab⟦note⟧cd|')
  T.eq('ab✻ ⟦note⟧cd', screen_row(12), 'back beside Claude')
end)
T.test('an agent without a profile: its kind as the name, the default colours', function()
  beside('gemini', function()
    write_reply({ 'Reply' })
    T.set('ab|')
    T.press('<C-r>')
    T.eq('Gemini', boxes()[1].title, 'title')
    T.eq({ 0x9aa3b5, 0xc8ccd4 }, { fg('DraftBesideBox'), fg('DraftBesideBoxText') }, 'box colours')
  end)
end)
T.test('agent.set ignores what isn\'t a kind', function()
  T.eq(false, agent.set(''), 'empty')
  T.eq(false, agent.set('Codex!'), 'not a kind')
  T.eq(false, agent.set('claude'), 'the same agent')
  T.eq('claude', agent.kind, 'kind')
end)
-- Writes a sheets.json for each kind into a new data folder: idle a still,
-- working three frames
local function mascot_data(kinds, working_frames)
  local data = vim.fn.tempname()
  for _, kind in ipairs(kinds) do
    vim.fn.mkdir(data .. '/mascot/' .. kind, 'p')
    vim.fn.writefile({ vim.json.encode({
      working = { sheet = 'sheets/working.png', frames = working_frames or 3, delays = { 40, 40, 40 }, cols = 3 },
      idle = { sheet = 'sheets/idle.png', frames = 1, delays = { 250 }, cols = 3 },
    }) }, data .. '/mascot/' .. kind .. '/sheets.json')
  end
  return data
end

-- Runs fn with mascots loaded from data, kitty.send_image recording
-- { file under data, id, cols, rows }
local function with_mascot(data, fn)
  local kitty = require('draft_beside.kitty')
  local real_data, real_send = d.data, kitty.send_image
  local images = {}
  kitty.send_image = function(file, id, cols, rows)
    images[#images + 1] = { file:sub(#data + 2), id, cols, rows }
    return true
  end
  d.data = data
  local ok, err = pcall(fn, images)
  d.data, kitty.send_image = real_data, real_send
  vim.fn.delete(data, 'rf')
  box.mascot_load()
  notes.render(d.buf, true)
  assert(ok, err)
end

T.test('kitty cells pick an image row by its diacritic', function()
  local kitty = require('draft_beside.kitty')
  local PH = '\u{10EEEE}'
  T.eq(PH .. '\u{0305}\u{0305}' .. PH .. PH, kitty.cells(3), 'row 0')
  T.eq(PH .. '\u{030E}\u{0305}' .. PH .. PH, kitty.cells(3, 2), 'row 2')
  T.eq(PH .. '\u{0658}\u{0305}' .. PH, kitty.cells(2, kitty.MAX_ROWS - 1), 'the last row')
  local build = table.concat(vim.fn.readfile(d.root .. '/scripts/build-mascot.py'), '\n')
  T.eq(tostring(kitty.MAX_ROWS), build:match('\nMAX_FRAMES = (%d+)'), 'build-mascot.py keeps no more frames')
end)
T.test('each agent its own mascot: its sprite sheets from mascot/<kind>/, with its own image ids', function()
  local kitty = require('draft_beside.kitty')
  with_mascot(mascot_data({ 'claude', 'codex' }), function(images)
    box.mascot_load()
    T.eq({ id = 0x4d0200, cols = 3 }, box.mascot_still('idle'), 'Claude\'s idle frame')
    for k in pairs(images) do
      images[k] = nil
    end
    beside('codex', function()
      T.eq({ { 'mascot/codex/sheets/idle.png', 5047296, 3, 1 }, { 'mascot/codex/sheets/working.png', 5047297, 3, 3 } },
        images, 'one image per state, a row per frame')
      T.eq({ id = 5047296, cols = 3 }, box.mascot_still('idle'), 'Codex\'s idle frame')
      T.set('⟦n⟧|')
      T.eq({ { kitty.cells(3), 'DraftBesideNoteMascot4d0400' }, { ' ', 'DraftBesideNote' } }, notes.marker(),
        'note marker')
    end)
    beside('gemini', function()
      T.eq(nil, box.mascot_still('idle'), 'no mascot for an agent without one')
    end)
    T.eq({ id = 0x4d0200, cols = 3 }, box.mascot_still('idle'), 'Claude\'s again')
  end)
end)
T.test('the mascot animates by stepping through its sheet\'s rows, one image throughout', function()
  local kitty = require('draft_beside.kitty')
  with_mascot(mascot_data({ 'claude' }), function()
    box.mascot_load()
    local b = box.open({ state = 'working', lines = { 'Working' } })
    local function shown()
      local chunk = api.nvim_win_get_config(b.win).title[2]
      return { chunk[1], chunk[2] }
    end
    local ok, err = pcall(function()
      T.eq({ kitty.cells(3, 0), 'DraftBesideMascot4d0201' }, shown(), 'first frame')
      vim.wait(1000, function()
        return shown()[1] == kitty.cells(3, 1)
      end, 5)
      T.eq({ kitty.cells(3, 1), 'DraftBesideMascot4d0201' }, shown(), 'second frame, the same image')
      vim.wait(1000, function()
        return shown()[1] == kitty.cells(3, 0)
      end, 5)
      T.eq({ kitty.cells(3, 0), 'DraftBesideMascot4d0201' }, shown(), 'round to the first')
      box.set_state(b, 'idle')
      T.eq({ kitty.cells(3, 0), 'DraftBesideMascot4d0200' }, shown(), 'idle sheet')
    end)
    box.close(b)
    assert(ok, err)
  end)
end)
T.test('a sheet with more frames than kitty diacritics is not shown', function()
  local kitty = require('draft_beside.kitty')
  with_mascot(mascot_data({ 'claude' }, kitty.MAX_ROWS + 1), function(images)
    box.mascot_load()
    T.eq(nil, box.mascot_still('working'), 'working')
    T.eq({ id = 0x4d0200, cols = 3 }, box.mascot_still('idle'), 'idle')
    T.eq({ { 'mascot/claude/sheets/idle.png', 0x4d0200, 3, 1 } }, images, 'images sent')
  end)
end)
T.test('through bridge.sh and herdr: the request goes out, Codex takes over, its working box follows', function()
  local dir = vim.env.FAKE_HERDR_DIR
  local function herdr_agent(line)
    vim.fn.writefile({ line }, dir .. '/agent')
  end
  local function prompts()
    return vim.fn.filereadable(dir .. '/prompts') == 1 and vim.fn.readfile(dir .. '/prompts') or {}
  end
  herdr_agent('codex idle')
  link.watch()
  local ok, err = pcall(function()
    T.eq(true, T.wait_for(function()
      return agent.kind == 'codex' and link.agent_state == 'idle'
    end, 4000), 'Codex reported')
    T.set('ab|')
    real_send('[draft] saved "' .. NAME .. '"')
    T.eq(true, T.wait_for(function()
      return #prompts() == 1
    end, 4000), 'prompt sent')
    T.eq({ '[draft] saved "' .. NAME .. '"' }, prompts(), 'prompt')
    herdr_agent('codex working')
    T.eq(true, T.wait_for(function()
      local b = boxes()[1]
      return b and b.title == 'Codex' and b.text:match('^• Working %(%d+s%)$') ~= nil
    end, 4000), 'working box ' .. vim.inspect(boxes()))
    herdr_agent('codex done')
    T.eq(true, T.wait_for(function()
      return #boxes() == 0
    end, 4000), 'working box closed when Codex finished')
    herdr_agent('claude idle')
    T.eq(true, T.wait_for(function()
      return agent.kind == 'claude'
    end, 4000), 'Claude back in the pane')
  end)
  link.stop()
  agent.set('claude')
  assert(ok, err)
end)

T.run('draft client')
