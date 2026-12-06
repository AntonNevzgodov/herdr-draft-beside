-- Kitty graphics with Unicode placeholders. An image is sent once as a virtual
-- placement (U=1, cols x rows cells); text cells holding U+10EEEE whose 24-bit
-- foreground colour is the image id then show it, so redraws never disturb it.
-- A cell's diacritics name the image row and column it shows: a sprite sheet,
-- its frames stacked one cell row each, animates by changing the row alone.
local M = {}

local PH = '\u{10EEEE}'

-- Kitty's row/column diacritics, in order (its rowcolumn-diacritics.txt); the
-- first M.MAX_ROWS of them
local DIACRITICS = {
  0x0305, 0x030D, 0x030E, 0x0310, 0x0312, 0x033D, 0x033E, 0x033F, 0x0346, 0x034A, 0x034B, 0x034C, 0x0350,
  0x0351, 0x0352, 0x0357, 0x035B, 0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369, 0x036A, 0x036B,
  0x036C, 0x036D, 0x036E, 0x036F, 0x0483, 0x0484, 0x0485, 0x0486, 0x0487, 0x0592, 0x0593, 0x0594, 0x0595,
  0x0597, 0x0598, 0x0599, 0x059C, 0x059D, 0x059E, 0x059F, 0x05A0, 0x05A1, 0x05A8, 0x05A9, 0x05AB, 0x05AC,
  0x05AF, 0x05C4, 0x0610, 0x0611, 0x0612, 0x0613, 0x0614, 0x0615, 0x0616, 0x0617, 0x0657, 0x0658,
}
M.MAX_ROWS = #DIACRITICS

for n, code in ipairs(DIACRITICS) do
  DIACRITICS[n] = vim.fn.nr2char(code)
end

-- One row of an image, cols cells wide: the row and column 0 diacritics on
-- the first cell; the following cells continue it
function M.cells(cols, row)
  return PH .. DIACRITICS[(row or 0) + 1] .. DIACRITICS[1] .. string.rep(PH, (cols or 2) - 1)
end

-- Send a PNG as a cols x rows-cell virtual placement with the given image id.
-- nvim_ui_send writes to the terminal the TUI runs in, past Neovim's grid.
function M.send_image(file, id, cols, rows)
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
    local ctrl = k == 0 and ('a=T,U=1,f=100,t=d,i=%d,c=%d,r=%d,q=2,m=%d'):format(id, cols, rows or 1, more)
      or ('m=' .. more)
    out[#out + 1] = '\27_G' .. ctrl .. ';' .. data:sub(k * 4096 + 1, (k + 1) * 4096) .. '\27\\'
  end
  vim.api.nvim_ui_send(table.concat(out))
  return true
end

return M
