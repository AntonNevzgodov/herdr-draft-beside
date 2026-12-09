-- The draft's own keys, added to modeless editing's key table: the agent
-- (Ctrl+Enter asks or notes, Ctrl+R shows the last reply again,
-- Ctrl+Shift+Enter inserts a ⟦note⟧ to the agent), Ctrl+T for rich and text
-- mode, Ctrl+Shift+? for the keybinds popup; and the keys of the ask box. None of them use Option (Alt): Windows
-- terminals take Alt+Enter for full screen.
local modeless = require('modeless')
local edit = require('modeless.edit')

local M = {}

local cmd, NOP = modeless.cmd, modeless.NOP
local box_keys

function M.setup()
  local link = require('draft_beside.link')
  local ask = require('draft_beside.ask')
  local notes = require('draft_beside.notes')
  notes.setup()

  local reply = cmd(function()
    link.show_reply(0)
  end)
  local mode = cmd(function()
    require('draft_beside.rich').toggle()
  end)
  local open_ask = cmd(function()
    ask.open(true)
  end)
  local help = cmd(function()
    require('draft_beside.help').toggle()
  end)
  modeless.map({
    { desc = 'Ctrl+Enter: note on the draft, or ask about the selection', lhs = '<C-CR>',
      typing = cmd(function()
        ask.open(false)
      end),
      -- The selection is read while it is still there, then dropped so the
      -- draft goes back to typing behind the box
      selecting = function()
        ask.capture()
        return edit.drop_keys('cursor') .. open_ask
      end },
    { desc = 'Ctrl+R: last reply again', lhs = '<C-r>', typing = reply, selecting = reply },
    { desc = 'Ctrl+T: rich or text mode', lhs = '<C-t>', typing = mode, selecting = mode, normal = mode },
    { desc = 'Ctrl+Shift+?: show keybinds', lhs = '<C-S-/>', typing = help, selecting = help, normal = help },
  })

  -- A click or drag on a row rich mode redraws goes to the text it shows
  for _, key in ipairs({ '<LeftMouse>', '<LeftDrag>' }) do
    local keys = function()
      return require('draft_beside.rich').mouse_keys(key)
    end
    modeless.map({
      { desc = key .. ' on a redrawn row', lhs = key, typing = keys, selecting = keys, normal = keys },
    })
  end

  -- Notes. Outside the draft (the ask box) these keys keep their plain behaviour.
  local wrap = cmd(notes.wrap)
  modeless.map({
    { desc = 'Ctrl+Shift+Enter: note to the agent', lhs = '<C-S-CR>', typing = notes.insert_keys,
      selecting = function()
        return notes.wrap_keys(wrap)
      end },
  })

  -- The draft's keys mean nothing in the editor's find box
  require('modeless.find').map({
    { desc = 'Ctrl+Enter (find box)', lhs = '<C-CR>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+Shift+Enter (find box)', lhs = '<C-S-CR>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+R (find box)', lhs = '<C-r>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+T (find box)', lhs = '<C-t>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+Shift+? (find box)', lhs = '<C-S-/>', typing = NOP, selecting = NOP },
  })

  local send, cancel = cmd(ask.send), cmd(ask.cancel)
  box_keys = {
    { desc = 'Enter: send the request', lhs = '<CR>', typing = send, selecting = send },
    { desc = 'Esc: cancel the request', lhs = '<Esc>', typing = cancel, selecting = cancel },
    { desc = 'Ctrl+C: cancel the request', lhs = '<C-c>', typing = cancel, selecting = cancel },
    -- Keys that act on the draft mean nothing in the box
    { desc = 'Ctrl+Enter (box)', lhs = '<C-CR>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+Shift+Enter (box)', lhs = '<C-S-CR>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+R (box)', lhs = '<C-r>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+S (box)', lhs = { '<C-s>', '<D-s>' }, typing = NOP, selecting = NOP },
    { desc = 'Ctrl+T (box)', lhs = '<C-t>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+Shift+? (box)', lhs = '<C-S-/>', typing = NOP, selecting = NOP },
    { desc = 'Find (box)', lhs = { '<C-f>', '<D-f>', '<F3>', '<S-F3>' }, typing = NOP,
      selecting = NOP },
  }
end

-- Maps the ask box's keys in its buffer
function M.box(buf)
  modeless.map(box_keys, { buffer = buf })
end

return M
