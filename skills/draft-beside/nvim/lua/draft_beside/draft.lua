-- Shared state of the draft being edited: its buffer, file names and destination
local M = {}

-- Skill root (set by init.lua) and Claude's pane, set by open-draft.sh
M.root = ''
M.agent = vim.env.DRAFT_AGENT_PANE or ''
-- The extras live outside the skill, so plugin updates keep them: the
-- mascot (mascot/) and the services' own icons (icons/). The scripts use the
-- same folder.
local xdg_data = vim.env.XDG_DATA_HOME
M.data = ((xdg_data and xdg_data ~= '') and xdg_data or (vim.env.HOME .. '/.local/share')) .. '/draft-beside'
-- The draft's buffer; floats have their own scratch buffers, so everything
-- that reads or writes the draft goes through this one
M.buf = nil
-- preview.sh keeps .<draft name>.preview while glow stands in for Claude's pane
M.preview_on = false

-- The destinations, from assets/destinations.json (shared with the scripts):
-- name -> { label, colour }, plus each one's icon and whether it is written
-- in Markdown. M.load reads them once M.root is set.
M.dests = {}
local spec = {}

function M.load()
  local f = io.open(M.root .. '/assets/destinations.json')
  if not f then
    return
  end
  spec = vim.json.decode(f:read('*a'))
  f:close()
  M.dests = {}
  for name, v in pairs(spec) do
    M.dests[name] = { v.label, v.color }
  end
end

-- Markdown destinations get Markdown highlighting and the preview
function M.markdown(dest)
  local v = spec[dest or M.dest()]
  return v ~= nil and v.markdown == true
end

-- The header icon's file name and kitty image id
function M.icon(dest)
  local v = spec[dest or M.dest()]
  if v then
    return v.icon, v.image_id
  end
end

function M.valid()
  return M.buf ~= nil and vim.api.nvim_buf_is_valid(M.buf)
end

function M.path()
  return M.valid() and vim.api.nvim_buf_get_name(M.buf) or vim.fn.expand('%:p')
end

function M.name()
  return vim.fn.fnamemodify(M.path(), ':t:r')
end

function M.dest()
  return M.name():match('^%S+') or ''
end

-- .<draft name>.<ext> next to the draft (reply, preview)
function M.side_file(ext)
  return vim.fn.fnamemodify(M.path(), ':h') .. '/.' .. M.name() .. '.' .. ext
end

function M.script(name)
  return M.root .. '/scripts/' .. name
end

-- Windows showing the draft (normally one)
function M.wins()
  return M.valid() and vim.fn.win_findbuf(M.buf) or {}
end

-- A short notice on the bottom line that clears itself after a few seconds
function M.warn(msg)
  require('modeless').flash(msg, 'WarningMsg')
end

return M
