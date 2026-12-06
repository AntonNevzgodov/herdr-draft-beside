;; extends

; Slack's mrkdwn reads *text* as bold and _text_ as italic, where Markdown
; reads both as italic (@markup.italic). These captures tell them apart. Only
; a Slack draft's window gives them a look (preview.lua); elsewhere they have
; none.
((emphasis
  .
  (emphasis_delimiter) @_open) @slack.bold
  (#eq? @_open "*"))

((emphasis
  .
  (emphasis_delimiter) @_open) @slack.italic
  (#eq? @_open "_"))
