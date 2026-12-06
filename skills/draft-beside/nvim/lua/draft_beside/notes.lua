-- Notes to the agent: text between ⟦ and ⟧ in the draft, inline and across
-- lines; the first ⟧ after a ⟦ closes it, and a second ⟦ before that ⟧
-- leaves the first one unclosed. The agent's idle mascot (or its glyph, ✻ for
-- Claude) stands before the ⟦, both brackets show in its box's border colour
-- and the text in its text colour; a bracket without its partner shows in
-- red. The brackets stay ordinary text, so the cursor moves over them like
-- over any character. Whatever edit deletes one bracket of a note also deletes
-- the other, so a note never loses half its brackets. The agent reads and
-- removes the notes on a save.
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

-- The parsed notes of a buffer, kept until its next change
function M.get(buf)
  local tick = api.nvim_buf_get_changedtick(buf)
  local c = cache[buf]
  if not c or c.tick ~= tick then
    local notes, broken = parse(buf)
    c = { tick = tick, notes = notes, broken = broken }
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
-- The mascot's still idle frame as placeholder cells, or the agent's glyph
-- without images.
-- Placeholder cells carry the image id as their 24-bit foreground and no
-- other attributes. Rich mode draws it too, in table cells it redraws.
function M.marker()
  local m = box.mascot_still('idle')
  if not m then
    return { { require('draft_beside.agent').glyph .. ' ', 'DraftBesideNote' } }
  end
  local group = ('DraftBesideNoteMascot%x'):format(m.id)
  api.nvim_set_hl(0, group, { fg = ('#%06x'):format(m.id) })
  return { { kitty.cells(m.cols), group }, { ' ', 'DraftBesideNote' } }
end

-- ── keeping notes whole ────────────────────────────────────────────────────
-- Each note's brackets carry an extmark that Neovim invalidates when the
-- bracket's text is deleted. After an edit, a note that lost exactly one
-- bracket loses the other one too, as part of the same undo step. Undo, redo
-- and the agent's reloads are left as they are: their result is the state
-- they restore or the agent wrote.
local track_ns = api.nvim_create_namespace('draft_beside_notes_track')
local tracked = {} -- buffer -> { { open mark id, close mark id, open pos, close pos } }
local undo_state = {} -- buffer -> undotree seq_cur, seq_last at the last render
local holding = false

local function undo_seqs(buf)
  local u = api.nvim_buf_call(buf, vim.fn.undotree)
  return { u.seq_cur, u.seq_last }
end

-- An undo or redo moves seq_cur without adding a step
local function undone(buf)
  local last, now = undo_state[buf], undo_seqs(buf)
  return last ~= nil and now[2] == last[2] and now[1] ~= last[1]
end

local function repair(buf)
  local cuts = {}
  for _, t in ipairs(tracked[buf] or {}) do
    local o = api.nvim_buf_get_extmark_by_id(buf, track_ns, t[1], { details = true })
    local c = api.nvim_buf_get_extmark_by_id(buf, track_ns, t[2], { details = true })
    local o_gone, c_gone = o[3] == nil or o[3].invalid, c[3] == nil or c[3].invalid
    if o_gone ~= c_gone then
      local mark, char = o_gone and c or o, o_gone and M.CLOSE or M.OPEN
      local row, col = mark[1], mark[2]
      local ok, text = pcall(api.nvim_buf_get_text, buf, row, col, row, col + W, {})
      if ok and text[1] == char then
        cuts[#cuts + 1] = { row, col }
      end
    end
  end
  table.sort(cuts, function(a, b)
    return a[1] > b[1] or (a[1] == b[1] and a[2] > b[2])
  end)
  for _, cut in ipairs(cuts) do
    api.nvim_buf_call(buf, function()
      pcall(vim.cmd.undojoin)
    end)
    api.nvim_buf_set_text(buf, cut[1], cut[2], cut[1], cut[2] + W, {})
  end
end

local function track(buf, notes)
  api.nvim_buf_clear_namespace(buf, track_ns, 0, -1)
  local t = {}
  for _, n in ipairs(notes) do
    local function mark(pos)
      return api.nvim_buf_set_extmark(buf, track_ns, pos[1] - 1, pos[2], { end_col = pos[2] + W, invalidate = true })
    end
    t[#t + 1] = { mark(n.open), mark(n.close) }
  end
  tracked[buf] = t
  undo_state[buf] = undo_seqs(buf)
end

-- Runs fn (the agent's reload) without keeping notes whole, then takes the
-- buffer's notes as they are
function M.hold(buf, fn)
  holding = true
  local ok, err = pcall(fn)
  holding = false
  M.render(buf, true)
  if not ok then
    error(err, 0)
  end
end

local rendered = {}

-- How the notes look: { row, col, end_row, end_col, group } ranges (rows and
-- byte columns from 0, end exclusive), and the { row, col } before each note
-- where the mascot goes. render draws them as extmarks; rich mode (rich.lua)
-- hands them to render-markdown for the table cells it redraws.
function M.marks(buf)
  local c = M.get(buf)
  local spans, mascots = {}, {}
  local function span(from, to, group)
    if before(from, to) then
      spans[#spans + 1] = { from[1] - 1, from[2], to[1] - 1, to[2], group }
    end
  end
  for _, n in ipairs(c.notes) do
    span(n.open, { n.open[1], n.open[2] + W }, 'DraftBesideNoteBracket')
    span(n.close, { n.close[1], n.close[2] + W }, 'DraftBesideNoteBracket')
    span({ n.open[1], n.open[2] + W }, n.close, 'DraftBesideNote')
    mascots[#mascots + 1] = { n.open[1] - 1, n.open[2] }
  end
  for _, pos in ipairs(c.broken) do
    span(pos, { pos[1], pos[2] + W }, 'DraftBesideNoteBroken')
  end
  return spans, mascots
end

-- Keeps the notes whole after an edit and redraws their extmarks; skipped
-- while the buffer is unchanged since the last render unless forced
function M.render(buf, force)
  buf = buf or d.buf
  if not buf or not api.nvim_buf_is_valid(buf) then
    return
  end
  local tick = api.nvim_buf_get_changedtick(buf)
  if not force and rendered[buf] == tick then
    return
  end
  if rendered[buf] ~= tick and not holding and buf == d.buf and not undone(buf) then
    repair(buf)
  end
  local c = M.get(buf)
  rendered[buf] = c.tick
  track(buf, c.notes)
  api.nvim_buf_clear_namespace(buf, ns, 0, -1)
  local spans, mascots = M.marks(buf)
  for _, s in ipairs(spans) do
    api.nvim_buf_set_extmark(buf, ns, s[1], s[2], { end_row = s[3], end_col = s[4], hl_group = s[5] })
  end
  local virt = #mascots > 0 and M.marker() or nil
  for _, m in ipairs(mascots) do
    api.nvim_buf_set_extmark(buf, ns, m[1], m[2], { virt_text = virt, virt_text_pos = 'inline' })
  end
end

-- Keeps the draft's notes rendered through every change: typing, undo,
-- pastes and the agent's reloads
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
