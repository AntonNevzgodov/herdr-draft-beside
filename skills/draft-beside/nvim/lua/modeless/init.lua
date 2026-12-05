-- Modeless editing for Neovim: editing windows stay in insert mode,
-- selections are Select mode, and keys behave as in a macOS text editor.
-- Knows nothing about what is being edited; another layer adds its own keys
-- through M.map and can keep its windows (popups, prompts) out of it.
--
-- Every key is one entry in a key table (modeless/keys.lua) that says what it
-- does while typing and while a selection is active; the mappings for each
-- mode are generated from it, so no key can work in one context and fall
-- through to Neovim's default in the other.
local M = {}

local edit = require('modeless.edit')

-- Behaviour markers for a key table entry: NATIVE keeps Neovim's own
-- behaviour (no mapping), NOP makes the key do nothing
M.NATIVE = {}
M.NOP = '<Nop>'

local opts = {
  -- Windows left out of "always insert mode"; floating windows by default
  exclude = function(win)
    return vim.api.nvim_win_get_config(win).relative ~= ''
  end,
  before_quit = function() end,
}

-- ── <Cmd> keys for Lua functions ───────────────────────────────────────────
local fns = {}

-- Keys that run fn without leaving the current mode; usable inside any rhs
function M.cmd(fn)
  fns[#fns + 1] = fn
  return ('<Cmd>lua require("modeless").call(%d)<CR>'):format(#fns)
end

function M.call(i)
  fns[i]()
end

-- ── generating mappings from a key table ───────────────────────────────────
-- An entry:
--   desc       what the key is, for errors and :map listings
--   lhs        one key or a list of keys that arrive for it
--   typing     insert mode
--   selecting  Select mode; Visual mode gets the same mapping
--   normal     optional: normal mode (Ctrl+O's one command)
--   cmdline    optional: the command line
-- A behaviour is NATIVE, NOP, a string of keys, or a function returning keys
-- (an expression mapping, evaluated when the key is pressed). Keys containing
-- <Plug> are remapped so the <Plug> mappings below apply.
--
-- Selecting mappings are made for 'v' (Visual and Select): Neovim runs the
-- keys of such a mapping in Visual mode and returns to Select afterwards, so
-- `"_c` or `gj` act on the selection instead of replacing it.
local function set(mode, lhs, rhs, map_opts)
  if rhs == M.NATIVE then
    pcall(vim.keymap.del, mode, lhs, { buffer = map_opts.buffer })
    if mode == 'v' then
      -- Visual mode turns into Select mode first, so the key does what it
      -- does on a selection (a letter replaces it)
      vim.keymap.set('x', lhs, '<C-g>' .. lhs, { remap = true, silent = true, buffer = map_opts.buffer, desc = map_opts.desc })
    end
    return
  end
  local expr = type(rhs) == 'function'
  vim.keymap.set(mode, lhs, rhs, {
    expr = expr, replace_keycodes = expr or nil, silent = true, nowait = map_opts.buffer ~= nil,
    buffer = map_opts.buffer, desc = map_opts.desc,
    remap = type(rhs) == 'string' and rhs:find('<Plug>', 1, true) ~= nil,
  })
end

-- Maps a list of entries, globally or (map_opts.buffer) for one buffer.
-- Later entries and later calls override earlier ones for the same key.
function M.map(entries, map_opts)
  map_opts = map_opts or {}
  for _, e in ipairs(entries) do
    assert(e.lhs and e.desc, 'key entry needs lhs and desc')
    assert(e.typing ~= nil and e.selecting ~= nil, ('key %s needs both typing and selecting'):format(e.desc))
    local o = { buffer = map_opts.buffer, desc = e.desc }
    for _, lhs in ipairs(type(e.lhs) == 'table' and e.lhs or { e.lhs }) do
      set('i', lhs, e.typing, o)
      set('v', lhs, e.selecting, o)
      if e.normal ~= nil then
        set('n', lhs, e.normal, o)
      end
      if e.cmdline ~= nil then
        set('c', lhs, e.cmdline, o)
      end
    end
  end
end

-- ── always insert mode ─────────────────────────────────────────────────────
local function editing(win)
  win = win or vim.api.nvim_get_current_win()
  return vim.bo[vim.api.nvim_win_get_buf(win)].modifiable and not opts.exclude(win)
end

-- Scheduled, so keys still queued by a mapping run first and the mode they
-- reach (a selection, Ctrl+O's command) is kept
local function back_to_insert()
  vim.schedule(function()
    if vim.api.nvim_get_mode().mode == 'n' and editing() then
      vim.cmd('startinsert')
    end
  end)
end

-- ── one-line inputs ────────────────────────────────────────────────────────
-- Keys that would break the line: Shift/Ctrl/Option/Cmd+Enter and Ctrl+J
local LINE_BREAKS = { '<S-CR>', '<C-CR>', '<C-S-CR>', '<M-CR>', '<M-S-CR>', '<D-CR>', '<D-S-CR>', '<NL>', '<S-NL>' }
local single = {}

-- Keeps buf, a one-line input (a prompt box), to one line: the line break
-- keys do nothing (map Enter yourself), pastes join their lines with
-- spaces, and anything else that adds a line (a register insert) is joined
-- back with the cursor kept on the same character
function M.single_line(buf)
  single[buf] = true
  M.map({ { desc = 'line break (one-line input)', lhs = LINE_BREAKS, typing = M.NOP, selecting = M.NOP } },
    { buffer = buf })
  vim.api.nvim_create_autocmd({ 'TextChanged', 'TextChangedI' }, {
    buffer = buf,
    callback = function()
      local lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
      if #lines < 2 then
        return
      end
      local win = vim.fn.bufwinid(buf)
      local col
      if win ~= -1 then
        local c = vim.api.nvim_win_get_cursor(win)
        col = c[2]
        for i = 1, c[1] - 1 do
          col = col + #lines[i] + 1
        end
      end
      vim.api.nvim_buf_set_lines(buf, 0, -1, false, { table.concat(lines, ' ') })
      if col then
        vim.api.nvim_win_set_cursor(win, { 1, col })
      end
    end,
  })
  vim.api.nvim_create_autocmd('BufWipeout', {
    buffer = buf,
    callback = function()
      single[buf] = nil
    end,
  })
end

-- Pastes (Ctrl/Cmd+V and the terminal's own) into a one-line input join
-- their lines with spaces
local function wrap_paste()
  local paste = vim.paste
  vim.paste = function(lines, phase)
    if single[vim.api.nvim_get_current_buf()] and #lines > 1 then
      if lines[#lines] == '' and (phase == -1 or phase == 3) then
        lines = vim.list_slice(lines, 1, #lines - 1)
      end
      lines = { table.concat(lines, ' ') }
    end
    return paste(lines, phase)
  end
end

function M.quit()
  opts.before_quit()
  vim.cmd.qall()
end

-- A short message on the bottom line that clears itself after `ms`
-- (default 3 s), unless a newer flash has replaced it by then
local flashes = 0
function M.flash(msg, hl, ms)
  flashes = flashes + 1
  local id = flashes
  vim.api.nvim_echo({ { msg, hl or 'Normal' } }, true, {})
  vim.defer_fn(function()
    if flashes == id then
      vim.api.nvim_echo({ { '' } }, false, {})
    end
  end, ms or 3000)
end

-- opts: exclude(win) -> true for windows that stay out of always-insert and
-- undo splitting (in addition to floating windows); before_quit() runs
-- before Ctrl+Q quits
function M.setup(o)
  o = o or {}
  if o.exclude then
    local own = o.exclude
    opts.exclude = function(win)
      return vim.api.nvim_win_get_config(win).relative ~= '' or own(win)
    end
  end
  opts.before_quit = o.before_quit or opts.before_quit

  vim.o.showmode = false
  vim.o.selectmode = 'mouse,key'
  vim.o.keymodel = 'startsel,stopsel'
  -- The cursor end of a selection is just past it, so four Shift+→ select
  -- four characters and a selection can reach the end of a line
  vim.o.selection = 'exclusive'
  wrap_paste()

  local group = vim.api.nvim_create_augroup('modeless', { clear = true })
  vim.api.nvim_create_autocmd('ModeChanged', { group = group, pattern = '*:n', callback = back_to_insert })
  vim.api.nvim_create_autocmd({ 'VimEnter', 'WinEnter' }, { group = group, callback = back_to_insert })
  vim.api.nvim_create_autocmd('ModeChanged', { group = group, callback = edit.track_replace })
  vim.api.nvim_create_autocmd('TextChangedI', { group = group, callback = edit.link_replace })
  -- One insert session would be one undo step; a pause in typing
  -- ('updatetime') closes the step. Setting 'undolevels' closes it without
  -- feeding keys, which other code would see as typing.
  vim.api.nvim_create_autocmd('CursorHoldI', {
    group = group,
    callback = function()
      if editing() then
        vim.bo.undolevels = vim.bo.undolevels
      end
    end,
  })

  local find = require('modeless.find')
  vim.api.nvim_create_autocmd({ 'TextChanged', 'TextChangedI' }, { group = group, callback = find.on_change })
  -- Ends a selection motion: an empty selection goes back to typing
  vim.keymap.set('v', '<Plug>(modeless-settle)', edit.settle, { expr = true, replace_keycodes = true })
  -- Ctrl+G would turn a selection into Visual mode, where letters are
  -- commands. Select mode only: the key table's own keys use <C-g> in Visual
  -- mode to get back to Select.
  vim.keymap.set('s', '<C-g>', '<Nop>')

  M.map(require('modeless.keys')())
end

return M
