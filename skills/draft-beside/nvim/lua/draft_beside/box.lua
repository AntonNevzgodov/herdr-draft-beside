-- The agent's box, bottom right, in its colours and titled with its name
-- ("Claude", "Codex"): working line, replies, notices and the request input
-- all use it. Each box is a floating window; its title holds the agent's
-- mascot, kitty placeholder cells that step through a sprite sheet's rows on a
-- timer.
local d = require('draft_beside.draft')
local kitty = require('draft_beside.kitty')
local agent = require('draft_beside.agent')

local M = {}

local ns = vim.api.nvim_create_namespace('draft_beside_box')
local BORDER = { '╭', '─', '╮', '│', '╯', '─', '╰', '│' }

-- ── mascot frames ──────────────────────────────────────────────────────────
-- mascot/<agent kind>/sheets.json in the data folder lists each state's sprite
-- sheet (its frames stacked, one cell row each), frame count and delays (ms),
-- built by scripts/build-mascot.py. Every sheet is sent once as an image with
-- its own id and highlight group; a frame is one row of it. herdr hands the
-- terminal an image once and then only moves the row shown, whereas a change
-- of image makes it delete one image and send another, which the terminal can
-- show as a blink. Each agent's ids start at its profile's mascot_image_id, so
-- drafts beside different agents in one terminal never replace each other's
-- images. A sheet taller than kitty.MAX_ROWS frames isn't shown.
local mascot = {}
local mascot_cols = 0

-- Loads the current agent's mascot in place of any other; none for an agent
-- without one
function M.mascot_load()
  mascot, mascot_cols = {}, 0
  if agent.kind == '' or not agent.mascot_image_id then
    return
  end
  local dir = d.data .. '/mascot/' .. agent.kind .. '/'
  local f = dir .. 'sheets.json'
  if vim.fn.filereadable(f) == 0 then
    return
  end
  local ok, states = pcall(vim.json.decode, table.concat(vim.fn.readfile(f), ''))
  if not ok or type(states) ~= 'table' then
    return
  end
  local id = agent.mascot_image_id
  -- In a fixed order, so every draft gives each sheet the same id
  local names = vim.tbl_keys(states)
  table.sort(names)
  for _, state in ipairs(names) do
    local m = states[state]
    local cols, rows = m.cols or 2, tonumber(m.frames) or 0
    if type(m.sheet) == 'string' and rows > 0 and rows <= kitty.MAX_ROWS
      and kitty.send_image(dir .. m.sheet, id, cols, rows) then
      vim.api.nvim_set_hl(0, ('DraftBesideMascot%x'):format(id), { fg = ('#%06x'):format(id) })
      mascot[state] = { id = id, rows = rows, delays = m.delays or {}, cols = cols }
      mascot_cols = cols
    end
    id = id + 1
  end
end

-- A state's first frame (row 0 of its sheet): the sheet's image id and width
-- in cells, nil without one
function M.mascot_still(state)
  local m = mascot[state]
  return m and { id = m.id, cols = m.cols } or nil
end

-- " [mascot] Claude " plus an optional subtitle: " Claude · 3:5-12 "
local function title(b)
  local m = mascot[b.state]
  local tail = { { ' ' .. agent.name .. (b.subtitle and (' · ' .. b.subtitle) or '') .. ' ' } }
  local head
  if mascot_cols == 0 then
    head = {}
  elseif not m then
    head = { { ' ' .. string.rep(' ', mascot_cols) } }
  else
    head = { { ' ' }, { kitty.cells(m.cols, b.frame % m.rows), ('DraftBesideMascot%x'):format(m.id) } }
  end
  return vim.list_extend(head, tail)
end

local function title_width(b)
  local sub = b and b.subtitle and (vim.fn.strdisplaywidth(b.subtitle) + 3) or 0
  return vim.fn.strdisplaywidth(agent.name) + 2 + sub + (mascot_cols > 0 and mascot_cols + 1 or 0)
end

local function valid(b)
  return b and not b.closed and b.win and vim.api.nvim_win_is_valid(b.win)
end
M.valid = valid

-- One frame now, the next after its delay; a still image needs no timer
local function tick(b, gen)
  if not valid(b) or b.gen ~= gen then
    return
  end
  local m = mascot[b.state]
  pcall(vim.api.nvim_win_set_config, b.win, { title = title(b), title_pos = 'left' })
  if not m or m.rows < 2 then
    return
  end
  local k = b.frame % m.rows + 1
  b.frame = b.frame + 1
  vim.defer_fn(function()
    tick(b, gen)
  end, m.delays[k] or 100)
end

