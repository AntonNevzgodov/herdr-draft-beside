-- Test harness for the Neovim client: drives real key input (nvim_input, so
-- keys arrive as typed and go through mappings) and lets the main loop run
-- between keys, so scheduled callbacks, timers and CursorHoldI fire as they do
-- in the terminal.
--
-- Buffer states are written as text with markers:
--   "hello |world"     typing (insert mode), cursor before "w"
--   "hello [world>"    Select mode, "world" selected, cursor at its end
--   "hello <world]"    the same selection, cursor at its start
--   "{n}hello |world"  any other mode is named in braces (always a failure
--                      for the editing window)
-- Lines are joined with "\n".
local T = {}

local api = vim.api
local tests = {}
local co

-- Results go to $TEST_RESULTS (run.sh prints it); Neovim's own messages
-- would mix with them on the terminal
local function out(s)
  local f = assert(io.open(vim.env.TEST_RESULTS, 'a'))
  f:write(s)
  f:close()
end

function T.wait(ms)
  local me = coroutine.running()
  vim.defer_fn(function()
    local ok, err = coroutine.resume(me)
    if not ok then
      out('harness error: ' .. tostring(err) .. '\n')
      vim.cmd('cquit 2')
    end
  end, ms or 40)
  coroutine.yield()
end

-- Waits up to ms for cond() to hold
function T.wait_for(cond, ms)
  local deadline = vim.uv.now() + (ms or 2000)
  while not cond() and vim.uv.now() < deadline do
    T.wait(20)
  end
  return cond()
end

-- Keys in Neovim notation ("<S-Right>", "<M-r>"), as if typed. Ctrl+C
-- goes in as typed typeahead: through nvim_input a headless Neovim treats it
-- as an interrupt, while the terminal UI hands it to its mapping.
function T.press(keys, ms)
  if keys:find('<C-c>', 1, true) then
    api.nvim_feedkeys(vim.keycode(keys), 'mt', false)
  else
    api.nvim_input(keys)
  end
  T.wait(ms)
end

-- Literal text, typed key by key
function T.type(text)
  T.press((text:gsub('<', '<LT>')))
end

local function parse(text)
  local lines = vim.split(text, '\n', { plain = true })
  local marks = {}
  for r, l in ipairs(lines) do
    while true do
      local i, ch = l:find('[|%[%]<>]')
      if not i then
        break
      end
      ch = l:sub(i, i)
      marks[ch] = { r, i - 1 }
      l = l:sub(1, i - 1) .. l:sub(i + 1)
    end
    lines[r] = l
  end
  return lines, marks
end

function T.render()
  local mode = api.nvim_get_mode().mode
  local lines = api.nvim_buf_get_lines(0, 0, -1, false)
  local function put(pos, s)
    local l = lines[pos[1]]
    lines[pos[1]] = l:sub(1, pos[2]) .. s .. l:sub(pos[2] + 1)
  end
  local prefix = ''
  if mode == 's' then
    local a, b, cur = require('modeless.edit').range()
    local at_end = cur[1] == b[1] and cur[2] == b[2]
    put(b, at_end and '>' or ']')
    put(a, at_end and '[' or '<')
  else
    if mode ~= 'i' then
      prefix = '{' .. mode .. '}'
    end
    put(api.nvim_win_get_cursor(0), '|')
  end
  return prefix .. table.concat(lines, '\n')
end

-- Sets the buffer and the typing cursor or selection from marked text
function T.set(text)
  local lines, marks = parse(text)
  if api.nvim_get_mode().mode ~= 'i' then
    T.press('<C-\\><C-n>')
  end
  api.nvim_buf_set_lines(0, 0, -1, false, lines)
  local leave = 'require("modeless.edit").leave(%d, %d)'
  if marks['|'] then
    T.press(('<Cmd>lua ' .. leave .. '<CR>'):format(marks['|'][1], marks['|'][2]))
  else
    local anchor, cur = marks['['] or marks[']'], marks['>'] or marks['<']
    T.press(('<Cmd>lua ' .. leave .. '<CR>'):format(anchor[1], anchor[2]))
    T.press(('<C-\\><C-o>v<Cmd>lua vim.api.nvim_win_set_cursor(0, {%d, %d})<CR><C-g>'):format(cur[1], cur[2]))
  end
  local got = T.render()
  if got ~= text then
    error(('set: wanted %q, got %q'):format(text, got), 2)
  end
end

function T.eq(want, got, what)
  if not vim.deep_equal(want, got) then
    error(('%s: wanted %s, got %s'):format(what or 'value', vim.inspect(want), vim.inspect(got)), 2)
  end
end

-- Checks the buffer, cursor or selection and mode against marked text
function T.expect(text, what)
  local got = T.render()
  if got ~= text then
    error(('%s: wanted %q, got %q'):format(what or 'state', text, got), 2)
  end
end

-- One test: name, function. before_each/after_each run around every test.
function T.test(name, fn)
  tests[#tests + 1] = { name = name, fn = fn }
end

T.before_each = function() end
T.after_each = function() end

-- Runs every test in order, prints PASS/FAIL lines and exits non-zero on any
-- failure
function T.run(title)
  co = coroutine.create(function()
    out('── ' .. title .. ' ──\n')
    local failed = 0
    for _, t in ipairs(tests) do
      local ok, err = pcall(function()
        T.before_each()
        t.fn()
      end)
      local ok2, err2 = pcall(T.after_each)
      if ok and not ok2 then
        ok, err = ok2, err2
      end
      if ok then
        out('PASS ' .. t.name .. '\n')
      else
        failed = failed + 1
        out('FAIL ' .. t.name .. '\n     ' .. tostring(err):gsub('\n', '\n     ') .. '\n')
      end
    end
    out(('%d passed, %d failed\n'):format(#tests - failed, failed))
        vim.cmd(failed == 0 and 'qall!' or 'cquit 1')
  end)
  vim.defer_fn(function()
    local ok, err = coroutine.resume(co)
    if not ok then
      out('harness error: ' .. tostring(err) .. '\n')
      vim.cmd('cquit 2')
    end
  end, 100)
  vim.defer_fn(function()
    out('timeout\n')
    vim.cmd('cquit 3')
  end, 300000)
end

-- In-memory clipboard, so tests never touch the system one
function T.fake_clipboard()
  local store = { ['+'] = { {}, 'v' }, ['*'] = { {}, 'v' } }
  vim.g.clipboard = {
    name = 'test',
    copy = {
      ['+'] = function(lines, regtype) store['+'] = { lines, regtype } end,
      ['*'] = function(lines, regtype) store['*'] = { lines, regtype } end,
    },
    paste = {
      ['+'] = function() return store['+'] end,
      ['*'] = function() return store['*'] end,
    },
  }
  return store
end

return T
