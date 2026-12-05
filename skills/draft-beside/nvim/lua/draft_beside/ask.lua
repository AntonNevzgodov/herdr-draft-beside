-- The request input: a Claude box with a real buffer in insert mode inside
-- it, so the editor's typing keys work there. With a selection the request is
-- an ask about it (its place goes in the box title, "3:5-12"); without, a
-- note on the whole draft. The "› " prompt is inline virtual text.
--
-- The box (border, title, mascot) and the input are two windows: the input
-- sits inside the box one column in from each side. Floating windows have no
-- padding of their own, and wrapped text would otherwise run into the border.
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

-- Continuation lines start under the text, after the "› " prompt
local PROMPT = '› '
local SHIFT = 2

-- Grows the box with the text up to the usual maximum width, then wraps.
-- The input holds "› " + text + a one-cell slot for the cursor (inline
-- virtual text at the end of the line, see M.open); the box is two columns
-- wider for the padding. The height is Neovim's own count of the wrapped
-- lines, slot included: text that exactly fills a line puts the cursor on
-- the next one, and a window one line short would scroll the text away.
local function fit()
  if not cur or not box.valid(cur.box) or not vim.api.nvim_win_is_valid(cur.win) then
    return
  end
  local need = vim.fn.strdisplaywidth(PROMPT .. text(cur)) + 1
  local minw = math.min(48, vim.o.columns - 8)
  local w = math.max(minw, math.min(box.max_width(), need + 2))
  local function place(h)
    box.resize(cur.box, w, h)
    vim.api.nvim_win_set_config(cur.win, { relative = 'win', win = cur.box.win, row = 0, col = 1, width = w - 2, height = h })
  end
  place(vim.api.nvim_win_get_height(cur.win))
  place(vim.api.nvim_win_text_height(cur.win, {}).all)
  vim.api.nvim_win_call(cur.win, function()
    vim.fn.winrestview({ topline = 1, skipcol = 0 })
  end)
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
    if vim.api.nvim_win_is_valid(c.win) then
      vim.api.nvim_win_close(c.win, true)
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
    fit()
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
    virt_text = { { PROMPT, 'DraftBesideBoxText' } }, virt_text_pos = 'inline', right_gravity = false,
  })
  -- The cursor's slot: stays at the end of the line as text is typed
  vim.api.nvim_buf_set_extmark(c.buf, ns, 0, 0, {
    virt_text = { { ' ', 'DraftBesideBoxText' } }, virt_text_pos = 'inline', right_gravity = true,
  })
  cur = c
  claude.input_opened()
  local frame = vim.api.nvim_create_buf(false, true)
  vim.bo[frame].bufhidden = 'wipe'
  local w = math.min(48, vim.o.columns - 8)
  c.box = box.open({ buf = frame, zindex = 400, state = 'idle',
    subtitle = c.where and c.where:gsub('^lines? ', ''), width = w, height = 1 })
  c.win = vim.api.nvim_open_win(c.buf, true, { relative = 'win', win = c.box.win, row = 0, col = 1,
    width = w - 2, height = 1, style = 'minimal', zindex = 401, focusable = true })
  local wo = vim.wo[c.win]
  wo.winhighlight = 'NormalFloat:DraftBesideBoxText'
  wo.wrap = true
  wo.linebreak = false
  wo.smoothscroll = false
  wo.breakindent = true
  wo.breakindentopt = 'shift:' .. SHIFT
  require('modeless').single_line(c.buf)
  require('draft_beside.keys').box(c.buf)
  -- Scheduled, so a burst of typed text has landed before the box is sized
  vim.api.nvim_create_autocmd({ 'TextChanged', 'TextChangedI', 'CursorMovedI' }, {
    buffer = c.buf,
    callback = function()
      vim.schedule(fit)
    end,
  })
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
