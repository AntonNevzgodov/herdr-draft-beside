-- Everything between the draft and Claude: sending through bridge.sh, Claude's
-- status from `bridge.sh watch`, the working box, replies, reloads and preview
local d = require('draft_beside.draft')
local box = require('draft_beside.box')
local look = require('draft_beside.look')

local M = {}

local uv = vim.uv

-- ── Claude's live state, from `bridge.sh watch`, feeds the working box ─────
M.agent_state = ''
-- This draft follows Claude only between its own request and Claude finishing,
-- so requests from the Claude pane or other drafts don't show up here.
-- seen_busy guards the moment before Claude picks the request up.
local awaiting, seen_busy, awaiting_since = false, false, 0
local work_start = 0
local pending, retries = {}, 0
-- Once a reply is shown the working box stays hidden until the next request
local spin_hold = false
local spin, spin_tick
local note
-- A reply that arrives while the ask box is open waits for it to close
local held
local watch_job
local exiting = false

local function elapsed(secs)
  return secs < 60 and (secs .. 's') or (math.floor(secs / 60) .. 'm ' .. (secs % 60) .. 's')
end

local function spin_close()
  if spin_tick then
    spin_tick:stop()
    spin_tick:close()
    spin_tick = nil
  end
  box.close(spin)
  spin = nil
end

-- Orange box with "✻ Working… (12s)" while Claude works on this draft's request
function M.spin()
  local line, state
  -- Preview hides Claude's pane, so an approval prompt there must show here
  if d.preview_on and M.agent_state == 'blocked' then
    line = { { '⚠', 'DraftBesideBox' }, { ' ' }, { 'Claude needs your approval · Ctrl+P to show it', 'DraftBesideBoxText' } }
    state = 'fail'
  elseif M.input_open or spin_hold or not awaiting or M.agent_state ~= 'working' then
    spin_close()
    return
  else
    line = { { '✻', 'DraftBesideBox' }, { ' ' }, { 'Working… (' .. elapsed(os.time() - work_start) .. ')', 'DraftBesideBoxText' } }
    state = 'working'
    if not spin_tick then
      spin_tick = uv.new_timer()
      spin_tick:start(1000, 1000, vim.schedule_wrap(function()
        M.spin()
      end))
    end
  end
  -- Fixed minimum width, so the box is the same in every draft and doesn't
  -- twitch as the timer grows
  local minw = math.min(24, vim.o.columns - 8)
  if box.valid(spin) then
    box.render(spin, { line }, minw)
  else
    spin = box.open({ lines = { line }, minwidth = minw, zindex = 50, state = state })
  end
  box.set_state(spin, state)
end

local function set_state(state)
  if state == '' then
    return
  end
  if awaiting and (state == 'working' or state == 'blocked') then
    seen_busy = true
  elseif awaiting and seen_busy then
    awaiting = false
  end
  M.agent_state = state
  M.spin()
  vim.cmd.redrawtabline()
end

-- A request that Claude never picks up stops being followed after 10s idle.
-- While Claude is still busy with something else the request waits its turn.
local function await_timeout(since)
  if not awaiting or seen_busy or awaiting_since ~= since then
    return
  elseif M.agent_state == 'working' or M.agent_state == 'blocked' then
    vim.defer_fn(function()
      await_timeout(since)
    end, 10000)
  else
    awaiting = false
    M.spin()
  end
end

function M.watch()
  if d.agent == '' or exiting then
    return
  end
  local partial = ''
  watch_job = vim.fn.jobstart({ 'bash', d.script('bridge.sh'), 'watch', d.agent }, {
    on_stdout = function(_, data)
      data[1] = partial .. data[1]
      partial = table.remove(data)
      for _, l in ipairs(data) do
        set_state(vim.trim(l))
      end
    end,
    on_exit = function()
      watch_job = nil
      if not exiting then
        vim.defer_fn(M.watch, 2000)
      end
    end,
  })
end

-- Stops the watcher; bridge.sh's TERM trap stops its `herdr agent wait` child
function M.stop()
  exiting = true
  if watch_job then
    vim.fn.jobstop(watch_job)
  end
end

-- ── notices and replies, in the same box ───────────────────────────────────
local KEEP_OPEN = { ['<CursorHold>'] = true, ['<FocusGained>'] = true, ['<FocusLost>'] = true,
  ['<Ignore>'] = true, ['<MouseMove>'] = true }
local key_ns = vim.api.nvim_create_namespace('draft_beside_key')

-- Shows lines in the box; time 0 keeps it until the user's next key, which
-- then does its usual job. Only typed keys count: keys a mapping produces
-- (↑ runs gk) or that are fed in arrive with `typed` empty.
local function show(lines, time, state, zindex)
  if M.input_open then
    held = { lines, time, state, zindex }
    return
  end
  box.close(note)
  local b = box.open({ lines = lines, zindex = zindex or 300, state = state })
  note = b
  if time > 0 then
    vim.defer_fn(function()
      box.close(b)
    end, time)
  else
    vim.on_key(function(_, typed)
      if b.closed then
        vim.on_key(nil, key_ns)
        return
      end
      if typed == '' or KEEP_OPEN[vim.fn.keytrans(typed)] then
        return
      end
      vim.on_key(nil, key_ns)
      vim.schedule(function()
        box.close(b)
      end)
    end, key_ns)
  end
end

-- Only one Claude box at a time: the ask box replaces the reply and working
-- boxes while it is open
M.input_open = false

function M.input_opened()
  M.input_open = true
  held = nil
  box.close(note)
  note = nil
  spin_close()
end

