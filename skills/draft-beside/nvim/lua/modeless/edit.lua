-- Building blocks for modeless editing: cursor positions, motions, leaving a
-- selection for typing, and the editing actions the key table runs.
--
-- Positions are { row, col }: row 1-based, col a 0-based byte offset. While
-- typing (insert mode) and in a selection ('selection' exclusive) the cursor
-- may sit one past the last character, so col ranges over 0..#line.
local M = {}

local api = vim.api

local function line(row)
  return api.nvim_buf_get_lines(0, row - 1, row, true)[1]
end

local function before(a, b)
  return a[1] < b[1] or (a[1] == b[1] and a[2] < b[2])
end

function M.cursor()
  return api.nvim_win_get_cursor(0)
end

local function visual_mode()
  local m = api.nvim_get_mode().mode
  return m:match('^[vV\22sS\19]') and m:sub(1, 1) or nil
end

-- The selection as start, end (exclusive) and the cursor's end. A linewise
-- selection (triple click) covers its lines in full.
function M.range()
  local v, c = vim.fn.getpos('v'), vim.fn.getpos('.')
  local a, b = { v[2], v[3] - 1 }, { c[2], c[3] - 1 }
  local cur = { b[1], b[2] }
  if before(b, a) then
    a, b = b, a
  end
  local m = visual_mode()
  if m == 'V' or m == 'S' then
    a, b = { a[1], 0 }, { b[1], #line(b[1]) }
  end
  return a, b, cur
end

-- ── motions: pure functions from a position to a position ─────────────────
local motions = {}

-- The line as word motions read it. A layer may replace it to blank out
-- characters that separate words; the result must keep the byte length.
function M.word_line(l)
  return l
end

-- One character, crossing line ends like any text editor
function motions.char(pos, forward)
  local row, col = pos[1], pos[2]
  local l = line(row)
  if forward then
    if col < #l then
      return { row, vim.fn.byteidx(l, vim.fn.charidx(l, col) + 1) }
    elseif row < vim.fn.line('$') then
      return { row + 1, 0 }
    end
  elseif col > 0 then
    return { row, vim.fn.byteidx(l, vim.fn.charidx(l, col) - 1) }
  elseif row > 1 then
    return { row - 1, #line(row - 1) }
  end
  return { row, col }
end

-- Words are whitespace-separated, as on macOS ("team," is one word).
-- Forward lands just past the end of the next word, backward on the start of
-- the previous one; both cross line breaks. Vim's own W/E/B count from the
-- character under the cursor, which is one off with the cursor one past a
-- selection or the line's end.
function motions.word(pos, forward)
  local row, col = pos[1], pos[2]
  local l = M.word_line(line(row))
  if forward then
    local i = col + 1
    if i > #l and row < vim.fn.line('$') then
      row, l, i = row + 1, M.word_line(line(row + 1)), 1
    end
    while i <= #l and l:sub(i, i):match('%s') do
      i = i + 1
    end
    while i <= #l and not l:sub(i, i):match('%s') do
      i = i + 1
    end
    return { row, i - 1 }
  end
  local i = col
  if i < 1 and row > 1 then
    row = row - 1
    l = M.word_line(line(row))
    i = #l
  end
  while i >= 1 and l:sub(i, i):match('%s') do
    i = i - 1
  end
  while i >= 1 and not l:sub(i, i):match('%s') do
    i = i - 1
  end
  return { row, i }
end

-- Start or end of the buffer line
function motions.line(pos, forward)
  return { pos[1], forward and #line(pos[1]) or 0 }
end

-- Moves the cursor by a motion; while typing the insert point moves, in a
-- selection its cursor end does
function M.move(name, forward)
  api.nvim_win_set_cursor(0, motions[name](M.cursor(), forward))
end

-- ── leaving a selection ───────────────────────────────────────────────────
-- Puts the typing cursor at a position. Normal mode cannot hold the cursor
-- one past the line's end, so that case appends at the end instead.
function M.leave(row, col)
  if api.nvim_get_mode().mode:match('^i') then
    api.nvim_win_set_cursor(0, { row, col })
  elseif col >= #line(row) then
    api.nvim_win_set_cursor(0, { row, 0 })
    vim.cmd('startinsert!')
  else
    api.nvim_win_set_cursor(0, { row, col })
    vim.cmd('startinsert')
  end
end

-- Keys that end the selection and go back to typing at its start, its end
-- or its cursor end. Only keys can leave Visual/Select mode in the middle of
-- a mapping and have the keys after them run in insert mode, so the target
-- is worked out first and passed along.
function M.drop_keys(side)
  local a, b, cur = M.range()
  local t = side == 'start' and a or side == 'end' and b or cur
  return ('<C-\\><C-n><Cmd>lua require("modeless.edit").leave(%d, %d)<CR>'):format(t[1], t[2])
end

-- After a selection motion: a selection that shrank to nothing (Shift+→
-- then Shift+←) goes back to typing, so the next key doesn't replace the
-- character after it
function M.settle()
  local v, c = vim.fn.getpos('v'), vim.fn.getpos('.')
  if visual_mode() == 'v' or visual_mode() == 's' then
    if v[2] == c[2] and v[3] == c[3] then
      return M.drop_keys('cursor')
    end
  end
  return ''
end

-- One screen line up or down, through wrapped paragraphs. A failing motion
-- (on the first or last screen line) is ignored, as an error would abort the
-- rest of the mapping that runs it.
function M.screen_line(forward)
  pcall(vim.cmd, 'normal! ' .. (forward and 'gj' or 'gk'))
end

-- ── undo ───────────────────────────────────────────────────────────────────
-- Typing over a selection that was started while typing deletes it and
-- restarts insert mode, which makes two undo steps (Neovim fakes a "d" when
-- insert mode is waiting to resume). Such pairs are noted and undone and
-- redone together, so Ctrl+Z brings the selected text back in one go.
local linked = {} -- buffer -> { [undo seq of the deletion] = true }
local selecting, pending

-- ModeChanged: notes the buffer state while selecting, and on reaching
-- insert mode with the buffer changed, the deletion that may get its pair
function M.track_replace()
  local new = vim.v.event.new_mode
  if new:match('^[vVsS\22\19]') then
    selecting = { buf = api.nvim_get_current_buf(), tick = vim.b.changedtick }
    pending = nil
  elseif new == 'i' then
    if selecting and selecting.buf == api.nvim_get_current_buf() and selecting.tick ~= vim.b.changedtick then
      pending = { buf = selecting.buf, seq = vim.fn.undotree().seq_cur }
    end
    selecting = nil
  elseif not new:match('^ni') then
    pending = nil
  end
end

-- TextChangedI: the first typed change after such a deletion pairs with it
-- when it started a new undo step
function M.link_replace()
  local p = pending
  pending = nil
  if p and p.buf == api.nvim_get_current_buf() and vim.fn.undotree().seq_cur == p.seq + 1 then
    linked[p.buf] = linked[p.buf] or {}
    linked[p.buf][p.seq] = true
  end
end

local function is_linked()
  local l = linked[api.nvim_get_current_buf()]
  return l and l[vim.fn.undotree().seq_cur]
end

function M.undo()
  vim.cmd('silent undo')
  if is_linked() then
    vim.cmd('silent undo')
  end
end

function M.redo()
  vim.cmd('silent redo')
  if is_linked() then
    vim.cmd('silent redo')
  end
end

-- ── editing ────────────────────────────────────────────────────────────────
-- Deletes from a motion's backward target to the typing cursor (Option+Backspace,
-- Cmd+Backspace); at a line start it joins the line to the previous one
function M.delete_back(name)
  local cur = M.cursor()
  local t = motions[name](cur, false)
  if t[1] == cur[1] and t[2] == cur[2] and cur[2] == 0 and cur[1] > 1 then
    t = { cur[1] - 1, #line(cur[1] - 1) }
  end
  if before(t, cur) then
    api.nvim_buf_set_text(0, t[1] - 1, t[2], cur[1] - 1, cur[2], {})
    api.nvim_win_set_cursor(0, t)
  end
end

function M.selected_text()
  local a, b = M.range()
  return vim.fn.getregion({ 0, a[1], a[2] + 1, 0 }, { 0, b[1], b[2] + 1, 0 }, { type = 'v', exclusive = true })
end

-- Copies the selection to the system clipboard; the selection stays
function M.copy()
  vim.fn.setreg('+', M.selected_text(), 'v')
end

-- Inserts the system clipboard at the typing cursor, as a terminal paste does
function M.paste()
  local text = vim.fn.getreg('+', 1, true)
  if vim.fn.getregtype('+') == 'V' then
    text[#text + 1] = ''
  end
  if #text > 0 then
    api.nvim_paste(table.concat(text, '\n'), false, -1)
  end
end

return M
