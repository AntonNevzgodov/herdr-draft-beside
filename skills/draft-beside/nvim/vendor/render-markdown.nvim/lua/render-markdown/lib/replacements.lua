local str = require('render-markdown.lib.str')

local M = {}

---draft-beside: per buffer, the groups of replacing lines on show, each with
---the sources of its lines, the visible row after them (next_row, where
---Neovim puts a click on them) and the row they are the filler of
---(fill_row), for a click on one
---@type table<integer, render.md.Mark[]>
M.shown = {}

---Virtual lines on concealed rows are hidden by Neovim.
---Move them above the next visible row while grouping.
---draft-beside: below the previous visible row instead, when there is one.
---Neovim 0.12 cannot scroll up past virtual lines above a row that follows
---concealed rows: the view snaps back down to that row.
---draft-beside: with a gutter, the lines start at the window's left edge,
---each behind gutter(row, first), the line number on a row's first line.
---@param visible render.md.Mark[]
---@param line_count integer
---@param gutter? fun(row: integer, first: boolean): render.md.mark.Line
---@return render.md.Mark[]
function M.resolve(visible, line_count, gutter)
    local marks = {} ---@type render.md.Mark[]
    for _, mark in ipairs(visible) do
        if mark.replace then
            marks[#marks + 1] = mark
        end
    end
    table.sort(marks, function(a, b)
        return a.start_row < b.start_row
    end)
    if #marks == 0 then
        return {}
    end

    local hidden = {} ---@type table<integer, true>
    for _, mark in ipairs(visible) do
        if mark.opts.conceal_lines then
            local end_row = mark.opts.end_row or mark.start_row
            if end_row > mark.start_row and mark.opts.end_col == 0 then
                end_row = end_row - 1
            end
            for row = mark.start_row, end_row do
                hidden[row] = true
            end
        end
    end

    local groups = {} ---@type render.md.Mark[]
    for _, mark in ipairs(marks) do
        local next_row = mark.start_row + 1
        while next_row < line_count and hidden[next_row] do
            next_row = next_row + 1
        end
        local previous = mark.start_row - 1
        while previous >= 0 and hidden[previous] do
            previous = previous - 1
        end
        local above = previous < 0
        local row = above and next_row or previous
        local group = groups[#groups]
        if not group or group.start_row ~= row then
            group = {
                conceal = true,
                start_row = row,
                start_col = 0,
                opts = {
                    virt_lines = {},
                    virt_lines_above = above,
                    virt_lines_leftcol = gutter ~= nil or nil,
                    strict = false,
                },
                next_row = next_row,
                fill_row = above and next_row or previous + 1,
            }
            groups[#groups + 1] = group
        end
        group.sources = group.sources or {}
        for i, line in ipairs(mark.replace) do
            local margin = 0
            if gutter then
                local left = gutter(mark.start_row, i == 1)
                margin = str.line_width(left)
                line = vim.list_extend(left, line)
            end
            table.insert(group.opts.virt_lines, line)
            local source = mark.sources and mark.sources[i]
            ---@type render.md.mark.Source
            group.sources[#group.opts.virt_lines] = {
                row = mark.start_row,
                offset = margin + (source and source.offset or 0),
                units = source and source.units or {},
                stop = source and source.stop or 0,
            }
        end
    end
    return groups
end

return M
