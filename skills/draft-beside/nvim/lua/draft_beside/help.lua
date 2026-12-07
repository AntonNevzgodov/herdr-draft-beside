-- The keybinds popup (Ctrl+Shift+?): the draft's keys in a box over the
-- editor, framed in the destination's colour like the header. A table: keys
-- on the left, descriptions on the right, wrapped to the room there is (on a
-- narrow pane, under their keys). It is
-- laid out again and recentred whenever the editor resizes. The next typed
-- key closes it and then does its usual job; Ctrl+Shift+? again just closes it.
local d = require('draft_beside.draft')
local agent = require('draft_beside.agent')

local M = {}

local ns = vim.api.nvim_create_namespace('draft_beside_help')
local key_ns = vim.api.nvim_create_namespace('draft_beside_help_key')
local group = vim.api.nvim_create_augroup('draft_beside_help', { clear = true })
local BORDER = { '╭', '─', '╮', '│', '╯', '─', '╰', '│' }
local KEEP_OPEN = { ['<CursorHold>'] = true, ['<FocusGained>'] = true, ['<FocusLost>'] = true,
  ['<Ignore>'] = true, ['<MouseMove>'] = true }
-- Columns between the keys and their descriptions
local GAP = 3
-- The narrowest the description column gets; narrower than that, each
-- description goes under its key instead
local MIN_DESC = 16
-- How far a description under its key is indented
local UNDER = 2

local win, buf

-- { key, what it does }, for this draft and agent
function M.entries()
  local name = agent.name
  local list = {
    { 'Ctrl+Enter', 'ask ' .. name .. ' about the selection, or a note on the draft' },
    { 'Ctrl+Shift+Enter', 'note to ' .. name .. ' (wraps a selection)' },
    { 'Ctrl+R', name .. "'s last reply" },
    { 'Ctrl+S', 'ask ' .. name .. ' to look at your edits' },
  }
  if require('draft_beside.rich').kind() then
    list[#list + 1] = { 'Ctrl+T', 'rich or text mode' }
  end
  vim.list_extend(list, {
    { 'Ctrl+Z / Ctrl+Shift+Z', 'undo / redo, ' .. name .. "'s edits too" },
    { 'Ctrl+F', 'find' },
    { 'Ctrl+Q', 'close the draft' },
    { 'Ctrl+Shift+?', 'show keybinds' },
  })
  return list
end

-- Word-wraps text to width display columns; a word longer than that is split
local function wrap(text, width)
  local out, line = {}, ''
  for word in text:gmatch('%S+') do
    while vim.fn.strdisplaywidth(word) > width do
      if line ~= '' then
        out[#out + 1] = line
        line = ''
      end
      out[#out + 1] = vim.fn.strcharpart(word, 0, width)
      word = vim.fn.strcharpart(word, width)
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
  out[#out + 1] = line
  return out
end

-- The table for an editor columns wide: its lines, the key spans to colour
-- ({ row, end column }), and its width inside the border
function M.layout(columns)
  local list = M.entries()
  local keyw, descw = 0, 0
  for _, e in ipairs(list) do
    keyw = math.max(keyw, vim.fn.strdisplaywidth(e[1]))
    descw = math.max(descw, vim.fn.strdisplaywidth(e[2]))
  end
  -- One column of padding each side, a border each side, a column of margin
  -- each side of the box
  local inner = columns - 6
  local lines, keys = {}, {}
  if inner - keyw - GAP >= MIN_DESC then
    descw = math.min(descw, inner - keyw - GAP)
    local indent = string.rep(' ', keyw + GAP)
    for _, e in ipairs(list) do
      local key = e[1] .. string.rep(' ', keyw - vim.fn.strdisplaywidth(e[1]) + GAP)
      for i, part in ipairs(wrap(e[2], descw)) do
        lines[#lines + 1] = ' ' .. (i == 1 and key or indent) .. part
        if i == 1 then
          keys[#keys + 1] = { #lines - 1, 1 + #e[1] }
        end
      end
    end
    return lines, keys, keyw + GAP + descw + 2
  end
  -- Too narrow for two columns: each key on its own row, its description
  -- under it
  descw = math.max(1, math.min(descw, inner - UNDER))
  local width = 0
  for _, e in ipairs(list) do
    lines[#lines + 1] = ' ' .. e[1]
    keys[#keys + 1] = { #lines - 1, 1 + #e[1] }
    width = math.max(width, vim.fn.strdisplaywidth(e[1]))
    for _, part in ipairs(wrap(e[2], descw)) do
      lines[#lines + 1] = ' ' .. string.rep(' ', UNDER) .. part
      width = math.max(width, UNDER + vim.fn.strdisplaywidth(part))
    end
  end
  return lines, keys, width + 2
end

function M.is_open()
  return win ~= nil and vim.api.nvim_win_is_valid(win)
end

function M.close()
  vim.on_key(nil, key_ns)
  vim.api.nvim_clear_autocmds({ group = group })
  if M.is_open() then
    pcall(vim.api.nvim_win_close, win, true)
  end
  if buf and vim.api.nvim_buf_is_valid(buf) then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
  end
  win, buf = nil, nil
end

-- Fills the box for the editor's current size and centres it
local function render()
  local lines, keys, width = M.layout(vim.o.columns)
  vim.api.nvim_buf_set_lines(buf, 0, -1, false, lines)
  vim.api.nvim_buf_clear_namespace(buf, ns, 0, -1)
  for _, k in ipairs(keys) do
    vim.api.nvim_buf_set_extmark(buf, ns, k[1], 1, { end_col = k[2], hl_group = 'DraftBesideHelpKey' })
  end
  width = math.max(1, math.min(width, vim.o.columns - 2))
  local height = math.max(1, math.min(#lines, vim.o.lines - 4))
  local cfg = {
    relative = 'editor', width = width, height = height,
    row = math.max(0, math.floor((vim.o.lines - height) / 2) - 2),
    col = math.max(0, math.floor((vim.o.columns - width) / 2) - 1),
  }
  if M.is_open() then
    vim.api.nvim_win_set_config(win, cfg)
  else
    cfg.style, cfg.border, cfg.focusable, cfg.noautocmd, cfg.zindex = 'minimal', BORDER, false, true, 250
    cfg.title, cfg.title_pos = { { ' Keybinds ', 'DraftBesideHelpBorder' } }, 'left'
    win = vim.api.nvim_open_win(buf, false, cfg)
    vim.wo[win].winhighlight = 'NormalFloat:DraftBesideHeadText,FloatBorder:DraftBesideHelpBorder'
    vim.wo[win].wrap = false
  end
end

function M.open()
  M.close()
  buf = vim.api.nvim_create_buf(false, true)
  render()
  vim.api.nvim_create_autocmd('VimResized', {
    group = group,
    callback = function()
      if M.is_open() then
        render()
      end
    end,
  })
  -- Only typed keys close it: keys a mapping produces arrive with `typed` empty
  vim.on_key(function(_, typed)
    if typed == '' or KEEP_OPEN[vim.fn.keytrans(typed)] then
      return
    end
    vim.on_key(nil, key_ns)
    vim.schedule(M.close)
  end, key_ns)
end

function M.toggle()
  if M.is_open() then
    M.close()
  elseif d.valid() then
    M.open()
  end
end

return M
