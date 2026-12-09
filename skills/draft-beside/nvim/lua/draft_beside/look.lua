-- Header, status line, highlighting, spacer line and the Ghostty palette
local d = require('draft_beside.draft')
local kitty = require('draft_beside.kitty')
local agent = require('draft_beside.agent')

local M = {}

-- ── Ghostty palette ────────────────────────────────────────────────────────
-- Hex colour for an xterm-256 index (16 base colours, 6x6x6 cube, grey ramp).
-- The base colours come from Ghostty's current theme, so 24-bit mode keeps the
-- terminal's look; xterm defaults when Ghostty isn't available.
local base16 = { '#000000', '#cd0000', '#00cd00', '#cdcd00', '#0000ee', '#cd00cd', '#00cdcd', '#e5e5e5',
  '#7f7f7f', '#ff0000', '#00ff00', '#ffff00', '#5c5cff', '#ff00ff', '#00ffff', '#ffffff' }

local function load_palette()
  local ghostty = vim.fn.exepath('ghostty')
  if ghostty == '' and (vim.env.GHOSTTY_RESOURCES_DIR or '') ~= '' then
    ghostty = vim.fn.fnamemodify(vim.env.GHOSTTY_RESOURCES_DIR, ':h:h') .. '/MacOS/ghostty'
  end
  if vim.fn.executable(ghostty) == 0 then
    return
  end
  local ok, res = pcall(function()
    return vim.system({ ghostty, '+show-config' }, { text = true }):wait(2000)
  end)
  if not ok or res.code ~= 0 then
    return
  end
  for line in (res.stdout or ''):gmatch('[^\n]+') do
    local n, hex = line:match('^palette = (%d+)=(#%x%x%x%x%x%x)')
    if n and tonumber(n) < 16 then
      base16[tonumber(n) + 1] = hex
    end
  end
end
load_palette()

local function idx2hex(n)
  if n < 16 then
    return base16[n + 1]
  elseif n < 232 then
    local lv = { 0, 95, 135, 175, 215, 255 }
    local i = n - 16
    return ('#%02x%02x%02x'):format(lv[math.floor(i / 36) + 1], lv[math.floor(i / 6) % 6 + 1], lv[i % 6 + 1])
  end
  local g = 8 + 10 * (n - 232)
  return ('#%02x%02x%02x'):format(g, g, g)
end

-- In 24-bit mode Neovim draws highlight groups with their gui colours, which
-- differ from the terminal theme the cterm ones pick up. Copy each group's cterm
-- colours and attributes into its gui ones so the drafts keep their look.
local function cterm_to_gui()
  for name, h in pairs(vim.api.nvim_get_hl(0, {})) do
    if not h.link and (h.ctermfg or h.ctermbg or h.cterm) then
      local new = { ctermfg = h.ctermfg, ctermbg = h.ctermbg, cterm = h.cterm }
      new.fg = h.ctermfg and idx2hex(h.ctermfg) or nil
      new.bg = h.ctermbg and idx2hex(h.ctermbg) or nil
      for attr, on in pairs(h.cterm or {}) do
        new[attr] = on
      end
      vim.api.nvim_set_hl(0, name, new)
    end
  end
end

-- ── destination logo in the header ─────────────────────────────────────────
-- assets/logos holds generic icons; a file with the same name in the data
-- folder's icons/ takes its place, e.g. a service's own icon
local logo_sent = false

function M.send_logo()
  local icon, id = d.icon()
  if not icon then
    return
  end
  local file = d.data .. '/icons/' .. icon
  if vim.fn.filereadable(file) == 0 then
    file = d.root .. '/assets/logos/' .. icon
  end
  if vim.fn.filereadable(file) == 0 then
    return
  end
  logo_sent = kitty.send_image(file, id, 2)
  vim.cmd.redrawtabline()
end

-- ── spacer: a blank virtual line above line 1 separates header and text ────
-- Virtual lines above the first line only show while the window's 'topfill'
-- counts them, so the windows showing line 1 get it set back to 1.
local spacer_ns = vim.api.nvim_create_namespace('draft_beside_spacer')

function M.spacer()
  if not d.valid() then
    return
  end
  local marks = vim.api.nvim_buf_get_extmarks(d.buf, spacer_ns, 0, -1, {})
  local ok = #marks == 1 and marks[1][2] == 0
  if not ok then
    vim.api.nvim_buf_clear_namespace(d.buf, spacer_ns, 0, -1)
    vim.api.nvim_buf_set_extmark(d.buf, spacer_ns, 0, 0, {
      virt_lines = { { { ' ', 'DraftBesideBorder' } } }, virt_lines_above = true, right_gravity = false,
    })
  end
end

