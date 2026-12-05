-- Find: a small find box at the top right, a floating window holding a real
-- one-line buffer in insert mode, so the editor's typing keys work in it.
-- The text is matched literally and ignoring case. While typing, every
-- match is highlighted, the current one (the first from where find started)
-- stands out and is scrolled into view, and the title counts "3/7".
-- Enter selects the current match (typing replaces it, ←/→ drop it); Esc
-- puts everything back. Cmd+G / Cmd+Shift+G (also F3 / Shift+F3, and ↓ / ↑
-- and Shift+Enter backwards in the box) step through the matches, wrapping
-- around the buffer's ends.
-- The highlights stay while walking through matches and go on Esc while
-- typing or with the next edit.
local M = {}

local api = vim.api
local edit = require('modeless.edit')

local ns = api.nvim_create_namespace('modeless_find')

-- Neutral defaults; another layer may restyle them
for name, link in pairs({ ModelessFindBorder = 'FloatBorder', ModelessFindTitle = 'FloatTitle',
  ModelessFindText = 'NormalFloat', ModelessFindCount = 'Comment', ModelessFindMatch = 'Search',
  ModelessFindCurrent = 'IncSearch' }) do
  api.nvim_set_hl(0, name, { link = link, default = true })
end

-- The last searched text
M.term = nil
-- The buffer and changedtick the highlights were made for
local shown
-- The open find box
local box
-- The selection a Cmd+F on a selection starts from (M.capture)
local captured
-- Keys other layers add to the find box (M.map)
local extra_keys = {}

