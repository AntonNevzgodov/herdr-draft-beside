-- Rich mode: the draft's own window shows its text formatted, so scroll and
-- cursor stay where they are; text mode shows the plain text. Markdown and
-- Slack (mrkdwn) drafts open in rich mode; Ctrl+T switches modes.
--
-- render-markdown.nvim draws it. The plugin is vendored (nvim/vendor, see
-- VENDORED.md there): the config below and the colours in look.lua use its
-- option and highlight names, and we changed it in a few places (listed in
-- VENDORED.md) for the draft's ⟦notes⟧, mentions and lists. Slack's mrkdwn
-- is Markdown except that *text* is bold, not italic:
-- queries/markdown_inline/highlights.scm tells *text* from _text_, and a
-- Slack draft's window styles them through its own highlight namespace.
local d = require('draft_beside.draft')
local notes = require('draft_beside.notes')

local M = {}

M.on = false
local plugin

-- n as a, b, … z, aa, ab, …
local function letters(n)
  local out = ''
  while n > 0 do
    n = n - 1
    out = string.char(97 + n % 26) .. out
    n = math.floor(n / 26)
  end
  return out
end

-- n in lowercase roman numerals
local function roman(n)
  local out = ''
  for _, step in ipairs({ { 1000, 'm' }, { 900, 'cm' }, { 500, 'd' }, { 400, 'cd' }, { 100, 'c' }, { 90, 'xc' },
    { 50, 'l' }, { 40, 'xl' }, { 10, 'x' }, { 9, 'ix' }, { 5, 'v' }, { 4, 'iv' }, { 1, 'i' } }) do
    while n >= step[1] do
      out, n = out .. step[2], n - step[1]
    end
  end
  return out
end

-- Nested lists as in Slack: labels by depth, whichever kind of list holds
-- them (bullets ● ○ ■, numbers 1. a. i.), and the item text at a fixed
-- column per depth (3, 7, 11, …), however the source indents it. An item
-- keeps a number of its own (a list starting at 3), else counts from the
-- list's start.
local function ordered_label(ctx)
  local own = tonumber(ctx.value:match('%d+')) or 0
  local n = own > 1 and own or ctx.index
  local style = (ctx.level - 1) % 3
  return (style == 0 and tostring(n) or style == 1 and letters(n) or roman(n)) .. '. '
end