-- A held reply shows when the request was cancelled; a sent request's
-- working box takes its place otherwise
function M.input_closed(sent)
  M.input_open = false
  local h = held
  held = nil
  if h and not sent then
    show(h[1], h[2], h[3], h[4])
  end
  M.spin()
end

-- Short notices (send problems, no reply yet)
function M.notice(msg, time, state)
  show({ msg }, time, state)
end

local function reply_lines()
  local f = d.side_file('reply')
  if vim.fn.filereadable(f) == 0 then
    return {}
  end
  local out = {}
  for _, l in ipairs(vim.fn.readfile(f)) do
    if not l:match('^%s*$') and #out < 12 then
      out[#out + 1] = l
    end
  end
  return out
end

function M.show_reply(time)
  local lines = reply_lines()
  if #lines == 0 then
    M.notice('No reply from Claude yet', 3000, 'idle')
    return
  end
  spin_close()
  spin_hold = true
  show(lines, time, 'done', time > 0 and 300 or 50)
end

-- ── sending to Claude ──────────────────────────────────────────────────────
local flush

-- Exit codes are bridge.sh's: 3 = Claude waits on a prompt in its pane,
-- 4 = Claude still starting. Both are retried every 3s for 5 minutes.
local function sent(code, err)
  if code == 0 then
    table.remove(pending, 1)
    local since = awaiting_since
    vim.defer_fn(function()
      await_timeout(since)
    end, 10000)
    flush()
    return
  end
  awaiting = false
  if (code == 3 or code == 4) and retries < 100 then
    retries = retries + 1
    if retries == 1 then
      M.notice(code == 3 and 'Claude is waiting on a prompt in its pane; will resend'
        or 'Claude is still starting; will resend', 5000, 'fail')
    end
    vim.defer_fn(flush, 3000)
    return
  end
  pending = {}
  local msg = vim.trim((err or ''):gsub('\n', ' '))
  M.notice('✗ Not sent: ' .. vim.fn.strcharpart(msg, 0, 61), 8000, 'fail')
end

flush = function()
  if #pending == 0 then
    return
  end
  -- Follow Claude from before the prompt goes out: the watcher can report
  -- "working" before this send's exit callback runs
  awaiting, seen_busy, awaiting_since = true, false, uv.hrtime()
  -- The box's timer counts from sending, like Claude Code's own
  work_start = os.time()
  vim.system({ 'bash', d.script('bridge.sh'), 'send', d.agent, pending[1] }, { text = true, stdout = false },
    function(obj)
      vim.schedule(function()
        sent(obj.code, obj.stderr)
      end)
    end)
end

function M.send(msg)
  if d.agent == '' then
    d.warn('Not linked to a Claude pane')
    return
  end
  spin_hold = false
  pending[#pending + 1] = msg
  if #pending == 1 then
    retries = 0
    flush()
  end
end

-- ── saving ─────────────────────────────────────────────────────────────────
local autosaving = false

-- Silent autosave keeps the file in sync without notifying Claude
function M.autosave()
  if not d.valid() then
    return
  end
  autosaving = true
  pcall(vim.api.nvim_buf_call, d.buf, function()
    vim.cmd('silent! update')
  end)
  autosaving = false
end

-- An explicit save (Ctrl+S, :w) tells Claude to look; autosaves are skipped
-- via the flag above
function M.on_write(buf)
  if buf == d.buf and not autosaving then
    M.send('[draft] saved "' .. d.name() .. '"')
  end
end

-- ── preview ────────────────────────────────────────────────────────────────
function M.toggle_preview()
  if not d.dest():match('^linear') then
    d.warn('Preview is for Markdown drafts (linear, linear-doc)')
    return
  end
  local self = vim.env.HERDR_PANE_ID or ''
  if d.agent == '' or self == '' then
    d.warn('Preview needs herdr and a linked Claude pane')
    return
  end
  M.autosave()
  local args = vim.fn.filereadable(d.side_file('preview')) == 1 and { 'off', d.path() }
    or { 'on', d.path(), d.agent, self }
  vim.system(vim.list_extend({ 'bash', d.script('preview.sh') }, args), { stdout = false, stderr = false })
end

-- ── polling: Claude's edits, replies and preview state ─────────────────────
local reply_mtime
M.reloaded = false

local function mtime(f)
  local st = uv.fs_stat(f)
  return st and (st.mtime.sec .. '.' .. st.mtime.nsec) or ''
end

local function check_reload()
  local views = {}
  for _, win in ipairs(d.wins()) do
    views[win] = vim.api.nvim_win_call(win, vim.fn.winsaveview)
  end
  M.reloaded = false
  vim.cmd('silent! checktime')
  if not M.reloaded then
    return
  end
  for win, v in pairs(views) do
    if vim.api.nvim_win_is_valid(win) then
      vim.api.nvim_win_call(win, function()
        vim.fn.winrestview(v)
      end)
    end
  end
  local msg = 'Reloaded: Claude edited the draft (Ctrl+Z undoes it)'
  if vim.o.columns - 12 < #msg then
    msg = 'Reloaded (Ctrl+Z undoes it)'
  end
  d.warn(msg)
end

function M.poll()
  if not d.valid() then
    return
  end
  if vim.fn.mode() ~= 'c' then
    check_reload()
  end
  look.spacer()
  local p = vim.fn.filereadable(d.side_file('preview')) == 1
  if p ~= d.preview_on then
    d.preview_on = p
    vim.cmd.redrawtabline()
    M.spin()
  end
  local m = mtime(d.side_file('reply'))
  if reply_mtime == nil then
    reply_mtime = m
  elseif m ~= reply_mtime then
    reply_mtime = m
    if m ~= '' then
      M.show_reply(12000)
    end
  end
end

function M.on_resize()
  box.reposition(spin)
  box.reposition(note)
end

return M
