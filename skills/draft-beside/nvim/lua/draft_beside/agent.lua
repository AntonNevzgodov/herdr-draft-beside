-- The agent on the other side of the draft (Claude Code, Codex, any agent
-- herdr recognises) and how the editor shows it: its name in the boxes,
-- notices and hints, its colours and its mascot. assets/agents.json holds a
-- profile per herdr agent kind; any other kind gets the default profile under
-- its own name. The kind comes from open-draft.sh (DRAFT_AGENT_KIND) and from
-- `bridge.sh watch` whenever another agent takes over the pane.
local M = {}

local profiles = {}
local listeners = {}

-- The current profile's fields: kind ('' when unknown), name, border and text
-- colours, the working line's glyph and word, and the first kitty image id of
-- its mascot (nil: no mascot)
M.kind = ''

local function capitalised(s)
  return s:sub(1, 1):upper() .. s:sub(2)
end

local function apply(kind)
  local p = profiles[kind] or profiles.default or {}
  M.kind = kind
  M.name = (p.name and p.name ~= vim.NIL and p.name ~= '') and p.name
    or (kind ~= '' and capitalised(kind) or 'Agent')
  M.border = p.border or '#9aa3b5'
  M.text = p.text or '#c8ccd4'
  M.glyph = p.glyph or '•'
  M.working = p.working or 'Working'
  -- A kind without a profile has no mascot of its own
  local id = profiles[kind] and p.mascot_image_id
  M.mascot_image_id = (id and id ~= vim.NIL) and id or nil
end

-- Reads the profiles; the initial kind is the environment's
function M.load(root)
  local f = io.open(root .. '/assets/agents.json')
  if f then
    local ok, decoded = pcall(vim.json.decode, f:read('*a'))
    f:close()
    profiles = ok and type(decoded) == 'table' and decoded or {}
  end
  profiles.default = profiles.default or {}
  apply(vim.env.DRAFT_AGENT_KIND or '')
end

-- fn runs after the agent changes
function M.on_change(fn)
  listeners[#listeners + 1] = fn
end

-- Switches to another kind of agent; true when it changed
function M.set(kind)
  kind = kind or ''
  if not kind:match('^[a-z][a-z0-9_-]*$') or kind == M.kind then
    return false
  end
  apply(kind)
  for _, fn in ipairs(listeners) do
    fn()
  end
  return true
end

apply('')

return M