-- The width an item's label takes: the label drawn, or the source marker
-- under it when that is wider ("10. " under "j. ")
local function label_width(ctx)
  local drawn = ctx.value:match('^%s*%d') and #ordered_label(ctx) or 2
  return math.max(drawn, #vim.trim(ctx.value) + 1)
end

-- Neovim repaints only the rows it believes changed, and when concealed
-- lines and the virtual lines over them move, as a scroll or a render does,
-- it misses some and leaves rows of the earlier view on screen. The draft's
-- window is repainted whole after either.
local function repaint(win)
  vim.schedule(function()
    if M.on and vim.api.nvim_win_is_valid(win) and vim.api.nvim_win_get_buf(win) == d.buf then
      vim.api.nvim__redraw({ win = win, valid = false })
    end
  end)
end

vim.api.nvim_create_autocmd('WinScrolled', {
  group = vim.api.nvim_create_augroup('draft_beside.rich.repaint', {}),
  callback = function()
    for id in pairs(vim.v.event) do
      local win = tonumber(id)
      if win then
        repaint(win)
      end
    end
  end,
})

local CONFIG = {
  -- Rendering only where M.set turns it on
  enabled = false,
  on = {
    render = function(ctx)
      repaint(ctx.win)
    end,
  },
  -- Every mode: the modeless editor types in Insert mode
  render_modes = true,
  file_types = { 'markdown' },
  -- Neovim ships no parsers for these
  latex = { enabled = false },
  html = { enabled = false },
  yaml = { enabled = false },
  -- The draft window has no sign column; one would shift the text
  sign = { enabled = false },
  -- Levels told apart by lines and weight, not colour alone: h1 and h2 in a
  -- bar joined to a rule under them (heavy, thin), a bar before h3 and the
  -- rest, h3 bold
  heading = {
    icons = { '┃ ', '│ ', '▍ ', '▍ ', '▍ ', '▍ ' },
    position = 'inline',
    -- The bar on every row of a wrapped heading; look.setup hangs those rows
    -- under its text
    repeat_linebreak = true,
    backgrounds = {},
    border = { true, true, false },
    -- A line of its own, keeping the blank line under the heading
    border_virtual = true,
    above = '',
    below = { '━', '─' },
    below_start = { '┗', '└', '' },
    border_highlight = 'RenderMarkdownHeadingRule',
  },
  code = {
    width = 'block',
    left_pad = 1,
    right_pad = 2,
    min_width = 40,
    border = 'thin',
    position = 'right',
    language_icon = false,
    inline_pad = 1,
  },
  quote = {
    icon = '▎',
    -- The bar on every row of a wrapped quote line; look.setup hangs those
    -- rows under the quote's text so the bar doesn't cover their first letter
    repeat_linebreak = true,
    -- Slack shows a quote nested in another as part of it
    flat = function()
      return M.kind() == 'mrkdwn'
    end,
  },
  pipe_table = {
    -- A line between body rows, which tell wrapped rows apart
    grid = true,
    -- The delimiter row stays a plain line; centred or right-aligned text
    -- already shows its alignment
    alignment_indicator = '─',
  },
  bullet = {
    icons = { '●', '○', '■' },
    ordered_icons = ordered_label,
    left_pad = function(ctx)
      return math.max(0, 3 + 4 * (ctx.level - 1) - ctx.column - label_width(ctx))
    end,
  },
}

-- A Slack draft's window: *bold* and _italic_ (the query's captures) with
-- Markdown's italic off, and Slack's blue for mentions, channels and links
local mrkdwn_ns = vim.api.nvim_create_namespace('draft_beside_mrkdwn')
vim.api.nvim_set_hl(mrkdwn_ns, '@markup.italic', { italic = false })
vim.api.nvim_set_hl(mrkdwn_ns, '@mrkdwn.bold', { bold = true })
vim.api.nvim_set_hl(mrkdwn_ns, '@mrkdwn.italic', { italic = true })
vim.api.nvim_set_hl(mrkdwn_ns, 'DraftBesideMention', { fg = '#1d9bd1', bg = '#1b2b36' })
vim.api.nvim_set_hl(mrkdwn_ns, 'DraftBesideUrl', { fg = '#1d9bd1', underline = true })

-- ── strikethrough: only where Slack or GitHub would strike ─────────────────
-- The markdown_inline parser takes a ~ after a space as a closing delimiter,
-- so "~3 and ~4 hours, ~5" reads as struck through from "~4" to "~5". A
-- strike is real only when its text neither starts nor ends with a space;
-- in Slack it also stays on one line and its ~s don't touch a letter or
-- digit outside it ("a~b~c" is plain text there).
function M.strikes(buf, node)
  local row, from, erow, to = node:range()
  local text = vim.treesitter.get_node_text(node, buf)
  local open, close = #text:match('^~*'), #text:match('~*$')
  local first, last = text:sub(open + 1, open + 1), text:sub(-close - 1, -close - 1)
  if first == '' or first:match('%s') or last:match('%s') then
    return false
  end
  if M.kind() ~= 'mrkdwn' then
    return true
  end
  if row ~= erow then
    return false
  end
  local line = vim.api.nvim_buf_get_lines(buf, row, row + 1, false)[1] or ''
  return not line:sub(from, from):match('%w') and not line:sub(to + 1, to + 1):match('%w')
end

-- A strikethrough, or a delimiter of one, that isn't a real strike: drawn as
-- plain text with its ~s showing
local function false_strike(buf, node)
  if node:type() == 'emphasis_delimiter' then
    node = node:parent()
  end
  return node ~= nil and node:type() == 'strikethrough' and not M.strikes(buf, node)
