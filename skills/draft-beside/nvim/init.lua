-- Neovim client for draft-beside (see docs/editor-protocol.md): options, the
-- modeless editing layer with the draft's keys on top, and the autocommands
-- that tie the draft to the agent. Run it on its own, so nothing from a user
-- config, shada, swap or undo files is used:
--   NVIM_LOG_FILE=/dev/null nvim --clean -n -i NONE -u <skill>/nvim/init.lua <draft>
local root = vim.fn.fnamemodify(debug.getinfo(1, 'S').source:sub(2), ':p:h:h')
vim.opt.runtimepath:prepend(root .. '/nvim')

vim.o.shadafile = 'NONE'
vim.o.swapfile = false
vim.o.undofile = false
vim.o.backup = false
vim.o.writebackup = false
vim.g.editorconfig = false

vim.o.background = 'dark'
-- 24-bit colour, so the box repeats the agent's own colours exactly and kitty
-- placeholder cells can carry their image id
vim.o.termguicolors = true
-- Filetype detection first, so its BufRead handlers run before the draft's
vim.cmd('filetype plugin indent on')
vim.cmd('syntax on')
vim.cmd.colorscheme('vim')

vim.o.wrap = true
vim.o.linebreak = true
vim.o.breakindent = true
-- Scrolling moves by screen rows, so a long wrapped line scrolls through
-- row by row rather than all at once
vim.o.smoothscroll = true
vim.o.mouse = 'a'
vim.o.mousemodel = 'extend'
vim.o.autoread = true
vim.o.updatetime = 300
vim.o.laststatus = 2
vim.o.showtabline = 2
vim.o.foldcolumn = '1'
vim.opt.fillchars:append({ eob = ' ', stl = '─', stlnc = '─' })
-- Drop the "written" message so notices fit on one line without a hit-enter prompt
vim.opt.shortmess:append('W')
-- The ask box has no status line, so the ruler would show below it
vim.o.ruler = false
-- Keys of a command being typed would show at the bottom right; with
-- modeless keys there are none worth showing, only stray characters
vim.o.showcmd = false
-- Esc must register at once (ask box, dropping a selection)
vim.o.ttimeout = true
vim.o.ttimeoutlen = 50
-- Caret: a blinking bar in every mode; Ghostty restarts the blink on each
-- keypress, so it stays solid while typing and blinks when idle. Its colour
-- and thickness are Ghostty's (herdr doesn't pass a program's cursor colour on).
vim.o.guicursor = 'a:ver25-blinkwait500-blinkon500-blinkoff500'

local d = require('draft_beside.draft')
d.root = root
d.load()
local agent = require('draft_beside.agent')
agent.load(root)
local look = require('draft_beside.look')
local box = require('draft_beside.box')
local link = require('draft_beside.link')
local ask = require('draft_beside.ask')
local notes = require('draft_beside.notes')

_G.DraftBeside = { header = look.header, status = look.status }
vim.o.tabline = '%!v:lua.DraftBeside.header()'
vim.o.statusline = '%!v:lua.DraftBeside.status()'

require('modeless').setup({
  -- Only the draft's window; the agent's boxes are floats and run their own keys
  exclude = function(win)
    return not d.valid() or vim.api.nvim_win_get_buf(win) ~= d.buf
  end,
  before_quit = link.autosave,
})
require('draft_beside.keys').setup()

local group = vim.api.nvim_create_augroup('draft_beside', { clear = true })
local function on(events, fn)
  vim.api.nvim_create_autocmd(events, { group = group, callback = fn })
end

-- FileType too: reloading the agent's edit resets the buffer's syntax after
-- BufRead, and FileType comes last
on({ 'BufRead', 'BufNewFile', 'FileType' }, function(ev)
  if d.buf == nil or ev.buf == d.buf then
    look.setup(ev.buf)
  end
end)
-- Another agent in the pane (reported by `bridge.sh watch`): its colours,
-- mascot and name everywhere
agent.on_change(function()
  look.agent_colors()
  box.mascot_load()
  notes.render(d.buf, true)
  require('draft_beside.rich').refresh()
  link.spin()
  vim.cmd('redrawtabline | redrawstatus!')
end)
on('UIEnter', function()
  look.margin(vim.api.nvim_get_current_win())
  look.send_logo()
  look.show_spacer(false)
  box.mascot_load()
  notes.render(d.buf, true)
  require('draft_beside.rich').start()
  link.watch()
  vim.uv.new_timer():start(300, 300, vim.schedule_wrap(link.poll))
end)
on({ 'TextChanged', 'InsertLeave', 'CursorHoldI', 'FocusLost' }, link.autosave)
on({ 'TextChanged', 'TextChangedI', 'TextChangedP' }, function(ev)
  if ev.buf == d.buf then
    notes.render(ev.buf)
  end
end)
on('BufWritePost', function(ev)
  link.on_write(ev.buf)
end)
on('FileChangedShellPost', function(ev)
  if ev.buf == d.buf then
    link.reloaded = true
  end
end)
on({ 'CursorMoved', 'CursorMovedI' }, function()
  look.show_spacer(true)
end)
on('VimResized', function()
  link.on_resize()
  ask.on_resize()
end)
on('VimLeavePre', link.stop)