-- ── matches ────────────────────────────────────────────────────────────────
-- Every match of text in buf as { row, start col, end col (exclusive) }
function M.matches(buf, text)
  if not text or text == '' then
    return {}
  end
  -- Very nomagic (\V): only a backslash means anything, so it is escaped
  local pattern = '\\c\\V' .. text:gsub('\\', '\\\\')
  local out = {}
  for _, m in ipairs(vim.fn.matchbufline(buf, pattern, 1, '$')) do
    out[#out + 1] = { m.lnum, m.byteidx, m.byteidx + #m.text }
  end
  return out
end

local function before(m, pos)
  return m[1] < pos[1] or (m[1] == pos[1] and m[2] < pos[2])
end

-- Index of the first match at or after pos (strict: after it), or of the
-- last one before pos; wraps around, the second result telling whether it did
local function pick(list, pos, forward, strict)
  if forward then
    for i, m in ipairs(list) do
      if not before(m, pos) and not (strict and m[1] == pos[1] and m[2] == pos[2]) then
        return i, false
      end
    end
    return 1, true
  end
  for i = #list, 1, -1 do
    if before(list[i], pos) then
      return i, false
    end
  end
  return #list, true
end

function M.clear()
  if shown and api.nvim_buf_is_valid(shown.buf) then
    api.nvim_buf_clear_namespace(shown.buf, ns, 0, -1)
  end
  shown = nil
end

-- Highlights every match: the current one (while the find box is open) in
-- its own colour, drawn here rather than by Neovim's CurSearch, which only
-- shows in the focused window; the selected one (after the box) not at all,
-- so the selection's own colour shows it
local function highlight(buf, list, current, selected)
  M.clear()
  for i, m in ipairs(list) do
    if i ~= selected then
      api.nvim_buf_set_extmark(buf, ns, m[1] - 1, m[2], {
        end_col = m[3], hl_group = i == current and 'ModelessFindCurrent' or 'ModelessFindMatch',
        priority = i == current and 201 or 200,
      })
    end
  end
  shown = { buf = buf, tick = api.nvim_buf_get_changedtick(buf) }
end

-- TextChanged(I): an edit ends the highlighting
function M.on_change(ev)
  if shown and shown.buf == ev.buf and shown.tick ~= api.nvim_buf_get_changedtick(ev.buf) then
    M.clear()
  end
end

local function notice(msg, hl)
  api.nvim_echo({ { msg, hl } }, msg ~= '', {})
end

local function selecting()
  return api.nvim_get_mode().mode:match('^[vVsS\22\19]') ~= nil
end

-- Keys that select { row, start col, end col [, end row] } in the current
-- window, the cursor at the end unless cursor_at_start. They leave insert or
-- Visual mode for normal mode first, so typing over the match is one change.
local function select_keys(r, cursor_at_start)
  local set = '<Cmd>lua vim.api.nvim_win_set_cursor(0, { %d, %d })<CR>'
  local a, b = set:format(r[1], r[2]), set:format(r[4] or r[1], r[3])
  if cursor_at_start then
    a, b = b, a
  end
  return '<C-\\><C-n>' .. a .. 'v' .. b .. '<C-g>'
end

-- Selects from a key callback: the keys go to the front of the typeahead,
-- so they run before any key typed after this one
local function select(r, cursor_at_start)
  api.nvim_feedkeys(vim.keycode(select_keys(r, cursor_at_start)), 'ni', false)
end

-- ── the find box ───────────────────────────────────────────────────────────
function M.is_open()
  return box ~= nil
end

-- The find box's buffer, or nil
function M.buf()
  return box and box.buf
end

local function box_text(b)
  return table.concat(api.nvim_buf_get_lines(b.buf, 0, -1, false), '')
end

local function place(text, count)
  return {
    relative = 'editor', anchor = 'NE', row = 1, col = vim.o.columns - 1, height = 1,
    width = math.min(math.max(20, math.min(60, vim.o.columns - 6)), math.max(30, vim.fn.strdisplaywidth(text) + 3)),
    title = { { ' Find ', 'ModelessFindTitle' }, { count .. ' ', 'ModelessFindCount' } }, title_pos = 'left',
  }
end

-- Recounts and redraws the matches for the box's text. The current match
-- stays unless the text changed, and is scrolled into view in the window
-- find started from. Runs on every change, and again before Enter or a step:
-- TextChangedI waits until no typed keys are pending.
local function refresh()
  local b = box
  if not b or not api.nvim_win_is_valid(b.win) then
    return
  end
  local text = box_text(b)
  b.list = M.matches(b.origin_buf, text)
  if #b.list == 0 then
    b.current = nil
  elseif b.current_for ~= text or not b.current then
    b.current = pick(b.list, b.start, true, false)
  end
  b.current_for = text
  local count = text == '' and '' or #b.list == 0 and 'no matches' or ('%d/%d'):format(b.current, #b.list)
  highlight(b.origin_buf, b.list, b.current)
  local m = b.current and b.list[b.current]
  if api.nvim_win_is_valid(b.origin) then
    api.nvim_win_set_cursor(b.origin, m and { m[1], m[2] } or b.start)
  end
  api.nvim_win_set_config(b.win, place(text, count))
end

-- Closes the box and goes back to the window find started from
local function close(b)
  box = nil
  if api.nvim_win_is_valid(b.origin) then
    api.nvim_set_current_win(b.origin)
  end
  if api.nvim_win_is_valid(b.win) then
    api.nvim_win_close(b.win, true)
  end
end

-- Puts the cursor or selection back as it was before find
local function restore(b)
  if b.selection then
    select(b.selection, b.selection.cursor_at_start)
  else
    edit.leave(b.start[1], b.start[2])
  end
end

-- Enter: selects the current match and closes the box; with no match it does
-- nothing, so the term can be fixed (Esc closes)
function M.accept()
  local b = box
  if not b then
    return
  end
  refresh()
  local m = b.current and b.list[b.current]
  if not m then
    return
  end
  M.term = box_text(b)
  close(b)
  highlight(b.origin_buf, b.list, nil, b.current)
  select(m)
end

-- Esc: closes the box, putting the cursor or selection back
function M.cancel()
  local b = box
  if not b then
    return
  end
  close(b)
  M.clear()
  restore(b)
end

-- Cmd+G / Cmd+Shift+G in the box: the next / previous match becomes current
function M.box_step(forward)
  local b = box
  if not b then
    return
  end
  refresh()
  if not b.current then
    return
  end
  b.current = (b.current - 1 + (forward and 1 or -1)) % #b.list + 1
  refresh()
end

-- Cmd+F in the box: selects its text, to type a new term over it
function M.select_all()
  local text = box and box_text(box) or ''
  if text == '' then
    return ''
  end
  return select_keys({ 1, 0, #text })
end

-- Notes the selection that a Cmd+F on it starts from, before the selection
-- is dropped for the box (see the key table)
function M.capture()
  local a, b, cur = edit.range()
  local text = edit.selected_text()
  captured = { start = a, text = #text == 1 and text[1] or '',
    selection = { a[1], a[2], b[2], b[1], cursor_at_start = cur[1] == a[1] and cur[2] == a[2] } }
end

-- Adds keys to every find box, in the key table's format; another layer
-- uses it to make its own keys do nothing there
function M.map(entries)
  vim.list_extend(extra_keys, entries)
end

local function map_box_keys(buf)
  local m = require('modeless')
  local cmd, NOP = m.cmd, m.NOP
  local accept, cancel = cmd(M.accept), cmd(M.cancel)
  local next, prev = cmd(function() M.box_step(true) end), cmd(function() M.box_step(false) end)
  m.map(vim.list_extend({
    { desc = 'Enter: select the match', lhs = '<CR>', typing = accept, selecting = accept },
    { desc = 'Esc: cancel find', lhs = { '<Esc>', '<C-c>' }, typing = cancel, selecting = cancel },
    { desc = 'next match', lhs = { '<D-g>', '<F3>', '<Down>' }, typing = next, selecting = next },
    { desc = 'previous match', lhs = { '<D-S-g>', '<D-G>', '<S-F3>', '<Up>', '<S-CR>' }, typing = prev,
      selecting = prev },
    { desc = 'Cmd+F: select the text', lhs = { '<C-f>', '<D-f>' }, typing = M.select_all, selecting = M.select_all },
    { desc = 'Ctrl+S (find box)', lhs = { '<C-s>', '<D-s>' }, typing = NOP, selecting = NOP },
  }, extra_keys), { buffer = buf })
end

-- Cmd+F: opens the box. After M.capture it starts at the selection's start,
-- with the selected text when that is on one line.
function M.open()
  if box then
    return
  end
  local c = captured
  captured = nil
  local b = { origin = api.nvim_get_current_win(), origin_buf = api.nvim_get_current_buf() }
  b.start = c and c.start or edit.cursor()
  b.selection = c and c.selection
  local text = c and c.text or ''
  b.buf = api.nvim_create_buf(false, true)
  vim.bo[b.buf].bufhidden = 'wipe'
  api.nvim_buf_set_lines(b.buf, 0, -1, false, { text })
  -- One column of padding before the text, as inline virtual text
  api.nvim_buf_set_extmark(b.buf, ns, 0, 0, { virt_text = { { ' ', 'ModelessFindText' } }, virt_text_pos = 'inline',
    right_gravity = false })
  local cfg = place(text, '')
  cfg.border, cfg.style, cfg.zindex = 'rounded', 'minimal', 450
  b.win = api.nvim_open_win(b.buf, true, cfg)
  vim.wo[b.win].winhighlight = 'NormalFloat:ModelessFindText,FloatBorder:ModelessFindBorder,FloatTitle:ModelessFindTitle'
  vim.wo[b.win].wrap = false
  box = b
  require('modeless').single_line(b.buf)
  map_box_keys(b.buf)
  api.nvim_create_autocmd({ 'TextChanged', 'TextChangedI' }, { buffer = b.buf, callback = refresh })
  -- Clicking outside or any other way out of the box cancels find
  api.nvim_create_autocmd('WinLeave', {
    buffer = b.buf,
    callback = function()
      if box == b then
        vim.schedule(M.cancel)
      end
    end,
  })
  refresh()
  api.nvim_win_set_cursor(b.win, { 1, #text })
  vim.cmd('startinsert!')
  -- A term taken from the selection starts selected: typing replaces it,
  -- Enter or Cmd+G use it as it is
  if text ~= '' then
    select({ 1, 0, #text })
  end
end

-- ── outside the box ────────────────────────────────────────────────────────
-- Cmd+G / Cmd+Shift+G: selects the next / previous match after the cursor
-- or the selection's start and says which it is; without a term yet, the box
function M.step(forward)
  if not M.term then
    M.open()
    return
  end
  local buf = api.nvim_get_current_buf()
  local list = M.matches(buf, M.term)
  if #list == 0 then
    M.clear()
    return
  end
  local pos = selecting() and edit.range() or edit.cursor()
  local i, wrapped = pick(list, pos, forward, selecting())
  highlight(buf, list, nil, i)
  notice(('%sMatch %d of %d'):format(wrapped and 'Search wrapped · ' or '', i, #list), wrapped and 'WarningMsg' or 'Normal')
  select(list[i])
end

return M