-- ── right margin: a blank column, as 'foldcolumn' gives the left ──────────
-- Neovim has no right margin, so a window of width 0 is split off to the
-- right of the draft's; its blank separator is the margin, and wrapping and
-- rich mode's tables fit the draft window's narrower width.
local margin

function M.margin(win)
  vim.o.winminwidth = 0
  vim.opt.fillchars:append({ vert = ' ' })
  local buf = vim.api.nvim_create_buf(false, true)
  vim.bo[buf].modifiable = false
  -- Opened 1 wide, the least nvim_open_win takes
  margin = vim.api.nvim_open_win(buf, false, { split = 'right', win = win, width = 1, focusable = false })
  vim.api.nvim_win_set_width(margin, 0)
  vim.wo[margin].winfixwidth = true
  vim.wo[margin].foldcolumn = '0'
  vim.wo[margin].statusline = ' '
  local group = vim.api.nvim_create_augroup('draft_beside_margin', { clear = true })
  -- A click or a drag on the separator can't move into it or widen it
  vim.api.nvim_create_autocmd('WinEnter', {
    group = group,
    callback = function()
      if vim.api.nvim_get_current_win() == margin and vim.api.nvim_win_is_valid(win) then
        vim.api.nvim_set_current_win(win)
      end
    end,
  })
  vim.api.nvim_create_autocmd({ 'WinResized', 'VimResized' }, {
    group = group,
    callback = function()
      if vim.api.nvim_win_is_valid(margin) and vim.api.nvim_win_get_width(margin) ~= 0 then
        vim.api.nvim_win_set_width(margin, 0)
      end
    end,
  })
end

-- Shows the spacer in windows scrolled to the top
function M.show_spacer(only_cursor_on_first)
  for _, win in ipairs(d.wins()) do
    vim.api.nvim_win_call(win, function()
      local v = vim.fn.winsaveview()
      if v.topline == 1 and v.topfill == 0 and (not only_cursor_on_first or v.lnum == 1) then
        vim.fn.winrestview({ topfill = 1 })
      end
    end)
  end
end

-- ── the agent's colours ────────────────────────────────────────────────────
-- Its boxes' border and title, their text, and the notes to it in the draft
-- (which link to these two)
function M.agent_colors()
  vim.api.nvim_set_hl(0, 'DraftBesideBox', { fg = agent.border })
  vim.api.nvim_set_hl(0, 'DraftBesideBoxText', { fg = agent.text })
end

