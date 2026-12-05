-- Notes to Claude: text between ⟦ and ⟧ in the draft, inline and across
-- lines; the first ⟧ after a ⟦ closes it, and a second ⟦ before that ⟧
-- leaves the first one unclosed. The idle mascot (or ✻) stands before the
-- ⟦, both brackets show in the Claude box's border colour and the text in its
-- text colour; a bracket without its partner shows in red. The brackets stay
-- ordinary text, so the cursor moves over them like over any character.
-- Claude reads and removes the notes on a save.
--
-- Positions are modeless/edit.lua's: { row (1-based), byte col (0-based) }.
local d = require('draft_beside.draft')
local box = require('draft_beside.box')
local kitty = require('draft_beside.kitty')
local edit = require('modeless.edit')

local M = {}

local api = vim.api
local ns = api.nvim_create_namespace('draft_beside_notes')
M.ns = ns

M.OPEN, M.CLOSE = '⟦', '⟧'
local W = #M.OPEN -- bytes per bracket (both are 3)

-- ── parsing ────────────────────────────────────────────────────────────────
-- notes: { open = pos, close = pos } (each bracket's first byte);
-- broken: positions of brackets without a partner
local function parse(buf)
  local notes, broken = {}, {}
  local open
  for r, l in ipairs(api.nvim_buf_get_lines(buf, 0, -1, false)) do
    local i = 1
    while true do
      local s = l:find('\226\159[\166\167]', i)
      if not s then
        break
      end
      local pos = { r, s - 1 }
      if l:byte(s + 2) == 166 then
        if open then
          broken[#broken + 1] = open
        end
        open = pos
      elseif open then
        notes[#notes + 1] = { open = open, close = pos }
        open = nil
      else
        broken[#broken + 1] = pos
      end
      i = s + W
    end
  end
  if open then
    broken[#broken + 1] = open
  end
  return notes, broken
end

local cache = {}

local function key(pos)
  return pos[1] .. ':' .. pos[2]
end

-- The parsed notes of a buffer, kept until its next change
function M.get(buf)
  local tick = api.nvim_buf_get_changedtick(buf)
  local c = cache[buf]
  if not c or c.tick ~= tick then
    local notes, broken = parse(buf)
    c = { tick = tick, notes = notes, broken = broken, opens = {}, closes = {} }
    for _, n in ipairs(notes) do
      c.opens[key(n.open)] = n
      c.closes[key(n.close)] = n
    end
    cache[buf] = c
  end
  return c
end

-- The current buffer's notes when it is the draft; the ask box and other
-- buffers have none, so every key keeps its plain behaviour there
local function here()
  local buf = api.nvim_get_current_buf()
  if buf ~= d.buf then
    return nil
  end
  return M.get(buf)
end

local function before(a, b)
  return a[1] < b[1] or (a[1] == b[1] and a[2] < b[2])
end

local function same(a, b)
  return a[1] == b[1] and a[2] == b[2]
end

-- The note whose ⟦ starts at pos
function M.open_at(pos)
  local c = here()
  return c and c.opens[key(pos)]
end

local function empty(n)
  return n.open[1] == n.close[1] and n.open[2] + W == n.close[2]
end

-- The note the position is inside: after its ⟦, up to its ⟧
function M.inside(pos)
  local c = here()
  for _, n in ipairs(c and c.notes or {}) do
    if not before(pos, { n.open[1], n.open[2] + W }) and not before(n.close, pos) then
      return n
    end
  end
end

-- ── rendering ──────────────────────────────────────────────────────────────
-- The mascot's still idle frame as placeholder cells, or ✻ without images.
-- Placeholder cells carry the image id as their 24-bit foreground and no
-- other attributes.
local function marker()
  local m = box.mascot_still('idle')
  if not m then
    return { { '✻ ', 'DraftBesideNote' } }
  end
  local group = ('DraftBesideNoteMascot%x'):format(m.id)
  api.nvim_set_hl(0, group, { fg = ('#%06x'):format(m.id) })
  return { { kitty.cells(m.cols), group }, { ' ', 'DraftBesideNote' } }
end

local rendered = {}

-- Redraws the notes' extmarks; skipped while the buffer is unchanged since
-- the last render unless forced
function M.render(buf, force)
  buf = buf or d.buf
  if not buf or not api.nvim_buf_is_valid(buf) then
    return
  end
  local c = M.get(buf)
  if not force and rendered[buf] == c.tick then
    return
  end
  rendered[buf] = c.tick
  api.nvim_buf_clear_namespace(buf, ns, 0, -1)
  local function mark(pos, opts)
    api.nvim_buf_set_extmark(buf, ns, pos[1] - 1, pos[2], opts)
  end
  local virt = #c.notes > 0 and marker() or nil
  for _, n in ipairs(c.notes) do
    mark(n.open, { end_col = n.open[2] + W, hl_group = 'DraftBesideNoteBracket' })
    mark(n.close, { end_col = n.close[2] + W, hl_group = 'DraftBesideNoteBracket' })
    mark(n.open, { virt_text = virt, virt_text_pos = 'inline' })
    if not empty(n) then
      mark({ n.open[1], n.open[2] + W }, { end_row = n.close[1] - 1, end_col = n.close[2], hl_group = 'DraftBesideNote' })
    end
  end
  for _, pos in ipairs(c.broken) do
    mark(pos, { end_col = pos[2] + W, hl_group = 'DraftBesideNoteBroken' })
  end
end

-- Keeps the draft's notes rendered through every change: typing, undo,
-- pastes and Claude's reloads
local attached = {}

function M.attach(buf)
  if not attached[buf] then
    attached[buf] = true
    local function later()
      vim.schedule(function()
        M.render(buf)
      end)
    end
    api.nvim_buf_attach(buf, false, {
      on_lines = later,
      on_reload = later,
      on_detach = function()
        attached[buf] = nil
      end,
    })
  end
  M.render(buf, true)
end

-- ── deleting ───────────────────────────────────────────────────────────────
-- Backspace / Delete on a bracket of a note removes both of its brackets and
-- keeps the text: the note turns back into plain text (an empty note simply
-- goes). A bracket without a partner, and everything else, is deleted as usual.
local pending

-- The note one of whose brackets starts at pos, and which bracket it is
local function bracket_at(pos)
  local c = here()
  if not c or pos[2] < 0 then
    return nil
  end
  local n = c.opens[key(pos)]
  if n then
    return n, 'open'
  end
  n = c.closes[key(pos)]
  return n, n and 'close'
end

function M.delete_keys(forward, remove)
  local pos = edit.cursor()
  local n, which = bracket_at(forward and pos or { pos[1], pos[2] - W })
  if n then
    pending = { note = n, which = which }
    return remove
  end
  return forward and '<Del>' or '<BS>'
end

-- One text replacement, so a single undo step brings the note back. The
-- cursor stays where that bracket was: before the text for ⟦, after it for ⟧.
function M.remove_pair()
  local p = pending
  pending = nil
  if not p then
    return
  end
  local n = p.note
  local inner = api.nvim_buf_get_text(0, n.open[1] - 1, n.open[2] + W, n.close[1] - 1, n.close[2], {})
  api.nvim_buf_set_text(0, n.open[1] - 1, n.open[2], n.close[1] - 1, n.close[2] + W, inner)
  if p.which == 'open' then
    api.nvim_win_set_cursor(0, n.open)
  else
    local col = n.close[1] == n.open[1] and n.close[2] - W or n.close[2]
    api.nvim_win_set_cursor(0, { n.close[1], col })
  end
end

-- Word motions: a bracket separates words, so a note never joins the word
-- next to it
function M.word_line(l)
  if api.nvim_get_current_buf() ~= d.buf then
    return l
  end
  return (l:gsub('\226\159[\166\167]', '   '))
end

-- ── inserting ──────────────────────────────────────────────────────────────
-- Shift+Option+Enter while typing: an empty note with the cursor in it, as
-- its own undo step; nothing inside a note (notes don't nest)
function M.insert_keys()
  if here() and M.inside(edit.cursor()) then
    return ''
  end
  return '<C-g>u' .. M.OPEN .. M.CLOSE .. '<C-g>U<Left><C-g>u'
end

local wrapping

-- Shift+Option+Enter on a selection: wraps it in a note, typing just before
-- the ⟧. Nothing when the selection holds a bracket or lies inside a note.
-- The selection is dropped first, so the wrap is one undo step of its own
-- rather than part of typing over a selection.
function M.wrap_keys(apply)
  if not here() then
    return ''
  end
  local a, b = edit.range()
  if M.inside(a) then
    return ''
  end
  for _, l in ipairs(edit.selected_text()) do
    if l:find('\226\159[\166\167]') then
      return ''
    end
  end
  wrapping = { a, b }
  return edit.drop_keys('start') .. apply .. '<C-g>u'
end

function M.wrap()
  local w = wrapping
  wrapping = nil
  if not w then
    return
  end
  local a, b = w[1], w[2]
  api.nvim_buf_set_text(0, b[1] - 1, b[2], b[1] - 1, b[2], { M.CLOSE })
  api.nvim_buf_set_text(0, a[1] - 1, a[2], a[1] - 1, a[2], { M.OPEN })
  api.nvim_win_set_cursor(0, { b[1], b[2] + (a[1] == b[1] and W or 0) })
end

-- Hooks the note-aware word motions into modeless editing
function M.setup()
  edit.word_line = M.word_line
end

return M
