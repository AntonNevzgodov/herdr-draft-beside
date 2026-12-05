set nocompatible
set background=dark
" 24-bit colour, so the working box can repeat Claude Code's colours exactly
set termguicolors
let &t_8f = "\<Esc>[38;2;%lu;%lu;%lum"
let &t_8b = "\<Esc>[48;2;%lu;%lu;%lum"
syntax on
set nobackup nowritebackup noswapfile
set wrap linebreak breakindent
set mouse=a ttymouse=sgr
" A click in insert mode leaves insert, so a drag gives a normal visual selection
inoremap <LeftMouse> <Esc><LeftMouse>
set autoread
set updatetime=300
set laststatus=2 showtabline=2
set foldcolumn=1
let &fillchars .= ',eob: ,stl:─,stlnc:─'
" Drop the "written" message so notices fit on one line without a hit-enter prompt
set shortmess+=W
set showcmd
" Esc must register at once (popup prompt, leaving insert mode)
set ttimeout ttimeoutlen=50

" Claude's pane, set by open-draft.sh; messages go there with `herdr agent prompt`
let s:agent = $COLLAB_AGENT_PANE
let s:herdr = executable('herdr') ? 'herdr' : $HERDR_BIN_PATH
" Skill root: this file lives in <root>/vim/
let s:root = fnamemodify(expand('<sfile>:p:h'), ':h')
let s:reply_mtime = -2
let s:preview_on = 0
let s:pending = []
let s:retries = 0

let s:dests = {
      \ 'slack': ['SLACK', '#c49bd6'], 'linear': ['LINEAR COMMENT', '#8f9bf2'],
      \ 'linear-doc': ['LINEAR DOC', '#8f9bf2'], 'email': ['EMAIL', '#ef8a80']}

function! s:Name() abort
  return expand('%:t:r')
endfunction

function! s:Dest() abort
  return matchstr(s:Name(), '^\S\+')
endfunction

" Claude writes its short reply to .<draft name>.reply next to the draft
function! s:ReplyFile() abort
  return expand('%:p:h') . '/.' . s:Name() . '.reply'
endfunction

" preview.sh keeps .<draft name>.preview while glow stands in for Claude's pane
function! s:PreviewFile() abort
  return expand('%:p:h') . '/.' . s:Name() . '.preview'
endfunction

function! s:TogglePreview() abort
  if s:Dest() !~# '^linear'
    echohl WarningMsg | echo 'Preview is for Markdown drafts (linear, linear-doc)' | echohl None
    return
  endif
  if s:agent ==# '' || $HERDR_PANE_ID ==# ''
    echohl WarningMsg | echo 'Preview needs herdr and a linked Claude pane' | echohl None
    return
  endif
  call s:AutoSave()
  let l:args = filereadable(s:PreviewFile()) ? ['off', expand('%:p')]
        \ : ['on', expand('%:p'), s:agent, $HERDR_PANE_ID]
  call job_start(['bash', s:root . '/scripts/preview.sh'] + l:args, {'out_io': 'null', 'err_io': 'null'})
endfunction

" Short notices (send problems, no reply yet) use the same box as replies
function! s:Notice(msg, time, state) abort
  call s:MascotShow(popup_notification([a:msg], extend(s:BoxOpts(), {'time': a:time})), a:state)
endfunction

