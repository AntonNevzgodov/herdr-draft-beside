local str = require('render-markdown.lib.str')

---@class render.md.request.inline.Value
---@field col integer
---@field line render.md.mark.Line

---@class render.md.request.Inline
---@field private values table<integer, render.md.request.inline.Value[]>
local Inline = {}
Inline.__index = Inline

---Inline virtual text from outside this plugin, set by the embedding editor
---(draft-beside): called with the buffer and add(row, col, line) for each
---render, so widths and redrawn lines include it
---@type fun(buf: integer, add: fun(row: integer, col: integer, line: render.md.mark.Line))?
Inline.extra = nil

---@return render.md.request.Inline
function Inline.new()
    local self = setmetatable({}, Inline)
    self.values = {}
    return self
end

---@param row integer
---@param value render.md.request.inline.Value
function Inline:add(row, value)
    if #value.line == 0 then
        return
    end
    if not self.values[row] then
        self.values[row] = {}
    end
    local values = self.values[row]
    values[#values + 1] = value
end

---@param body render.md.node.Body
---@return integer
function Inline:width(body)
    local result = 0
    for _, value in ipairs(self:get(body)) do
        result = result + str.line_width(value.line)
    end
    return result
end

---@param body render.md.node.Body
---@param include_end? boolean
---@return render.md.request.inline.Value[]
function Inline:get(body, include_end)
    local result = {} ---@type render.md.request.inline.Value[]
    local values = self.values[body.start_row] or {}
    for _, value in ipairs(values) do
        local end_col = body.end_col + (include_end and 1 or 0)
        if value.col >= body.start_col and value.col < end_col then
            result[#result + 1] = value
        end
    end
    return result
end

return Inline
