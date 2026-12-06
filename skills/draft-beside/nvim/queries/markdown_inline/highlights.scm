;; extends

; Slack's mrkdwn reads *text* as bold and _text_ as italic, where Markdown
; reads both as italic (@markup.italic). These captures tell them apart. Only
; a Slack draft's window in rich mode gives them a look (rich.lua); elsewhere
; they have none.
((emphasis
  .
  (emphasis_delimiter) @_open) @mrkdwn.bold
  (#eq? @_open "*"))

((emphasis
  .
  (emphasis_delimiter) @_open) @mrkdwn.italic
  (#eq? @_open "_"))
