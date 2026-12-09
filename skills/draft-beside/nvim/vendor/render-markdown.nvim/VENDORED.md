# render-markdown.nvim

Copied from [render-markdown.nvim](https://github.com/MeanderingProgrammer/render-markdown.nvim)
v8.15.0 (commit `b3d6a251f7755a7095e637db387e2b8eb6964ca7`), MIT licensed (see LICENSE). Only
`lua/`, `plugin/` and `LICENSE` are kept. The editor's rich mode (`draft_beside/rich.lua`) loads
this copy, and draft-beside changes it where rich mode needs to:

- `request/highlights.lua`: `Highlights.extra`, highlights from outside treesitter (the draft's
  ⟦notes⟧, mentions and links) for the table cells the plugin redraws
- `request/inline.lua`, `request/context.lua`: `Inline.extra`, inline virtual text from outside
  (the mascot before a note), counted in widths and drawn in redrawn cells
- `render/markdown/quote.lua`, `settings.lua`: `quote.flat`, nested quotes drawn as one, as Slack
  shows them
- `render/markdown/bullet.lua`, `settings.lua`: `column` in the bullet context, the marker's column
  in its line, so list items can be padded to a fixed column per depth
- `render/markdown/heading.lua`, `settings.lua`: `heading.above` and `heading.below` as a list per
  level, `''` for no line on that side, `heading.border_highlight` for that line when the
  heading has no background, and `heading.below_start`, per level, the line's first characters in
  place of the repeated one (a corner joining a bar before the heading), and
  `heading.repeat_linebreak`, an inline icon repeated on a wrapped heading's later rows
