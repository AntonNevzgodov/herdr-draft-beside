local str = require('render-markdown.lib.str')

---@class render.md.Display
local M = {}

---@param context render.md.request.Context
---@param marks render.md.Mark[]
---@param node render.md.Node
---@return render.md.mark.Line
function M.prefix(context, marks, node)
    local _, source = node:line('first', 0)
    source = source and source:sub(1, node.start_col) or ''

    local overlays = {} ---@type render.md.Mark[]
    for _, mark in ipairs(marks) do
        local opts = mark.opts
        if
            mark.start_row == node.start_row
            and mark.start_col < #source
            and opts.end_col
            and opts.end_col <= #source
            and opts.virt_text
            and opts.virt_text_pos == 'overlay'
        then
            overlays[#overlays + 1] = mark
        end
    end
    table.sort(overlays, function(a, b)
        return a.start_col < b.start_col
    end)

    local line, col = context.config:line(), 0
    for _, mark in ipairs(overlays) do
        if mark.start_col >= col then
            line:text(source:sub(col + 1, mark.start_col))
                :extend(mark.opts.virt_text)
            col = mark.opts.end_col
        end
    end
    return line:text(source:sub(col + 1)):get()
end

---draft-beside: with cols, each character of the result appends to it the
---source column it shows (inline text and a concealed range's replacement
---the column they sit at)
---@param context render.md.request.Context
---@param body render.md.node.Body
---@param cols? integer[]
---@return render.md.mark.Line
function M.line(context, body, cols)
    local line = context.config:line()
    ---@param text string
    ---@param col integer
    ---@param advance boolean whether each character moves the column on
    local function track(text, col, advance)
        if not cols then
            return
        end
        for _, char in ipairs(str.chars(text)) do
            cols[#cols + 1] = col
            if advance then
                col = col + #char
            end
        end
    end
    ---@param value { line: render.md.mark.Line }
    ---@param col integer
    local function inline_text(value, col)
        line:extend(value.line)
        for _, text in ipairs(value.line) do
            track(text[1], col, false)
        end
    end
    ---@type table<integer, true>
    local boundaries = {
        [body.start_col] = true,
        [body.end_col] = true,
    }
    ---@param col integer
    local function boundary(col)
        if col > body.start_col and col < body.end_col then
            boundaries[col] = true
        end
    end

    local inline = context.inline:get(body, true)
    local highlights = context.highlights:line(body.start_row)

    for _, value in ipairs(inline) do
        boundary(value.col)
    end
    for _, range in ipairs(highlights.groups) do
        boundary(range[1])
        boundary(range[2])
    end
    for _, range in ipairs(highlights.conceals) do
        boundary(range[1])
        boundary(range[2])
    end

    local columns = vim.tbl_keys(boundaries)
    table.sort(columns)

    for i = 1, #columns - 1 do
        local col, stop = columns[i], columns[i + 1]
        for _, value in ipairs(inline) do
            if value.col == col then
                inline_text(value, col)
            end
        end
        local groups = { context.config.padding.highlight } ---@type render.md.mark.Hl[]
        for _, range in ipairs(highlights.groups) do
            if col >= range[1] and col < range[2] then
                local group = range.highlight
                if type(group) == 'table' then
                    vim.list_extend(groups, group)
                else
                    groups[#groups + 1] = group
                end
            end
        end
        local hidden = false
        for _, range in ipairs(highlights.conceals) do
            if col >= range[1] and col < range[2] then
                hidden = true
                if col == math.max(range[1], body.start_col) then
                    local replacement =
                        context.conceal:replacement(range.replacement)
                    line:text(replacement, groups)
                    track(replacement, col, false)
                end
                break
            end
        end
        if not hidden then
            local text =
                body.text:sub(col - body.start_col + 1, stop - body.start_col)
            line:text(text, groups)
            track(text, col, true)
        end
    end
    for _, value in ipairs(inline) do
        if value.col == body.end_col then
            inline_text(value, body.end_col)
        end
    end
    return line:get()
end

return M