-- ── buffer look: syntax and highlight groups ───────────────────────────────
function M.setup(buf)
  d.buf = buf
  local dest = d.dest()
  local color = (d.dests[dest] or { '', '#b0b4bc' })[2]
  local rich = require('draft_beside.rich').on
  for _, win in ipairs(d.wins()) do
    -- Line numbers only for docs; messages, comments and emails read as prose
    vim.wo[win].number = dest == 'linear-doc' or dest == 'notion'
    -- Rich mode: a wrapped quote or heading line's later rows hang under its
    -- text, by the width 'formatlistpat' (set below) matches; in Slack's
    -- one-level quotes, by the bar and its space.
    local hang = require('draft_beside.rich').kind() == 'mrkdwn' and 'list:2' or 'list:-1'
    vim.wo[win].breakindentopt = rich and hang or ''
  end
  vim.api.nvim_buf_call(buf, function()
    -- Rich mode: treesitter, whose highlighting render-markdown.nvim conceals
    -- inline markup through
    if rich then
      if vim.bo.filetype ~= 'markdown' then
        vim.bo.filetype = 'markdown'
      end
      -- Wrapped rows hang under the text, clear of the bar rich mode repeats
      -- on them: a quote's by its > markers, a heading's by two characters
      -- (its icon's width), matched after the #s rich mode hides. After the
      -- filetype, whose ftplugin sets a pattern of its own.
      vim.bo.formatlistpat = [[^\s*\(>\s*\)\+\|^#\{1,6}\s\+\zs\S\S]]
      pcall(vim.treesitter.start, buf, 'markdown')
      return
    end
    -- Text mode: Vim's regex syntax, so the custom matches below apply
    pcall(vim.treesitter.stop, buf)
    if d.markdown(dest) then
      if vim.bo.filetype ~= 'markdown' then
        vim.bo.filetype = 'markdown'
        pcall(vim.treesitter.stop, buf)
      end
      vim.bo.syntax = 'markdown'
    else
      vim.cmd('syntax clear')
    end
    vim.cmd([=[
      syntax match DraftBesideUrl #https\?://\S\+#
      syntax match DraftBesideMention /\(^\|[[:space:](]\)\zs@[[:alnum:]._-]\+/
    ]=])
    if dest == 'slack' then
      vim.cmd([=[
        syntax match DraftBesideSlackBold /\*[^* \t]\([^*]*[^* \t]\)\?\*/
        syntax match DraftBesideSlackItalic /\(^\|\s\)\zs_[^_]\+_\ze\($\|\s\|[[:punct:]]\)/
        syntax match DraftBesideSlackStrike /\(^\|[^[:alnum:]]\)\zs\~[^~[:space:]]\([^~]*[^~[:space:]]\)\?\~\([[:alnum:]]\)\@!/
        syntax match DraftBesideSlackCode /`[^`]\+`/
        syntax region DraftBesideSlackPre start=/```/ end=/```/
        syntax match DraftBesideSlackEmoji /:[a-z0-9_+-]\+:/
        syntax match DraftBesideSlackQuote /^>.*/
      ]=])
    elseif dest == 'email' then
      vim.cmd([=[syntax match DraftBesideEmailHeader /\%<6l^\(To\|Cc\|Bcc\|Subject\):.*/]=])
    elseif dest == 'commit' then
      -- Git's conventions: a subject of at most 72 columns, then a blank line
      vim.cmd([=[
        syntax match DraftBesideCommitLong /\%1l\%>72v./
        syntax match DraftBesideCommitLong /\%2l.\+/
      ]=])
    end
  end)
  cterm_to_gui()
  -- Selections: a dim blue background, the text keeps its own colours
  vim.api.nvim_set_hl(0, 'Visual', { bg = '#2f4a63' })
  -- Header and status line are transparent
  vim.cmd('hi DraftBesideHead cterm=bold gui=bold guifg=' .. color .. ' guibg=NONE')
  -- The find box is the editor's own, so it takes the destination's colour
  -- like the header; the agent's boxes keep theirs
  vim.api.nvim_set_hl(0, 'ModelessFindBorder', { fg = color })
  vim.api.nvim_set_hl(0, 'ModelessFindTitle', { fg = color })
  vim.api.nvim_set_hl(0, 'ModelessFindText', { fg = '#e0e2ea' })
  vim.api.nvim_set_hl(0, 'ModelessFindCount', { link = 'DraftBesideHeadDim' })
  vim.api.nvim_set_hl(0, 'ModelessFindCurrent', { fg = '#1c1c1c', bg = color })
  -- The keys popup too
  vim.api.nvim_set_hl(0, 'DraftBesideHelpBorder', { fg = color })
  vim.api.nvim_set_hl(0, 'DraftBesideHelpKey', { fg = color, bold = true })
  local _, id = d.icon(dest)
  if id then
    vim.cmd(('hi DraftBesideLogo cterm=NONE gui=NONE guifg=#%06x guibg=NONE'):format(id))
  end
  vim.cmd([=[
    hi DraftBesideHeadText cterm=NONE gui=NONE guifg=#e0e2ea guibg=NONE
    hi DraftBesideHeadDim cterm=NONE gui=NONE guifg=#7a7f8a guibg=NONE
    hi DraftBesideBorder cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
    hi StatusLine cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
    hi StatusLineNC cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
    hi DraftBesideStatusText cterm=NONE gui=NONE guifg=#7a7f8a guibg=NONE
    hi TabLineFill cterm=NONE gui=NONE guibg=NONE
    hi FoldColumn guibg=NONE
    hi DraftBesideSlackBold cterm=bold gui=bold
    hi DraftBesideSlackItalic cterm=italic gui=italic
    hi DraftBesideSlackStrike cterm=strikethrough gui=strikethrough
    hi DraftBesideSlackCode guifg=#d7af87
    hi link DraftBesideSlackPre DraftBesideSlackCode
    hi DraftBesideSlackEmoji guifg=#767676
    hi DraftBesideSlackQuote guifg=#8a8a8a cterm=italic gui=italic
    hi DraftBesideEmailHeader guifg=#8a8a8a
    hi DraftBesideCommitLong guifg=#ff5f5f
    hi DraftBesideUrl guifg=#87afd7 cterm=underline gui=underline
    hi DraftBesideMention guifg=#87d7ff cterm=bold gui=bold
    hi! link DraftBesideNote DraftBesideBoxText
    hi DraftBesideNoteBroken cterm=bold gui=bold guifg=#ff5f5f guibg=NONE
    hi! link DraftBesideNoteBracket DraftBesideBox
    " Rich mode (render-markdown.nvim on treesitter's highlighting), in
    " colours apart from the agents' own
    hi @markup.heading cterm=bold gui=bold guifg=#e0e2ea
    hi @markup.heading.4 cterm=NONE gui=NONE guifg=#c8ccd4
    hi! link @markup.heading.5 @markup.heading.4
    hi! link @markup.heading.6 @markup.heading.4
    hi @markup.strong cterm=bold gui=bold
    hi @markup.italic cterm=italic gui=italic
    hi @markup.strikethrough cterm=strikethrough gui=strikethrough
    hi @markup.raw guifg=#d7af87
    hi @markup.raw.block guifg=#c8ccd4
    hi @markup.link guifg=#87afd7
    hi @markup.link.label guifg=#87afd7 cterm=underline gui=underline
    hi @markup.link.url guifg=#87afd7 cterm=underline gui=underline
    hi @markup.list guifg=#b0b4bc
    hi @markup.quote guifg=#9a9fab cterm=italic gui=italic
    hi @punctuation.special guifg=#7a7f8a
    hi! link RenderMarkdownH1 RenderMarkdownHeadingRule
    hi! link RenderMarkdownH2 RenderMarkdownHeadingRule
    hi RenderMarkdownH3 cterm=bold gui=bold guifg=#8ec07c
    hi RenderMarkdownH4 cterm=bold gui=bold guifg=#7a7f8e
    hi! link RenderMarkdownH5 RenderMarkdownH4
    hi! link RenderMarkdownH6 RenderMarkdownH4
    hi RenderMarkdownCode guibg=#23252c
    hi RenderMarkdownCodeInline guifg=#d7af87 guibg=#2a2c34
    hi RenderMarkdownCodeInfo guifg=#7a7f8a
    hi RenderMarkdownBullet guifg=#b0b4bc
    hi RenderMarkdownDash guifg=#87afd7
    hi RenderMarkdownQuote guifg=#5a5f6a
    hi RenderMarkdownLink guifg=#87afd7
    hi RenderMarkdownHeadingRule guifg=#7a7f8e
    hi RenderMarkdownTableHead guifg=#7a7f8e
    hi RenderMarkdownTableRow guifg=#7a7f8e
    hi RenderMarkdownUnchecked guifg=#7a7f8a
    hi RenderMarkdownChecked guifg=#8ec07c
  ]=])
  M.agent_colors()
  M.spacer()
  M.show_spacer(false)
  require('draft_beside.notes').attach(buf)
end

-- ── header (tabline) and status line ───────────────────────────────────────
local function esc(s)
  return (s:gsub('%%', '%%%%'))
end

function M.header()
  local dest = d.dest()
  local rest = d.name():sub(#dest + 2)
  local target = vim.trim(rest:match('^[^(]*') or '')
  local gist = rest:match('%((.*)%)') or ''
  local label = (d.dests[dest] or { dest:upper() })[1]
  local icon = logo_sent and ('%#DraftBesideLogo#' .. kitty.cells(2) .. '%#DraftBesideHead# ') or '✎ '
  local dot = '%#DraftBesideHeadDim# · '
  local parts = {}
  for _, p in ipairs({ target, gist }) do
    if p ~= '' then
      parts[#parts + 1] = esc(p)
    end
  end
  local text = #parts == 2 and ('%#DraftBesideHeadText#' .. parts[1] .. dot .. parts[2])
    or ('%#DraftBesideHeadText#' .. table.concat(parts, ' '))
  -- On the right, the format rich mode shows: markdown or mrkdwn
  local rich = require('draft_beside.rich')
  return '%#DraftBesideHead# ' .. icon .. label .. (#parts == 0 and '' or dot .. text)
    .. '%<%=%#DraftBesideHead#' .. (rich.on and rich.kind() .. ' ' or '')
end

function M.status()
  local chars = 0
  if d.valid() then
    chars = vim.fn.strchars(table.concat(vim.api.nvim_buf_get_lines(d.buf, 0, -1, false), '\n'))
  end
  -- The keys themselves are in the Ctrl+Shift+? popup. The hint to it comes
  -- first: on a narrow window the count goes, then the hint gets shorter.
  local width = vim.api.nvim_win_get_width(vim.g.statusline_winid or 0)
  local hint
  for _, h in ipairs({ ' Ctrl+Shift+? Show keybinds ', ' Ctrl+Shift+? keybinds ' }) do
    -- A border character at each end, and a couple of the fill beside it
    if not hint and width >= vim.fn.strdisplaywidth(h) + 4 then
      hint = h
    end
  end
  local hint_fits = hint ~= nil
  local count = ' ' .. chars .. ' chars '
  local count_fits = width >= vim.fn.strdisplaywidth(count) + (hint and vim.fn.strdisplaywidth(hint) or 0) + 6
  -- The fill between the parts is the 'stl' fillchar, so the line reads as a border
  return '─' .. (count_fits and ('%#DraftBesideStatusText#' .. count .. '%#StatusLine#') or '') .. '%='
    .. (hint_fits and ('%#DraftBesideStatusText#' .. hint .. '%#StatusLine#─') or '')
end

return M