function M.set_state(b, state)
  if not valid(b) or b.state == state then
    return
  end
  b.state, b.frame, b.gen = state, 0, b.gen + 1
  tick(b, b.gen)
end

-- ── placement ──────────────────────────────────────────────────────────────
local function place(b)
  return {
    relative = 'editor', anchor = 'SE', row = vim.o.lines - 2, col = vim.o.columns - 1,
    width = math.max(b.width, title_width(b) + 1), height = math.max(1, b.height),
  }
end

function M.max_width()
  return math.min(72, vim.o.columns - 8)
end

function M.reposition(b)
  if valid(b) then
    vim.api.nvim_win_set_config(b.win, place(b))
  end
end

-- Opens a box. spec: buf (own buffer, for the input box) or lines (see
-- render), state (mascot), subtitle (text after "Claude · " in the title),
-- zindex, minwidth, enter, focusable
function M.open(spec)
  local b = { state = spec.state, frame = 0, gen = 0, width = spec.width or 1, height = spec.height or 1,
    subtitle = spec.subtitle }
  b.buf = spec.buf or vim.api.nvim_create_buf(false, true)
  local cfg = place(b)
  cfg.border = BORDER
  cfg.title = title(b)
  cfg.title_pos = 'left'
  cfg.style = 'minimal'
  cfg.zindex = spec.zindex or 50
  cfg.focusable = spec.focusable or false
  cfg.noautocmd = not spec.enter
  b.win = vim.api.nvim_open_win(b.buf, spec.enter or false, cfg)
  vim.wo[b.win].winhighlight = 'NormalFloat:DraftBesideBoxText,FloatBorder:DraftBesideBox,FloatTitle:DraftBesideBox'
  vim.wo[b.win].wrap = spec.buf ~= nil
  if spec.lines then
    M.render(b, spec.lines, spec.minwidth)
  end
  b.gen = 1
  tick(b, b.gen)
  return b
end

function M.close(b)
  if not b or b.closed then
    return
  end
  b.closed = true
  if b.win and vim.api.nvim_win_is_valid(b.win) then
    pcall(vim.api.nvim_win_close, b.win, true)
  end
  if b.buf and vim.api.nvim_buf_is_valid(b.buf) then
    pcall(vim.api.nvim_buf_delete, b.buf, { force = true })
  end
end

function M.resize(b, width, height)
  if not valid(b) then
    return
  end
  if b.width ~= width or b.height ~= height then
    b.width, b.height = width, height
    vim.api.nvim_win_set_config(b.win, place(b))
  end
end

-- ── content ────────────────────────────────────────────────────────────────
-- Word-wraps a plain string to the given display width
local function wrap(text, width)
  local out, line = {}, ''
  for word in text:gmatch('%S+') do
    while vim.fn.strdisplaywidth(word) > width do
      if line ~= '' then
        out[#out + 1] = line
        line = ''
      end
      local head = vim.fn.strcharpart(word, 0, width)
      out[#out + 1] = head
      word = vim.fn.strcharpart(word, vim.fn.strchars(head))
    end
    if line == '' then
      line = word
    elseif vim.fn.strdisplaywidth(line .. ' ' .. word) <= width then
      line = line .. ' ' .. word
    else
      out[#out + 1] = line
      line = word
    end
  end
  if line ~= '' or #out == 0 then
    out[#out + 1] = line
  end
  return out
end

-- lines: each a plain string (box text colour, wrapped to the box) or a list
-- of {text, highlight} chunks. One column of padding on either side.
function M.render(b, lines, minwidth)
  if not valid(b) then
    return
  end
  local maxw = M.max_width()
  local rows = {}
  for _, l in ipairs(lines) do
    if type(l) == 'string' then
      for _, w in ipairs(wrap(l, maxw)) do
        rows[#rows + 1] = { { w } }
      end
    else
      rows[#rows + 1] = l
    end
  end
  local width = minwidth or 0
  local text, marks = {}, {}
  for i, chunks in ipairs(rows) do
    local s = ' '
    for _, c in ipairs(chunks) do
      if c[2] then
        marks[#marks + 1] = { i - 1, #s, #s + #c[1], c[2] }
      end
      s = s .. c[1]
    end
    width = math.max(width, vim.fn.strdisplaywidth(s) - 1)
    text[i] = s
  end
  vim.api.nvim_buf_set_lines(b.buf, 0, -1, false, text)
  vim.api.nvim_buf_clear_namespace(b.buf, ns, 0, -1)
  for _, m in ipairs(marks) do
    vim.api.nvim_buf_set_extmark(b.buf, ns, m[1], m[2], { end_col = m[3], hl_group = m[4] })
  end
  M.resize(b, width + 2, #text)
end

return M
