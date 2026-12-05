-- The key table of modeless editing: what each key does while typing and
-- while a selection is active (see M.map in modeless/init.lua for the entry
-- format). Key names are what Neovim receives from Ghostty on macOS:
-- Option+←/→ arrive as <M-b>/<M-f>, Cmd+←/→ as <C-a>/<C-e>, Cmd+Backspace as
-- <C-u>, Cmd+Shift+←/→ as <S-D-Left>/<S-D-Right>, and Cmd+letter keys
-- Ghostty doesn't take for itself as <D-c>, <D-z>… The Ctrl and Cmd
-- versions of copy, cut, paste, undo, redo, save and find are the same key.
-- Find's next / previous match is Cmd+G / Cmd+Shift+G, with F3 / Shift+F3
-- for when the terminal keeps Cmd+G for itself.
return function()
  local m = require('modeless')
  local edit = require('modeless.edit')
  local find = require('modeless.find')
  local NATIVE, NOP, cmd = m.NATIVE, m.NOP, m.cmd

  -- Ends the selection, typing at its start, end or cursor end, then runs
  -- the keys in `after` (a typing behaviour) there
  local function drop(side, after)
    return function()
      return edit.drop_keys(side) .. (after or '')
    end
  end

  -- A selection key: from typing it starts a selection at the cursor (the
  -- <C-\><C-o> keeps the insert cursor where it is), on a selection it moves
  -- the selection's cursor end
  local function select(motion)
    return {
      typing = '<C-\\><C-o>v' .. motion .. '<C-g><Plug>(modeless-settle)',
      selecting = motion .. '<Plug>(modeless-settle)',
    }
  end
  local function move(name, forward)
    return cmd(function()
      edit.move(name, forward)
    end)
  end
  local function entry(e, behaviour)
    return vim.tbl_extend('error', e, behaviour)
  end

  -- Deleting a selection: change it into nothing ("_ keeps registers as they are)
  local DELETE = '"_c'

  local up, down = '<C-\\><C-o>gk', '<C-\\><C-o>gj'
  local paste = cmd(edit.paste)
  local undo, redo = cmd(edit.undo), cmd(edit.redo)
  -- Find's box opens from typing; on a selection, the selection is noted
  -- while it is still there and then dropped, so the editor is typing
  -- behind the box
  local open_find = cmd(find.open)
  local function open_find_on_selection()
    find.capture()
    return edit.drop_keys('cursor') .. open_find
  end
  -- Next / previous match; without a term yet they open the box too
  local function find_step(forward)
    local step = cmd(function()
      find.step(forward)
    end)
    return {
      typing = step,
      selecting = function()
        return find.term and step or open_find_on_selection()
      end,
    }
  end

  local keys = {}

  -- Option and Cmd keys Neovim has no default for. Unmapped, an Option+letter
  -- (Meta) is read as Esc + letter, which leaves insert mode and runs the
  -- letter as a command, and a Cmd key (<D-…>, keys Ghostty doesn't use
  -- itself) is typed as its literal name, "<D-k>". Neovim has no catch-all
  -- for unmapped keys, so each one gets a do-nothing mapping here; the
  -- entries after it override the keys in use.
  local alnum = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'
  local punctuation = [[`~!@#$%^&*()-_=+[]{};:'",./?]]
  -- Special keys, and '<', '|', '\' by their key names
  local names = { 'lt', '>', 'Bar', 'Bslash', 'Space', 'CR', 'BS', 'Tab', 'Del', 'Esc', 'Up', 'Down', 'Left',
    'Right', 'Home', 'End', 'PageUp', 'PageDown' }
  local unused = {}
  for _, c in ipairs(vim.split(alnum, '')) do
    unused[#unused + 1] = '<M-' .. c .. '>'
  end
  for _, c in ipairs(vim.list_extend(vim.split(alnum .. punctuation, ''), names)) do
    for _, mods in ipairs({ 'D-', 'D-S-', 'D-M-', 'D-M-S-' }) do
      unused[#unused + 1] = '<' .. mods .. c .. '>'
    end
  end
  keys[#keys + 1] = { desc = 'unused Option/Cmd key', lhs = unused, typing = NOP, selecting = NOP, normal = NOP,
    cmdline = NOP }

  vim.list_extend(keys, {
    -- ── navigation ──
    { desc = '←', lhs = '<Left>', typing = NATIVE, selecting = drop('start') },
    { desc = '→', lhs = '<Right>', typing = NATIVE, selecting = drop('end') },
    -- Screen lines, through wrapped paragraphs
    { desc = '↑', lhs = '<Up>', typing = up, selecting = drop('cursor', up), normal = 'gk' },
    { desc = '↓', lhs = '<Down>', typing = down, selecting = drop('cursor', down), normal = 'gj' },
    { desc = 'Option+←', lhs = { '<M-b>', '<M-Left>' }, typing = move('word', false), selecting = drop('start'),
      cmdline = '<S-Left>' },
    { desc = 'Option+→', lhs = { '<M-f>', '<M-Right>' }, typing = move('word', true), selecting = drop('end'),
      cmdline = '<S-Right>' },
    { desc = 'Cmd+← / Home', lhs = { '<C-a>', '<D-Left>', '<Home>' }, typing = '<Home>', selecting = drop('start', '<Home>') },
    { desc = 'Cmd+→ / End', lhs = { '<C-e>', '<D-Right>', '<End>' }, typing = '<End>', selecting = drop('end', '<End>') },

    -- ── selection ──
    entry({ desc = 'Shift+←', lhs = '<S-Left>' }, select(move('char', false))),
    entry({ desc = 'Shift+→', lhs = '<S-Right>' }, select(move('char', true))),
    entry({ desc = 'Shift+↑', lhs = '<S-Up>' }, select(cmd(function() edit.screen_line(false) end))),
    entry({ desc = 'Shift+↓', lhs = '<S-Down>' }, select(cmd(function() edit.screen_line(true) end))),
    entry({ desc = 'Shift+Option+←', lhs = { '<M-S-Left>', '<M-B>' } }, select(move('word', false))),
    entry({ desc = 'Shift+Option+→', lhs = { '<M-S-Right>', '<M-F>' } }, select(move('word', true))),
    entry({ desc = 'Cmd+Shift+← / Shift+Home', lhs = { '<S-D-Left>', '<S-Home>' } }, select(move('line', false))),
    entry({ desc = 'Cmd+Shift+→ / Shift+End', lhs = { '<S-D-Right>', '<S-End>' } }, select(move('line', true))),
    -- Esc while typing ends find's highlighting
    { desc = 'Esc', lhs = '<Esc>', typing = cmd(find.clear), selecting = drop('cursor') },

    -- ── editing ── (printable keys and Enter are Neovim's own: they replace
    -- a selection in Select mode)
    { desc = 'Enter', lhs = '<CR>', typing = NATIVE, selecting = NATIVE },
    { desc = 'Backspace', lhs = '<BS>', typing = NATIVE, selecting = DELETE },
    { desc = 'Option+Backspace', lhs = '<M-BS>', typing = cmd(function()
      edit.delete_back('word')
    end), selecting = DELETE, cmdline = '<C-w>' },
    { desc = 'Cmd+Backspace', lhs = { '<C-u>', '<D-BS>' }, typing = cmd(function()
      edit.delete_back('line')
    end), selecting = DELETE },
    { desc = 'Ctrl+C / Cmd+C copy', lhs = { '<C-c>', '<D-c>' }, typing = NOP, selecting = cmd(edit.copy) },
    { desc = 'Ctrl+X / Cmd+X cut', lhs = { '<C-x>', '<D-x>' }, typing = NOP, selecting = '"+c' },
    { desc = 'Ctrl+V / Cmd+V paste', lhs = { '<C-v>', '<D-v>' }, typing = paste, selecting = DELETE .. paste },
    { desc = 'Ctrl+Z / Cmd+Z undo', lhs = { '<C-z>', '<D-z>' }, typing = undo, selecting = drop('cursor', undo), normal = undo },
    { desc = 'Ctrl+Y / Cmd+Shift+Z redo', lhs = { '<C-y>', '<D-S-z>', '<D-Z>' }, typing = redo, selecting = drop('cursor', redo), normal = redo },

    -- ── commands ──
    -- Saved without the file report Neovim prints; errors still show
    { desc = 'Ctrl+S / Cmd+S save', lhs = { '<C-s>', '<D-s>' }, typing = '<Cmd>silent write<CR>',
      selecting = '<Cmd>silent write<CR>', normal = '<Cmd>silent write<CR>' },
    { desc = 'Ctrl+Q quit', lhs = '<C-q>', typing = cmd(m.quit), selecting = cmd(m.quit), normal = cmd(m.quit) },
    { desc = 'Ctrl+F / Cmd+F find', lhs = { '<C-f>', '<D-f>' }, typing = open_find, selecting = open_find_on_selection },
    entry({ desc = 'Cmd+G / F3 next match', lhs = { '<D-g>', '<F3>' } }, find_step(true)),
    entry({ desc = 'Cmd+Shift+G / Shift+F3 previous match', lhs = { '<D-S-g>', '<D-G>', '<S-F3>' } }, find_step(false)),
    -- One normal-mode command; on a selection, one Visual-mode command on it
    { desc = 'Ctrl+O', lhs = '<C-o>', typing = NATIVE, selecting = NATIVE },
  })
  return keys
end
