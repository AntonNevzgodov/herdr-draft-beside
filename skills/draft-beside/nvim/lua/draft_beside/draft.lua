-- Shared state of the draft being edited: its buffer, file names and destination
local M = {}

-- Skill root (set by init.lua) and Claude's pane, set by open-draft.sh
M.root = ''
M.agent = vim.env.DRAFT_AGENT_PANE or ''
-- The draft's buffer; floats have their own scratch buffers, so everything
-- that reads or writes the draft goes through this one
M.buf = nil
-- preview.sh keeps .<draft name>.preview while glow stands in for Claude's pane
M.preview_on = false

M.dests = {
  slack = { 'SLACK', '#c49bd6' },
  linear = { 'LINEAR COMMENT', '#8f9bf2' },
  ['linear-doc'] = { 'LINEAR DOC', '#8f9bf2' },
  email = { 'EMAIL', '#ef8a80' },
  github = { 'GITHUB', '#8ec07c' },
  commit = { 'COMMIT', '#e5c07b' },
  prompt = { 'PROMPT', '#56b6c2' },
  notion = { 'NOTION', '#e0e2ea' },
  text = { 'TEXT', '#b0b4bc' },
}

-- Destinations written in Markdown: Markdown highlighting and the preview
local MARKDOWN = { linear = true, ['linear-doc'] = true, github = true, notion = true, prompt = true }
function M.markdown(dest)
  return MARKDOWN[dest or M.dest()] == true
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
