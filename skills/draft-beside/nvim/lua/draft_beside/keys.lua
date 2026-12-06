-- The draft's own keys, added to modeless editing's key table: Claude
-- (Option+Enter asks or notes, Option+R shows the last reply again,
-- Shift+Option+Enter inserts a ⟦note⟧ to Claude) and the rendered view;
-- and the keys of the ask box.
local modeless = require('modeless')
local edit = require('modeless.edit')

local M = {}

local cmd, NOP = modeless.cmd, modeless.NOP
local box_keys

function M.setup()
  local claude = require('draft_beside.claude')
  local ask = require('draft_beside.ask')
  local notes = require('draft_beside.notes')
  notes.setup()

  local reply = cmd(function()
    claude.show_reply(0)
  end)
  local preview = cmd(function()
    require('draft_beside.preview').toggle()
  end)
  local open_ask = cmd(function()
    ask.open(true)
  end)
  modeless.map({
    { desc = 'Option+Enter: note on the draft, or ask about the selection', lhs = '<M-CR>',
      typing = cmd(function()
        ask.open(false)
      end),
      -- The selection is read while it is still there, then dropped so the
      -- draft goes back to typing behind the box
      selecting = function()
        ask.capture()
        return edit.drop_keys('cursor') .. open_ask
      end },
    { desc = 'Option+R: last reply again', lhs = '<M-r>', typing = reply, selecting = reply },
    { desc = 'Ctrl+P: preview', lhs = '<C-p>', typing = preview, selecting = preview, normal = preview },
  })

  -- Notes. Outside the draft (the ask box) these keys keep their plain behaviour.
  local wrap = cmd(notes.wrap)
  modeless.map({
    { desc = 'Shift+Option+Enter: note to Claude', lhs = '<M-S-CR>', typing = notes.insert_keys,
      selecting = function()
        return notes.wrap_keys(wrap)
      end },
  })

  -- The draft's keys mean nothing in the editor's find box
  require('modeless.find').map({
    { desc = 'Option+Enter (find box)', lhs = '<M-CR>', typing = NOP, selecting = NOP },
    { desc = 'Shift+Option+Enter (find box)', lhs = '<M-S-CR>', typing = NOP, selecting = NOP },
    { desc = 'Option+R (find box)', lhs = '<M-r>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+P (find box)', lhs = '<C-p>', typing = NOP, selecting = NOP },
  })

  local send, cancel = cmd(ask.send), cmd(ask.cancel)
  box_keys = {
    { desc = 'Enter: send the request', lhs = '<CR>', typing = send, selecting = send },
    { desc = 'Esc: cancel the request', lhs = '<Esc>', typing = cancel, selecting = cancel },
    { desc = 'Ctrl+C: cancel the request', lhs = '<C-c>', typing = cancel, selecting = cancel },
    -- Keys that act on the draft mean nothing in the box
    { desc = 'Option+Enter (box)', lhs = '<M-CR>', typing = NOP, selecting = NOP },
    { desc = 'Shift+Option+Enter (box)', lhs = '<M-S-CR>', typing = NOP, selecting = NOP },
    { desc = 'Option+R (box)', lhs = '<M-r>', typing = NOP, selecting = NOP },
    { desc = 'Ctrl+S (box)', lhs = { '<C-s>', '<D-s>' }, typing = NOP, selecting = NOP },
    { desc = 'Ctrl+P (box)', lhs = '<C-p>', typing = NOP, selecting = NOP },
    { desc = 'Find (box)', lhs = { '<C-f>', '<D-f>', '<D-g>', '<F3>', '<D-S-g>', '<D-G>', '<S-F3>' }, typing = NOP,
      selecting = NOP },
  }
end

-- Maps the ask box's keys in its buffer
function M.box(buf)
  modeless.map(box_keys, { buffer = buf })
end

return M
