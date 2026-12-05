-- The request input: a Claude box holding a real one-line buffer in insert
-- mode, so the editor's typing keys work in it. With a selection the request
-- is an ask about it (its place goes in the box title, "3:5-12"); without,
-- a note on the whole draft. The "› " prompt is inline virtual text.
local d = require('draft_beside.draft')
local box = require('draft_beside.box')
local claude = require('draft_beside.claude')
local edit = require('modeless.edit')

local M = {}

local ns = vim.api.nvim_create_namespace('draft_beside_ask')
local cur
local captured

-- The selection's place and text: start and end as line:column (columns in
-- characters from 1, end inclusive), and its text with lines trimmed and
-- joined by " ⏎ ", cut to 160 characters
local function selection()
  local a, b = edit.range()
  -- A selection ending at a line start ends with the previous line's break
  if b[2] == 0 and b[1] > a[1] then
    b = { b[1] - 1, #vim.fn.getline(b[1] - 1) }
  end
  local function chars(pos)
    return vim.fn.charidx(vim.fn.getline(pos[1]), pos[2])
  end
  -- b is exclusive, so the characters before it end with the last selected one
  local s = { line = a[1], col = chars(a) + 1 }
  local e = { line = b[1], col = chars(b) }
  local parts = {}
  for _, l in ipairs(edit.selected_text()) do
    parts[#parts + 1] = vim.trim(l)
  end
  local t = table.concat(parts, ' ⏎ ')
  t = vim.fn.strchars(t) > 160 and (vim.fn.strcharpart(t, 0, 160) .. '…') or t
  local where
  if s.line == e.line then
    where = ('line %d:%d'):format(s.line, s.col) .. (e.col > s.col and ('-%d'):format(e.col) or '')
  else
    where = ('lines %d:%d-%d:%d'):format(s.line, s.col, e.line, e.col)
  end
  return where, t
end

-- Notes the selection for the ask box that opens once it is dropped
function M.capture()
  captured = { selection() }
end

local function text(c)
  if not vim.api.nvim_buf_is_valid(c.buf) then
    return ''
  end
  return table.concat(vim.api.nvim_buf_get_lines(c.buf, 0, -1, false), ' ')
end

-- Grows the box with the text up to the usual maximum width, then wraps.
-- The content is "› " + text + a cell for the cursor, plus one column of
-- padding on either side.
local function fit()
  if not cur or not box.valid(cur.box) then
    return
  end
  local minw = math.min(48, vim.o.columns - 8)
  local w = math.max(minw, math.min(box.max_width(), vim.fn.strdisplaywidth('› ' .. text(cur) .. ' ')))
  box.resize(cur.box, w + 2, cur.box.height)
  local h = vim.api.nvim_win_text_height(cur.box.win, {}).all
  box.resize(cur.box, w + 2, h)
end

-- Closes the box and goes back to typing in the draft where the cursor was
local function finish(send)
  if not cur then
    return
  end
  local c = cur
  local request = text(c)
  cur = nil
  vim.schedule(function()
    if vim.api.nvim_win_is_valid(c.origin) then
      vim.api.nvim_set_current_win(c.origin)
      edit.leave(c.pos[1], c.pos[2])
    end
    box.close(c.box)
    local sending = send and not request:match('^%s*$')
    claude.input_closed(sending)
    if not sending then
      return
    end
    claude.autosave()
    if c.where then
      claude.send(('[draft] ask "%s" %s («%s»): %s'):format(d.name(), c.where, c.quote, request))
    else
      claude.send(('[draft] note "%s": %s'):format(d.name(), request))
    end
  end)
end

function M.send()
  finish(true)
end

function M.cancel()
  finish(false)
end

function M.is_open()
  return cur ~= nil
end

function M.on_resize()
  if cur then
    box.reposition(cur.box)
  end
end

-- Opens the box from typing; with_selection uses what M.capture noted
function M.open(with_selection)
  if cur or not d.valid() then
    return
  end
  local win = vim.api.nvim_get_current_win()
  local c = { origin = win, pos = vim.api.nvim_win_get_cursor(win) }
  if with_selection and captured then
    c.where, c.quote = captured[1], captured[2]
  end
  captured = nil
  c.buf = vim.api.nvim_create_buf(false, true)
  vim.bo[c.buf].bufhidden = 'wipe'
  vim.api.nvim_buf_set_extmark(c.buf, ns, 0, 0, {
    virt_text = { { ' › ', 'DraftBesideBoxText' } }, virt_text_pos = 'inline', right_gravity = false,
  })
  cur = c
  claude.input_opened()
  c.box = box.open({ buf = c.buf, enter = true, focusable = true, zindex = 400, state = 'idle',
    subtitle = c.where and c.where:gsub('^lines? ', ''), width = math.min(48, vim.o.columns - 8) + 2, height = 1 })
  local wo = vim.wo[c.box.win]
  wo.linebreak = false
  wo.breakindent = true
  wo.breakindentopt = 'shift:3'
  require('draft_beside.keys').box(c.buf)
  vim.api.nvim_create_autocmd({ 'TextChanged', 'TextChangedI' }, { buffer = c.buf, callback = fit })
  -- Clicking outside or any other way out of the box cancels the request
  vim.api.nvim_create_autocmd('WinLeave', {
    buffer = c.buf,
    callback = function()
      if cur == c then
        finish(false)
      end
    end,
  })
  fit()
  vim.cmd('startinsert')
end

return M