" ── look: header colour, highlighting, spacer ──────────────────────────────
function! s:Setup() abort
  let l:dest = s:Dest()
  let l:color = get(s:dests, l:dest, ['', '#b0b4bc'])[1]
  " Line numbers only for docs; messages, comments and emails read as prose
  let &l:number = l:dest ==# 'linear-doc'
  if l:dest =~# '^linear' && &l:filetype !=# 'markdown'
    setlocal filetype=markdown
  endif
  if l:dest !~# '^linear'
    syntax clear
  endif
  syntax match collabUrl #https\?://\S\+#
  syntax match collabMention /\(^\|[[:space:](]\)\zs@[[:alnum:]._-]\+/
  if l:dest ==# 'slack'
    syntax match slackBold /\*[^* \t]\([^*]*[^* \t]\)\?\*/
    syntax match slackItalic /\(^\|\s\)\zs_[^_]\+_\ze\($\|\s\|[[:punct:]]\)/
    syntax match slackStrike /\~[^~ ]\([^~]*[^~ ]\)\?\~/
    syntax match slackCode /`[^`]\+`/
    syntax region slackPre start=/```/ end=/```/
    syntax match slackEmoji /:[a-z0-9_+-]\+:/
    syntax match slackQuote /^>.*/
  elseif l:dest ==# 'email'
    syntax match emailHeader /\%<6l^\(To\|Cc\|Bcc\|Subject\):.*/
  endif
  syntax match collabNote #^\s*//.*#
  call s:CtermToGui()
  " Header and status line are transparent
  exe 'hi CollabHead cterm=bold gui=bold guifg=' . l:color . ' guibg=NONE'
  if has_key(s:logos, l:dest)
    exe printf('hi CollabLogo cterm=NONE gui=NONE guifg=#%06x guibg=NONE', s:logos[l:dest][1])
  endif
  hi CollabHeadText cterm=NONE gui=NONE guifg=#e0e2ea guibg=NONE
  hi CollabHeadDim cterm=NONE gui=NONE guifg=#7a7f8a guibg=NONE
  hi CollabBorder cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
  hi StatusLine cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
  hi StatusLineNC cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
  hi CollabStatusText cterm=NONE gui=NONE guifg=#7a7f8a guibg=NONE
  hi TabLineFill cterm=NONE gui=NONE guibg=NONE
  hi FoldColumn guibg=NONE
  hi slackBold cterm=bold gui=bold
  hi slackItalic cterm=italic gui=italic
  hi slackStrike cterm=strikethrough gui=strikethrough
  hi slackCode guifg=#d7af87
  hi link slackPre slackCode
  hi slackEmoji guifg=#767676
  hi slackQuote guifg=#8a8a8a cterm=italic gui=italic
  hi emailHeader guifg=#8a8a8a
  hi collabUrl guifg=#87afd7 cterm=underline gui=underline
  hi collabMention guifg=#87d7ff cterm=bold gui=bold
  hi collabNote guifg=#1c1c1c guibg=#ffd787 cterm=bold gui=bold
  hi CollabSpin guifg=#d77757
  hi CollabSpinText guifg=#eb9f7f
  hi CollabDim guifg=#999999
  hi CollabCursor cterm=NONE gui=NONE guifg=#14161b guibg=#eb9f7f
  call s:Spacer()
endfunction

" A blank virtual line above line 1 separates the header from the text.
" Reloads drop text properties, so the poll re-adds it.
" The group must exist before the prop types reference it
hi CollabBorder cterm=NONE gui=NONE guifg=#3b3f4a guibg=NONE
for s:t in ['collab_spacer']
  if empty(prop_type_get(s:t))
    call prop_type_add(s:t, {'highlight': 'CollabBorder'})
  endif
endfor
function! s:Spacer() abort
  if empty(prop_list(1, {'types': ['collab_spacer']}))
    call prop_add(1, 0, {'type': 'collab_spacer', 'text': ' ', 'text_align': 'above'})
  endif
endfunction

function! s:Esc(s) abort
  return substitute(a:s, '%', '%%', 'g')
endfunction

" ── destination logo in the header (kitty graphics, Unicode placeholders) ───
" The PNG is sent once as a virtual placement (U=1, 2x1 cells). The header then
" prints two U+10EEEE placeholder cells whose foreground colour is the image id,
" and the terminal paints the logo over them, so vim redraws never disturb it.
let s:logos = {'slack': ['slack.png', 0x4c0001], 'linear': ['linear.png', 0x4c0002],
      \ 'linear-doc': ['linear.png', 0x4c0002], 'email': ['gmail.png', 0x4c0003]}
let s:logo_sent = 0

function! s:LogoCells(...) abort
  " Row 0 / column 0 diacritics on the first cell; the following cells continue it
  return nr2char(0x10EEEE) . nr2char(0x305) . nr2char(0x305) . repeat(nr2char(0x10EEEE), get(a:, 1, 2) - 1)
endfunction

" Send a PNG as a cols x 1-cell virtual placement with the given image id
function! s:SendImage(file, id, cols) abort
  let l:data = substitute(system('base64 < ' . shellescape(a:file)), '\_s', '', 'g')
  let l:n = (len(l:data) + 4095) / 4096
  for l:k in range(l:n)
    let l:more = l:k < l:n - 1
    let l:ctrl = l:k == 0 ? printf('a=T,U=1,f=100,t=d,i=%d,c=%d,r=1,q=2,m=%d', a:id, a:cols, l:more)
          \ : printf('m=%d', l:more)
    call echoraw("\e_G" . l:ctrl . ';' . l:data[l:k * 4096 : l:k * 4096 + 4095] . "\e\\")
  endfor
endfunction

function! s:SendLogo() abort
  let l:logo = get(s:logos, s:Dest(), [])
  let l:file = empty(l:logo) ? '' : s:root . '/assets/logos/' . l:logo[0]
  if l:file ==# '' || !filereadable(l:file)
    return
  endif
  call s:SendImage(l:file, l:logo[1], 2)
  let s:logo_sent = 1
  redrawtabline
endfunction

" ── mascot beside the box title (flipbook over kitty placeholders) ─────────
" assets/mascot/frames.json lists each state's frames and delays (ms). Every frame is
" sent once as its own image; a 2-cell overlay popup sits on the box's top
" border and is recoloured to the next frame's image id on a timer. The overlay
" follows the box as it moves and closes with it.
let s:mascot = {}
let s:mascot_box = 0
let s:mascot_state = ''
let s:mascot_pop = 0
let s:mascot_frame = 0
let s:mascot_timer = 0

function! s:MascotLoad() abort
  let l:f = s:root . '/assets/mascot/frames.json'
  if !filereadable(l:f)
    return
  endif
  let s:mascot = json_decode(join(readfile(l:f), ''))
  let l:id = 0x4d0200
  for l:m in values(s:mascot)
    let l:m.ids = []
    for l:png in l:m.frames
      call s:SendImage(s:root . '/assets/mascot/' . l:png, l:id, get(l:m, 'cols', 2))
      exe printf('hi CollabM%x cterm=NONE gui=NONE guifg=#%06x guibg=NONE', l:id, l:id)
      call add(l:m.ids, l:id)
      let l:id += 1
    endfor
  endfor
endfunction

function! s:MascotShow(box, state) abort
  if !has_key(s:mascot, a:state) || !a:box
    return
  endif
  if a:box == s:mascot_box && a:state ==# s:mascot_state && s:mascot_timer
    return
  endif
  call timer_stop(s:mascot_timer)
  let [s:mascot_box, s:mascot_state, s:mascot_frame] = [a:box, a:state, 0]
  call s:MascotTick(0)
endfunction

function! s:MascotHide() abort
  call timer_stop(s:mascot_timer)
  if s:mascot_pop
    call popup_close(s:mascot_pop)
  endif
  let [s:mascot_timer, s:mascot_pop, s:mascot_box, s:mascot_state] = [0, 0, 0, '']
endfunction

function! s:MascotTick(t) abort
  let s:mascot_timer = 0
  let l:pos = s:mascot_box ? popup_getpos(s:mascot_box) : {}
  if empty(l:pos) || !l:pos.visible
    call s:MascotHide()
    return
  endif
  let l:m = s:mascot[s:mascot_state]
  let l:k = s:mascot_frame % len(l:m.ids)
  let l:where = {'line': l:pos.line, 'col': l:pos.col + 2}
  let l:look = {'highlight': printf('CollabM%x', l:m.ids[l:k]),
        \ 'zindex': popup_getoptions(s:mascot_box).zindex + 1}
  if s:mascot_pop && !empty(popup_getpos(s:mascot_pop))
    call popup_move(s:mascot_pop, l:where)
    call popup_setoptions(s:mascot_pop, l:look)
  else
    let s:mascot_pop = popup_create(s:LogoCells(get(l:m, 'cols', 2)), extend(l:where, l:look))
  endif
  let s:mascot_frame += 1
  let l:delay = len(l:m.ids) > 1 ? get(l:m.delays, l:k, 100) : 250
  let s:mascot_timer = timer_start(l:delay, function('s:MascotTick'))
endfunction

function! CollabHeader() abort
  let l:dest = s:Dest()
  let l:rest = s:Name()[strlen(l:dest) + 1:]
  let l:target = trim(matchstr(l:rest, '^[^(]*'))
  let l:gist = matchstr(l:rest, '(\zs.*\ze)')
  let l:label = get(s:dests, l:dest, [toupper(l:dest)])[0]
  let l:icon = s:logo_sent ? '%#CollabLogo#' . s:LogoCells() . '%#CollabHead# ' : '✎ '
  let l:dot = '%#CollabHeadDim# · '
  let l:parts = filter([l:target, l:gist], 'v:val !=# ""')
  let l:rest = len(l:parts) == 2
        \ ? '%#CollabHeadText#' . s:Esc(l:parts[0]) . l:dot . s:Esc(l:parts[1])
        \ : '%#CollabHeadText#' . join(map(l:parts, 's:Esc(v:val)'))
  return '%#CollabHead# ' . l:icon . l:label . (empty(l:parts) ? '' : l:dot . l:rest)
        \ . '%<%=%#CollabHead#' . (s:preview_on ? '◉ preview ' : '')
endfunction
set tabline=%!CollabHeader()

" ── Claude's live state, pushed by herdr, feeds the working box ────────────
" herdr pushes the Claude pane's status changes over its socket; one
" `agent get` on connect fills in the status before the first change.
let s:agent_state = ''
let s:ev_ch = 0
let s:ev_open = 0
let s:ev_retry = 0
" This draft follows Claude only between its own request and Claude finishing,
" so requests from the Claude pane or other drafts don't show up here.
" s:seen_busy guards the moment before Claude picks the request up.
let s:awaiting = 0
let s:seen_busy = 0
let s:awaiting_since = 0

" ch_open rejects 'waittime' for unix sockets
function! s:EvConnect(...) abort
  let s:ev_retry = 0
  if s:ev_open || s:agent ==# '' || $HERDR_SOCKET_PATH ==# ''
    return
  endif
  let s:ev_ch = ch_open('unix:' . $HERDR_SOCKET_PATH, {'mode': 'nl',
        \ 'callback': function('s:EvMsg'), 'close_cb': function('s:EvClosed')})
  if ch_status(s:ev_ch) !=# 'open'
    call s:EvRetry()
    return
  endif
  let s:ev_open = 1
  call ch_sendraw(s:ev_ch, json_encode({'id': 'collab', 'method': 'events.subscribe',
        \ 'params': {'subscriptions': [{'type': 'pane.agent_status_changed', 'pane_id': s:agent}]}}) . "\n")
  let s:get_out = []
  call job_start([s:herdr, 'agent', 'get', s:agent], {
        \ 'out_cb': {ch, msg -> add(s:get_out, msg)}, 'err_io': 'null',
        \ 'exit_cb': function('s:AgentGot')})
endfunction

function! s:EvRetry() abort
  if !s:ev_retry
    let s:ev_retry = timer_start(2000, function('s:EvConnect'))
  endif
endfunction

" herdr closes a subscription that falls behind; reconnecting resyncs it
function! s:EvClosed(ch) abort
  let s:ev_open = 0
  call s:EvRetry()
endfunction

function! s:EvMsg(ch, msg) abort
  try
    let l:m = json_decode(a:msg)
  catch
    return
  endtry
  if type(l:m) != v:t_dict
    return
  elseif get(l:m, 'event', '') ==# 'pane.agent_status_changed'
    call s:SetState(get(l:m.data, 'agent_status', ''))
  elseif has_key(l:m, 'error')
    call ch_close(a:ch)
    call s:EvClosed(a:ch)
  endif
endfunction

function! s:AgentGot(job, status) abort
  try
    call s:SetState(json_decode(join(s:get_out, ''))['result']['agent']['agent_status'])
  catch
  endtry
endfunction

function! s:SetState(state) abort
  if a:state ==# ''
    return
  endif
  if s:awaiting && index(['working', 'blocked'], a:state) >= 0
    let s:seen_busy = 1
  elseif s:awaiting && s:seen_busy
    let s:awaiting = 0
  endif
  let s:agent_state = a:state
  if a:state !=# 'working'
    let [s:spinner, s:spinner_missing] = ['', 0]
  elseif !s:read_timer
    call s:ScreenTick(0)
  endif
  call s:SpinPopup()
  redrawtabline
endfunction

" A request that Claude never picks up stops being followed after 10s idle.
" While Claude is still busy with something else the request waits its turn.
function! s:AwaitTimeout(since) abort
  if !s:awaiting || s:seen_busy || s:awaiting_since != a:since
    return
  elseif index(['working', 'blocked'], s:agent_state) >= 0
    let l:since = a:since
    call timer_start(10000, {-> s:AwaitTimeout(l:since)})
  else
    let s:awaiting = 0
    call s:SpinPopup()
  endif
endfunction

" ── spinner text, read from Claude's screen while it works on this draft ───
" herdr reports a screen match only once, so the changing spinner line is
" read every 300ms. Status never depends on this read.
let s:reading = 0
let s:read_timer = 0
let s:spinner_missing = 0

function! s:ScreenTick(t) abort
  let s:read_timer = 0
  if s:reading || !s:awaiting || s:agent_state !=# 'working'
    return
  endif
  let s:reading = 1
  let s:read_out = []
  call job_start([s:herdr, 'pane', 'read', s:agent, '--source', 'visible', '--format', 'ansi'], {
        \ 'out_cb': {ch, msg -> add(s:read_out, msg)}, 'err_io': 'null',
        \ 'exit_cb': function('s:ScreenGot')})
endfunction

" Claude Code's spinner line looks like "✻ Leavening… (19s · ↓ 1.5k tokens)".
" The screen is read with colours so the box can repeat Claude Code's own.
function! s:ScreenGot(job, status) abort
  let s:reading = 0
  if s:agent_state !=# 'working'
    return
  endif
  let s:spinner = ''
  let s:spinner_ansi = ''
  for l:raw in reverse(copy(s:read_out))
    let l:line = substitute(l:raw, '\e\[[0-9;:]*m\|\r', '', 'g')
    if l:line =~# '^\S \S\+…' && l:line !~# '^⏺'
      let s:spinner = trim(l:line)
      let s:spinner_ansi = l:raw
      break
    endif
  endfor
  let s:spinner_missing = s:spinner ==# ''
  call s:SpinPopup()
  redrawtabline
  if !s:read_timer
    let s:read_timer = timer_start(300, function('s:ScreenTick'))
  endif
endfunction

" Hex colour for an xterm-256 index (16 base colours, 6x6x6 cube, grey ramp).
" The base colours come from Ghostty's current theme, so 24-bit mode keeps the
" terminal's look; xterm defaults when Ghostty isn't available.
let s:base16 = ['#000000', '#cd0000', '#00cd00', '#cdcd00', '#0000ee', '#cd00cd', '#00cdcd', '#e5e5e5',
      \ '#7f7f7f', '#ff0000', '#00ff00', '#ffff00', '#5c5cff', '#ff00ff', '#00ffff', '#ffffff']
let s:ghostty = exepath('ghostty')
if s:ghostty ==# '' && $GHOSTTY_RESOURCES_DIR !=# ''
  let s:ghostty = fnamemodify($GHOSTTY_RESOURCES_DIR, ':h:h') . '/MacOS/ghostty'
endif
if executable(s:ghostty)
  for s:l in systemlist(shellescape(s:ghostty) . ' +show-config')
    let s:m = matchlist(s:l, '^palette = \(\d\+\)=\(#\x\{6}\)')
    if !empty(s:m) && str2nr(s:m[1]) < 16
      let s:base16[str2nr(s:m[1])] = s:m[2]
    endif
  endfor
endif
function! s:Idx2Hex(n) abort
  if a:n < 16
    return s:base16[a:n]
  elseif a:n < 232
    let l:lv = [0, 95, 135, 175, 215, 255]
    let l:i = a:n - 16
    return printf('#%02x%02x%02x', l:lv[l:i / 36], l:lv[l:i / 6 % 6], l:lv[l:i % 6])
  endif
  let l:g = 8 + 10 * (a:n - 232)
  return printf('#%02x%02x%02x', l:g, l:g, l:g)
endfunction

" In 24-bit mode vim draws its built-in groups with their gui colours, which
" differ from the terminal theme the cterm ones pick up. Copy each group's cterm
" colours and attributes into its gui ones so the drafts keep their look.
function! s:CtermToGui() abort
  for l:h in hlget()
    if has_key(l:h, 'linksto') || !(has_key(l:h, 'ctermfg') || has_key(l:h, 'ctermbg') || has_key(l:h, 'cterm'))
      continue
    endif
    let l:fg = get(l:h, 'ctermfg', '') =~# '^\d\+$' ? s:Idx2Hex(str2nr(l:h.ctermfg)) : 'NONE'
    let l:bg = get(l:h, 'ctermbg', '') =~# '^\d\+$' ? s:Idx2Hex(str2nr(l:h.ctermbg)) : 'NONE'
    let l:attr = join(keys(get(l:h, 'cterm', {})), ',')
    exe printf('hi %s gui=%s guifg=%s guibg=%s', l:h.name, l:attr ==# '' ? 'NONE' : l:attr, l:fg, l:bg)
  endfor
endfunction

" Split an SGR-coloured line into [[text, colour], ...]; colour is a hex string,
" empty for the default
function! s:AnsiSegments(s) abort
  let l:segs = []
  let l:color = ''
  let l:pos = 0
  let l:s = substitute(a:s, '\r', '', 'g')
  while l:pos < strlen(l:s)
    let l:m = matchstrpos(l:s, '\e\[[0-9;:]*m', l:pos)
    let l:end = l:m[1] < 0 ? strlen(l:s) : l:m[1]
    if l:end > l:pos
      call add(l:segs, [strpart(l:s, l:pos, l:end - l:pos), l:color])
    endif
    if l:m[1] < 0
      break
    endif
    let l:c = split(l:m[0][2:-2], '[;:]', 1)
    let l:i = 0
    while l:i < len(l:c)
      if l:c[l:i] ==# '0' || l:c[l:i] ==# '' || l:c[l:i] ==# '39'
        let l:color = ''
      elseif l:c[l:i] ==# '38' && get(l:c, l:i + 1, '') ==# '2' && l:i + 4 < len(l:c)
        let l:color = printf('#%02x%02x%02x', str2nr(l:c[l:i + 2]), str2nr(l:c[l:i + 3]), str2nr(l:c[l:i + 4]))
        let l:i += 4
      elseif l:c[l:i] ==# '38' && get(l:c, l:i + 1, '') ==# '5' && l:i + 2 < len(l:c)
        let l:color = s:Idx2Hex(str2nr(l:c[l:i + 2]))
        let l:i += 2
      elseif l:c[l:i] =~# '^3[0-7]$'
        let l:color = s:Idx2Hex(str2nr(l:c[l:i]) - 30)
      elseif l:c[l:i] =~# '^9[0-7]$'
        let l:color = s:Idx2Hex(str2nr(l:c[l:i]) - 82)
      endif
      let l:i += 1
    endwhile
    let l:pos = l:m[2]
  endwhile
  return l:segs
endfunction

" Popup line with one text property per coloured run
function! s:ColorLine(ansi) abort
  let l:text = ''
  let l:props = []
  for [l:t, l:color] in s:AnsiSegments(a:ansi)
    if l:color !=# ''
      let l:type = 'collab_c' . l:color[1:]
      if empty(prop_type_get(l:type))
        exe 'hi CollabC' . l:color[1:] . ' guifg=' . l:color
        call prop_type_add(l:type, {'highlight': 'CollabC' . l:color[1:]})
      endif
      call add(l:props, {'col': strlen(l:text) + 1, 'length': strlen(l:t), 'type': l:type})
    endif
    let l:text .= l:t
  endfor
  let l:lead = strlen(matchstr(l:text, '^\s*'))
  let l:text = trim(l:text)
  for l:p in l:props
    let l:p.col = max([1, l:p.col - l:lead])
  endfor
  return [{'text': l:text, 'props': filter(l:props, 'v:val.col <= strlen(l:text)')}]
endfunction

" Orange box with Claude's spinner line, bottom right, while it works.
" Replies use the same box, so the spinner turns into the reply; once a
" reply is shown the spinner stays hidden until the next request.
let s:spinner = ''
let s:spinner_ansi = ''
let s:spin_popup = 0
let s:spin_hold = 0
let s:spin_w = 0
hi CollabSpin guifg=#d77757
hi CollabSpinText guifg=#eb9f7f

function! s:BoxOpts() abort
  let l:w = min([72, &columns - 8])
  let l:slot = empty(s:mascot) ? '' : repeat(' ', get(values(s:mascot)[0], 'cols', 2) + 1)
  return {'title': ' ' . l:slot . 'Claude ', 'line': &lines - 2, 'col': &columns - 1, 'pos': 'botright',
        \ 'maxwidth': l:w, 'padding': [0, 1, 0, 1], 'border': [],
        \ 'borderchars': ['─', '│', '─', '│', '╭', '╮', '╯', '╰'],
        \ 'highlight': 'CollabSpinText', 'borderhighlight': ['CollabSpin']}
endfunction

function! s:SpinClose() abort
  if s:spin_popup && !empty(popup_getpos(s:spin_popup))
    call popup_close(s:spin_popup)
  endif
  let s:spin_popup = 0
  let s:spin_w = 0
endfunction

function! s:SpinPopup() abort
  " Preview hides Claude's pane, so an approval prompt there must show here
  if s:preview_on && s:agent_state ==# 'blocked'
    let l:text = '⚠ Claude needs your approval · Ctrl-P to show it'
    let l:line = s:ColorLine("\e[38;2;235;159;127m" . l:text)
    let l:state = 'fail'
  elseif (s:spinner ==# '' && !s:spinner_missing) || s:spin_hold || !s:awaiting || s:agent_state !=# 'working'
    call s:SpinClose()
    return
  else
    " No spinner line on Claude's screen: a plain one in the same colours
    let l:ansi = s:spinner !=# '' ? s:spinner_ansi : "\e[38;2;215;119;87m✻ \e[38;2;235;159;127mWorking…"
    let l:line = s:ColorLine(l:ansi)
    let l:text = l:line[0].text
    let l:state = 'working'
  endif
  " Fixed width (fits "✻ Recombobulating… (1m 46s · ↓ 8.3k tokens)"), so the box
  " is the same in every draft and doesn't twitch as the counters change length
  let s:spin_w = max([s:spin_w, min([46, &columns - 8]), strdisplaywidth(l:text)])
  if s:spin_popup && !empty(popup_getpos(s:spin_popup))
    call popup_settext(s:spin_popup, l:line)
    call popup_setoptions(s:spin_popup, {'minwidth': s:spin_w})
  else
    let s:spin_popup = popup_create(l:line, extend(s:BoxOpts(),
          \ {'zindex': 50, 'minwidth': s:spin_w, 'highlight': 'Normal'}))
  endif
  call s:MascotShow(s:spin_popup, l:state)
endfunction

function! CollabStatus() abort
  let l:chars = strchars(join(getline(1, '$'), "\n"))
  let l:keys = '⏎ ask  ⇥ reply  ' . (s:Dest() =~# '^linear' ? '^P preview  ' : '') . ':w look '
  let l:hints = winwidth(0) >= 60 ? l:keys : ''
  " The fill between the parts is the 'stl' fillchar, so the line reads as a border
  return '─%#CollabStatusText# ' . l:chars . ' chars %#StatusLine#%='
        \ . (l:hints !=# '' ? '%#CollabStatusText# ' . l:hints . '%#StatusLine#─' : '')
endfunction
set statusline=%!CollabStatus()

" ── replies ────────────────────────────────────────────────────────────────
function! s:ReplyLines() abort
  let l:f = s:ReplyFile()
  return filereadable(l:f) ? filter(readfile(l:f), 'v:val !~# "^\\s*$"') : []
endfunction

function! s:Popup(lines, time) abort
  call s:SpinClose()
  let s:spin_hold = 1
  if a:time > 0
    let l:id = popup_notification(a:lines, extend(s:BoxOpts(), {'time': a:time}))
  else
    let l:id = popup_create(a:lines, extend(s:BoxOpts(), {'filter': {id, key -> popup_close(id) || 1}}))
  endif
  call s:MascotShow(l:id, 'done')
endfunction

function! s:ShowReply(time) abort
  let l:lines = s:ReplyLines()
  if empty(l:lines)
    call s:Notice('No reply from Claude yet', 3000, 'idle')
    return
  endif
  call s:Popup(l:lines[:11], a:time)
endfunction

" ── polling: Claude's edits and replies ────────────────────────────────────
function! s:Poll(t) abort
  if mode() !=# 'c'
    silent! checktime
  endif
  call s:Spacer()
  let l:p = filereadable(s:PreviewFile())
  if l:p != s:preview_on
    let s:preview_on = l:p
    redrawtabline
  endif
  let l:m = getftime(s:ReplyFile())
  if s:reply_mtime == -2
    let s:reply_mtime = l:m
  elseif l:m != s:reply_mtime
    let s:reply_mtime = l:m
    if l:m > 0
      call s:ShowReply(12000)
    endif
  endif
endfunction
if !exists('g:collab_timer')
  let g:collab_timer = timer_start(300, function('s:Poll'), {'repeat': -1})
endif

" ── sending to Claude ──────────────────────────────────────────────────────
function! s:Send(msg) abort
  if s:agent ==# ''
    echohl WarningMsg | echo 'Not linked to a Claude pane' | echohl None
    return
  endif
  let s:spin_hold = 0
  call add(s:pending, a:msg)
  if len(s:pending) == 1
    let s:retries = 0
    call s:Flush()
  endif
endfunction

function! s:Flush() abort
  if empty(s:pending)
    return
  endif
  let s:err = []
  " Follow Claude from before the prompt goes out: herdr can push "working"
  " before this job's exit callback runs
  let [s:awaiting, s:seen_busy, s:awaiting_since] = [1, 0, reltimefloat(reltime())]
  call job_start([s:herdr, 'agent', 'prompt', s:agent, s:pending[0]], {
        \ 'out_io': 'null', 'err_cb': {ch, msg -> add(s:err, msg)},
        \ 'exit_cb': function('s:Sent')})
endfunction

" A blocked Claude (permission prompt open) is retried every 3s for 5 minutes
function! s:Sent(job, status) abort
  if a:status == 0
    call remove(s:pending, 0)
    let l:since = s:awaiting_since
    call timer_start(10000, {-> s:AwaitTimeout(l:since)})
    call s:Flush()
    return
  endif
  let s:awaiting = 0
  let l:code = ''
  try
    let l:code = json_decode(join(s:err, ''))['error']['code']
  catch
  endtry
  if l:code ==# 'agent_blocked' && s:retries < 100
    let s:retries += 1
    if s:retries == 1
      call s:Notice('Claude is waiting on a prompt in its pane; will resend', 5000, 'fail')
    endif
    call timer_start(3000, {-> s:Flush()})
    return
  endif
  let s:pending = []
  call s:Notice('✗ Not sent: ' . (l:code !=# '' ? l:code : join(s:err, ' ')[:60]), 8000, 'fail')
endfunction

" Silent autosave keeps the file in sync without notifying Claude
function! s:AutoSave() abort
  let g:collab_autosaving = 1
  try
    silent! update
  finally
    let g:collab_autosaving = 0
  endtry
endfunction

" :w / :wq / :x tells Claude to look; autosaves are skipped via the flag above
function! s:OnWrite() abort
  if !get(g:, 'collab_autosaving', 0)
    call s:Send('[draft] saved "' . s:Name() . '"')
  endif
endfunction

" The request is typed into a Claude box; its filter takes every key while open
hi CollabDim guifg=#999999
hi CollabCursor cterm=NONE gui=NONE guifg=#14161b guibg=#eb9f7f
if empty(prop_type_get('collab_dim'))
  call prop_type_add('collab_dim', {'highlight': 'CollabDim'})
endif
if empty(prop_type_get('collab_cursor'))
  call prop_type_add('collab_cursor', {'highlight': 'CollabCursor'})
endif

function! s:Ask(visual) abort
  let s:ask = {'visual': a:visual, 'text': '', 'cur': 0}
  if a:visual
    let [s:ask.a, s:ask.b] = [line("'<"), line("'>")]
    let l:t = join(map(getline(s:ask.a, s:ask.b), 'trim(v:val)'), ' ⏎ ')
    let s:ask.quote = strchars(l:t) > 160 ? strcharpart(l:t, 0, 160) . '…' : l:t
  endif
  let s:ask.id = popup_create(' ', extend(s:BoxOpts(), {'minwidth': min([48, &columns - 8]),
        \ 'zindex': 400, 'mapping': 0, 'filter': function('s:AskFilter')}))
  call s:AskRender()
  call s:MascotShow(s:ask.id, 'idle')
endfunction

function! s:AskRender() abort
  let l:head = s:ask.visual ? printf('ask about lines %d-%d', s:ask.a, s:ask.b) : 'note on the whole draft'
  let l:foot = 'enter send · esc cancel'
  call popup_settext(s:ask.id, [
        \ {'text': l:head, 'props': [{'col': 1, 'length': strlen(l:head), 'type': 'collab_dim'}]},
        \ s:AskInputLine(),
        \ {'text': l:foot, 'props': [{'col': 1, 'length': strlen(l:foot), 'type': 'collab_dim'}]}])
endfunction

" The input line, with the character under the cursor drawn reversed; a
" trailing space carries the cursor at the end of the text
function! s:AskInputLine() abort
  let l:pre = '› ' . strcharpart(s:ask.text, 0, s:ask.cur)
  let l:at = strcharpart(s:ask.text, s:ask.cur, 1)
  let l:text = '› ' . s:ask.text . ' '
  return {'text': l:text, 'props': [{'col': strlen(l:pre) + 1,
        \ 'length': max([1, strlen(l:at)]), 'type': 'collab_cursor'}]}
endfunction

" Readline-style editing: s:ask.cur is a character index into s:ask.text
function! s:AskFilter(id, key) abort
  let l:t = s:ask.text
  let l:c = s:ask.cur
  let l:n = strchars(l:t)
  let l:before = strcharpart(l:t, 0, l:c)
  let l:after = strcharpart(l:t, l:c)
  if a:key ==# "\<CR>"
    call popup_close(a:id)
    call s:AskSubmit()
    return 1
  elseif a:key ==# "\<Esc>"
    call popup_close(a:id)
    return 1
  elseif a:key ==# "\<Left>" || a:key ==# "\<C-b>"
    let l:c = max([0, l:c - 1])
  elseif a:key ==# "\<Right>" || a:key ==# "\<C-f>"
    let l:c = min([l:n, l:c + 1])
  elseif a:key ==# "\<Home>" || a:key ==# "\<C-a>"
    let l:c = 0
  elseif a:key ==# "\<End>" || a:key ==# "\<C-e>"
    let l:c = l:n
  elseif a:key ==# "\<C-Left>" || a:key ==# "\<S-Left>"
    let l:c = strchars(substitute(l:before, '\S*\s*$', '', ''))
  elseif a:key ==# "\<C-Right>" || a:key ==# "\<S-Right>"
    let l:c += strchars(matchstr(l:after, '^\s*\S*'))
  elseif a:key ==# "\<BS>" || a:key ==# "\<C-h>"
    let l:t = strcharpart(l:before, 0, l:c - 1) . l:after
    let l:c = max([0, l:c - 1])
  elseif a:key ==# "\<Del>"
    let l:t = l:before . strcharpart(l:after, 1)
  elseif a:key ==# "\<C-w>"
    let l:kept = substitute(l:before, '\S*\s*$', '', '')
    let [l:t, l:c] = [l:kept . l:after, strchars(l:kept)]
  elseif a:key ==# "\<C-u>"
    let [l:t, l:c] = [l:after, 0]
  elseif a:key ==# "\<C-k>"
    let l:t = l:before
  elseif a:key[0] !=# "\x80" && a:key =~# '^\p\+$'
    let l:t = l:before . a:key . l:after
    let l:c += strchars(a:key)
  endif
  let [s:ask.text, s:ask.cur] = [l:t, l:c]
  call s:AskRender()
  return 1
endfunction

function! s:AskSubmit() abort
  if s:ask.text =~# '^\s*$'
    return
  endif
  call s:AutoSave()
  if s:ask.visual
    call s:Send(printf('[draft] ask "%s" lines %d-%d («%s»): %s',
          \ s:Name(), s:ask.a, s:ask.b, s:ask.quote, s:ask.text))
  else
    call s:Send(printf('[draft] note "%s": %s', s:Name(), s:ask.text))
  endif
endfunction

xnoremap <silent> <CR> :<C-u>call <SID>Ask(1)<CR>
nnoremap <silent> <CR> :call <SID>Ask(0)<CR>
nnoremap <silent> <Tab> :call <SID>ShowReply(0)<CR>
nnoremap <silent> <C-p> :call <SID>TogglePreview()<CR>

augroup collab
  autocmd!
  autocmd BufRead,BufNewFile * call <SID>Setup()
  autocmd VimEnter * call <SID>SendLogo() | call <SID>MascotLoad() | call <SID>EvConnect()
  autocmd TextChanged,InsertLeave,CursorHoldI,FocusLost * call <SID>AutoSave()
  autocmd BufWritePost * call <SID>OnWrite()
  autocmd FileChangedShellPost * echohl WarningMsg | echo 'Reloaded: Claude edited the draft (u undoes it)' | echohl None
augroup END
