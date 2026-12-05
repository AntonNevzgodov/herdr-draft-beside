-- Kitty graphics with Unicode placeholders. An image is sent once as a virtual
-- placement (U=1, cols x 1 cells); text cells holding U+10EEEE whose 24-bit
-- foreground colour is the image id then show it, so redraws never disturb it.
local M = {}

local PH = '\u{10EEEE}'

-- Row 0 / column 0 diacritics on the first cell; the following cells continue it
function M.cells(cols)
  return PH .. '\u{0305}\u{0305}' .. string.rep(PH, (cols or 2) - 1)
end

-- Send a PNG as a cols x 1-cell virtual placement with the given image id.
-- nvim_ui_send writes to the terminal the TUI runs in, past Neovim's grid.
function M.send_image(file, id, cols)
  local f = io.open(file, 'rb')
  if not f then
    return false
  end
  local data = vim.base64.encode(f:read('*a'))
  f:close()
  local n = math.ceil(#data / 4096)
  local out = {}
  for k = 0, n - 1 do
    local more = k < n - 1 and 1 or 0
    local ctrl = k == 0 and ('a=T,U=1,f=100,t=d,i=%d,c=%d,r=1,q=2,m=%d'):format(id, cols, more) or ('m=' .. more)
    out[#out + 1] = '\27_G' .. ctrl .. ';' .. data:sub(k * 4096 + 1, (k + 1) * 4096) .. '\27\\'
  end
  vim.api.nvim_ui_send(table.concat(out))
  return true
end

return M