end

vim.treesitter.query.add_predicate('draft-beside-styled?', function(match, _, buf, pred)
  for _, node in ipairs(match[pred[2]] or {}) do
    if false_strike(buf, node) then
      return false
    end
  end
  return true
end, { force = true })

-- Neovim's own markdown_inline highlights with that predicate on the
-- strikethrough and on the delimiters it conceals; left as they are if the
-- query's text doesn't have those patterns.
--
-- And links shown in full, URL and brackets, after the link icon: Neovim
-- wraps a line by its text with hidden characters counted, so hidden URLs
-- would cut the line's rows short. The query's hiding of the brackets and
-- URLs of links and images is dropped.
local function inline_query()
  local parts = {}
  for _, file in ipairs(vim.treesitter.query.get_files('markdown_inline', 'highlights')) do
    local f = io.open(file)
    if f then
      parts[#parts + 1] = f:read('*a')
      f:close()
    end
  end
  local text, strikes = table.concat(parts, '\n'):gsub('%(strikethrough%) @markup%.strikethrough',
    '((strikethrough) @markup.strikethrough (#draft-beside-styled? @markup.strikethrough))')
  local concealed
  text, concealed = text:gsub('(%(emphasis_delimiter%)%s*%]%s*@conceal)', '%1 (#draft-beside-styled? @conceal)')
  if strikes ~= 1 or concealed ~= 1 then
    text = table.concat(parts, '\n')
  end
  local links
  text, links = text:gsub('(@markup%.link)%s*%(#set! conceal ""%)', '%1')
  if strikes + concealed + links > 0 then
    vim.treesitter.query.set('markdown_inline', 'highlights', text)
  end
end
inline_query()

-- ── tokens: URLs, mentions, channels, emoji names ──────────────────────────
-- Text mode colours them with regex syntax (look.lua), which rich mode turns
-- off; here they are found again, outside code.
local CODE = { code_span = true, fenced_code_block = true, indented_code_block = true }

local function in_code(buf, row, col)
  for _, injections in ipairs({ true, false }) do
    local node = vim.treesitter.get_node({ bufnr = buf, pos = { row, col }, ignore_injections = injections })
    while node do
      if CODE[node:type()] then
        return true
      end
      node = node:parent()
    end
  end
  return false
end

-- A line's tokens as { from, to, group } (byte columns from 0, end exclusive)
function M.tokens(buf, row, line, mrkdwn)
  local found = {}
  local function add(from, to, group)
    if not in_code(buf, row, from) then
      found[#found + 1] = { from, to, group }
    end
  end
  -- @mention and #channel start a word
  local function word(from)
    return from == 1 or line:sub(from - 1, from - 1):match('[%s(]') ~= nil
  end
  for from, url in line:gmatch('()(https?://%S+)') do
    add(from - 1, from - 1 + #url:gsub('[.,;:!?)]+$', ''), 'DraftBesideUrl')
  end
  for from, to in line:gmatch('()@[%w._-]+()') do
    if word(from) then
      add(from - 1, to - 1, 'DraftBesideMention')
    end
  end
  if mrkdwn then
    for from, to in line:gmatch('()#[%w._-]+()') do
      if word(from) then
        add(from - 1, to - 1, 'DraftBesideMention')
      end
    end
    for from, to in line:gmatch('():[%l%d_+-]+:()') do
      add(from - 1, to - 1, 'DraftBesideSlackEmoji')
    end
  end
  return found
end

local tokens_ns = vim.api.nvim_create_namespace('draft_beside_tokens')
vim.api.nvim_set_decoration_provider(tokens_ns, {
  on_win = function(_, _, buf)
    return M.on and buf == d.buf
  end,
  on_line = function(_, _, buf, row)
    local line = vim.api.nvim_buf_get_lines(buf, row, row + 1, false)[1]
    for _, t in ipairs(M.tokens(buf, row, line, M.kind() == 'mrkdwn')) do
      vim.api.nvim_buf_set_extmark(buf, tokens_ns, row, t[1],
        { end_col = t[2], hl_group = t[3], priority = 150, ephemeral = true })
    end
  end,
})

-- ── render-markdown's hooks (our changes, see VENDORED.md) ─────────────────
-- A table row too wide for the window is redrawn from the plugin's own list
-- of highlights and inline marks; these add the tokens and the ⟦notes⟧ with
-- their mascots to it.
local function extra_highlights(buf, add)
  if buf ~= d.buf then
    return
  end
  local mrkdwn = M.kind() == 'mrkdwn'
  for row, line in ipairs(vim.api.nvim_buf_get_lines(buf, 0, -1, false)) do
    for _, t in ipairs(M.tokens(buf, row - 1, line, mrkdwn)) do
      add(row - 1, t[1], t[2], t[3])
    end
  end
  -- The notes' ranges, split by line as the plugin takes them
  for _, s in ipairs((notes.marks(buf))) do
    for row = s[1], s[3] do
      local from = row == s[1] and s[2] or 0
      local to = row == s[3] and s[4] or #vim.api.nvim_buf_get_lines(buf, row, row + 1, false)[1]
      add(row, from, to, s[5])
    end
  end
end

local function note_mascots(buf, add)
  if buf ~= d.buf then
    return
  end
  local _, mascots = notes.marks(buf)
  local mascot = #mascots > 0 and notes.marker()
  for _, m in ipairs(mascots) do
    add(m[1], m[2], mascot)
  end
end

-- Loads the plugin once. Its plugin/ file attaches to the current buffer, so
-- it runs from the draft's.
local function load()
  if plugin then
    return plugin
  end
  vim.opt.runtimepath:append(d.root .. '/nvim/vendor/render-markdown.nvim')
  vim.g.render_markdown_config = CONFIG
  local ok, err = pcall(vim.api.nvim_buf_call, d.buf, function()
    vim.cmd.runtime('plugin/render-markdown.lua')
  end)
  if not ok then
    d.warn('Rich mode failed to load: ' .. tostring(err))
    return nil
  end
  plugin = require('render-markdown')
  require('render-markdown.request.highlights').extra = extra_highlights
  require('render-markdown.request.inline').extra = note_mascots
  return plugin
end

-- The draft's format in rich mode: 'markdown', 'mrkdwn' (Slack), or nil for
-- drafts that only have text mode. The header shows it while rich mode is on.
function M.kind()
  if d.markdown() then
    return 'markdown'
  elseif d.dest() == 'slack' then
    return 'mrkdwn'
  end
end

-- look.setup switches the buffer between treesitter (rich mode) and Vim's
-- regex syntax (text mode) by M.on
function M.set(on)
  local kind = M.kind()
  if not kind or not load() then
    return
  end
  M.on = on
  require('draft_beside.look').setup(d.buf)
  vim.api.nvim_buf_call(d.buf, function()
    plugin.set_buf(on)
  end)
  local ns = on and kind == 'mrkdwn' and mrkdwn_ns or 0
  for _, win in ipairs(d.wins()) do
    vim.api.nvim_win_set_hl_ns(win, ns)
  end
  vim.cmd.redrawtabline()
end

function M.start()
  if M.kind() then
    M.set(true)
  end
end

-- Draws rich mode again, e.g. with another agent's mascot before its notes
function M.refresh()
  if M.on and plugin and d.valid() then
    plugin.render({ buf = d.buf })
  end
end

-- ── clicks on redrawn rows ──────────────────────────────────────────────────
-- A line wrapped by what it shows and a table row wider than the window are
-- drawn as virtual lines above the next line. Neovim puts a click on them on
-- that next line; these put it on the text the click hit.

local function squeeze(s)
  return (s:gsub('%s', ''))
end

-- The source position, {row (1-based), byte col}, under the mouse when it is
-- on a redrawn row, else nil
function M.mouse_target()
  if not (M.on and plugin) then
    return nil
  end
  local pos = vim.fn.getmousepos()
  local win = pos.winid
  if win == 0 or pos.line == 0 or not vim.api.nvim_win_is_valid(win) or vim.api.nvim_win_get_buf(win) ~= d.buf then
    return nil
  end
  local group
  for _, g in ipairs(require('render-markdown.lib.replacements').shown[d.buf] or {}) do
    if g.next_row == pos.line - 1 then
      group = g
      break
    end
  end
  if not (group and group.sources) then
    return nil
  end
  -- Above its line's first row, the click is on a virtual line
  local info = vim.fn.getwininfo(win)[1]
  local text_row = vim.fn.screenpos(win, pos.line, 1).row
  if text_row ~= 0 and pos.screenrow >= text_row then
    return nil
  end
  -- Which of the lines: they are the filler over the line fill_row, so
  -- counted from the window's top, past the rows of the lines before it and
  -- the filler scrolled off over the first
  local view = vim.api.nvim_win_call(win, vim.fn.winsaveview)
  local function height(first, last)
    return vim.api.nvim_win_text_height(win, { start_row = first - 1, end_row = last - 1 })
  end
  local fill_line = group.fill_row + 1
  if fill_line < view.topline then
    return nil
  end
  local hidden_fill = height(view.topline, view.topline).fill - view.topfill
  local before = -hidden_fill
  if fill_line > view.topline then
    before = height(view.topline, fill_line - 1).all - hidden_fill
  end
  local lines = group.opts.virt_lines
  -- other virtual lines over that line come before the group's
  local others = height(fill_line, fill_line).fill - #lines
  local guess = pos.winrow - before - others
  -- The row's text picks among the lines, the nearest to the guess when
  -- several show it
  local cells = {}
  for c = info.wincol, info.wincol + info.width - 1 do
    cells[#cells + 1] = vim.fn.screenstring(pos.screenrow, c)
  end
  local shown = squeeze(table.concat(cells))
  local best
  for i, line in ipairs(lines) do
    local text = {}
    for _, chunk in ipairs(line) do
      text[#text + 1] = chunk[1]
    end
    if squeeze(table.concat(text)) == shown and (not best or math.abs(i - guess) < math.abs(best - guess)) then
      best = i
    end
  end
  local source = group.sources[best or guess]
  if not source then
    return nil
  end
  local x = pos.wincol - 1 - (group.opts.virt_lines_leftcol and 0 or info.textoff) - source.offset
  local col = source.units[1] and source.units[1].col or source.stop
  if x >= 0 then
    col = source.stop
    local at = 0
    for _, unit in ipairs(source.units) do
      if x < at + unit.width then
        col = unit.col
        break
      end
      at = at + unit.width
    end
  end
  return { source.row + 1, col }
end

local pending, move_to_target
-- The keys for a mouse key: the key, then the cursor moved to what it hit
-- on a redrawn row
function M.mouse_keys(key)
  local target = M.mouse_target()
  if not target then
    return key
  end
  local win = vim.fn.getmousepos().winid
  pending = { win = win, pos = target, view = vim.api.nvim_win_call(win, vim.fn.winsaveview) }
  -- Neovim scrolls to the line it puts the click on, off screen when the
  -- rows fill the window, and to the hidden line they show: rich mode draws
  -- that line as itself at once, and the view stays put
  move_to_target = move_to_target or require('modeless').cmd(function()
    local p = pending
    pending = nil
    if not (p and vim.api.nvim_win_is_valid(p.win)) then
      return
    end
    pcall(vim.api.nvim_win_set_cursor, p.win, p.pos)
    require('render-markdown.core.ui').update_now(d.buf, p.win)
    vim.api.nvim_win_call(p.win, function()
      vim.fn.winrestview({ topline = p.view.topline, topfill = p.view.topfill })
    end)
  end)
  return key .. move_to_target
end

function M.toggle()
  if not M.kind() then
    d.warn('Rich mode is for Markdown and Slack drafts')
    return
  end
  M.set(not M.on)
end

return M
