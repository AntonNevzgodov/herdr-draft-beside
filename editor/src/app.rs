// The editor: the draft's rows on screen, the keys and the mouse, and the
// file kept in step with the disk.
use crate::agent::{reply_lines, reply_path, Agent};
use crate::boxes;
use crate::changes::changes;
use crate::doc::{Doc, Pos};
use crate::highlight::Highlighter;
use crate::layout::{cursor_xy, hit, line_rows, table_rows, Ctx, Row, DIM, NOTE_COLORS};
use crate::md::{analyze, analyze_as, Analysis, Dialect};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::{Frame, Terminal};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

const SELECTION: Color = Color::Rgb(0x3b, 0x4b, 0x6b);
const SCROLL_STEP: usize = 1;

pub struct App {
    doc: Doc,
    path: PathBuf,
    an: Analysis,
    an_version: u64,
    raw_mode: bool,
    /// The first line shown and how many of its rows are scrolled off
    top: (usize, usize),
    goal_x: Option<usize>,
    follow: bool,
    /// While the mouse button is down, the line shown raw stays put
    raw_pin: Option<usize>,
    width: usize,
    height: usize,
    /// Each content row on screen: its line and row within that line
    screen: Vec<(usize, usize)>,
    origin: (u16, u16),
    click: Option<(Instant, Pos, u8)>,
    /// The text as last read from or written to disk
    base: String,
    synced: u64,
    last_edit: Instant,
    last_poll: Instant,
    toast: Option<(String, Instant)>,
    quit: bool,
    /// The rows of every line, kept until the text, the width or the raw
    /// line changes: laying out the whole draft is the costly part
    layout: RefCell<Option<(LayoutKey, Rc<Vec<Vec<Row>>>)>>,
    /// Wheel steps read but not yet applied, down positive
    pending_scroll: isize,
    highlighter: Highlighter,
    agent: Option<Agent>,
    /// The agent's box with a reply or a notice: until when (None: until
    /// the next key)
    popup: Option<(Vec<String>, Option<Instant>)>,
    /// The request being typed in the agent's box
    ask: Option<Ask>,
    reply_mtime: Option<SystemTime>,
    /// The draft as the agent last saw it: as it wrote it, or as a message
    /// last told it. Its messages carry the changes since.
    agent_seen: String,
    /// The destinations' labels and colours (the skill's
    /// assets/destinations.json)
    dests: serde_json::Value,
}

struct Ask {
    text: String,
    cursor: usize,
    /// The selection's place and quote, for an ask about it; none for a
    /// note on the whole draft
    place: Option<(String, String)>,
}

fn mtime(p: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    version: u64,
    width: usize,
    raw_line: usize,
    raw_mode: bool,
    note: (Color, Color),
}

impl App {
    pub fn new(path: PathBuf, text: &str) -> Self {
        let doc = Doc::new(text);
        let an = analyze(&doc.lines);
        // coloured on the first refresh
        App {
            doc,
            path,
            an,
            an_version: u64::MAX,
            raw_mode: false,
            top: (0, 0),
            goal_x: None,
            follow: false,
            raw_pin: None,
            width: 80,
            height: 24,
            screen: Vec::new(),
            origin: (0, 0),
            click: None,
            base: text.replace("\r\n", "\n"),
            synced: 0,
            last_edit: Instant::now(),
            last_poll: Instant::now(),
            toast: None,
            quit: false,
            layout: RefCell::new(None),
            pending_scroll: 0,
            highlighter: Highlighter::default(),
            agent: None,
            popup: None,
            ask: None,
            reply_mtime: None,
            agent_seen: text.replace("\r\n", "\n"),
            dests: serde_json::Value::Null,
        }
    }

    /// The skill's folder, for the destinations' labels and colours
    pub fn set_skill_root(&mut self, root: &std::path::Path) {
        if let Ok(s) = fs::read_to_string(root.join("assets/destinations.json")) {
            self.dests = serde_json::from_str(&s).unwrap_or(serde_json::Value::Null);
        }
    }

    /// The header: the destination's label in its colour, then the target and
    /// the gist the file name gives ("slack #general (release notes)")
    fn header(&self) -> (Vec<Span<'static>>, String) {
        let name = self.name();
        let (dest, rest) = name.split_once(' ').unwrap_or((&name, ""));
        let target = rest.split('(').next().unwrap_or("").trim().to_string();
        let gist = rest.split_once('(').map(|(_, g)| g.trim_end_matches(')').to_string()).unwrap_or_default();
        let d = self.dests.get(dest);
        let label = d.and_then(|d| d.get("label")).and_then(|v| v.as_str()).map(str::to_string)
            .unwrap_or_else(|| dest.to_uppercase());
        let color = d.and_then(|d| d.get("color")).and_then(|v| v.as_str())
            .and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok())
            .map(|v| Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
            .unwrap_or(DIM);
        let dim = Style::default().fg(DIM);
        let text = Style::default().fg(Color::Rgb(0xe0, 0xe2, 0xea));
        let mut spans = vec![Span::styled(format!("✎ {label}"), Style::default().fg(color).add_modifier(Modifier::BOLD))];
        for part in [target, gist].into_iter().filter(|p| !p.is_empty()) {
            spans.push(Span::styled(" · ", dim));
            spans.push(Span::styled(part, text));
        }
        let markdown = d.and_then(|d| d.get("markdown")).and_then(|v| v.as_bool()).unwrap_or(true);
        let format = if self.raw_mode { "text" } else if dest == "slack" { "mrkdwn" } else if markdown { "markdown" } else { "text" };
        (spans, format.to_string())
    }

    /// Links the draft to the agent's pane
    pub fn set_agent(&mut self, agent: Agent) {
        agent.watch();
        self.reply_mtime = mtime(&reply_path(&self.path));
        self.agent = Some(agent);
    }

    fn name(&self) -> String {
        self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("draft").to_string()
    }

    fn agent_name(&self) -> String {
        self.agent.as_ref().map(|a| a.profile.name.clone()).unwrap_or_else(|| "Agent".into())
    }

    fn notice(&mut self, text: &str, secs: u64) {
        self.popup = Some((vec![text.to_string()], Some(Instant::now() + Duration::from_secs(secs))));
    }

    /// The agent's last reply, for a while or until the next key
    fn show_reply(&mut self, secs: Option<u64>) {
        let lines = reply_lines(&self.path);
        if lines.is_empty() {
            let text = format!("No reply from {} yet", self.agent_name());
            self.notice(&text, 3);
            return;
        }
        self.popup = Some((lines, secs.map(|s| Instant::now() + Duration::from_secs(s))));
    }

    /// The draft's changes since the agent last saw it, written to
    /// .<name>.diff: their lines and the diff file's name. The draft is then
    /// what the agent has seen.
    fn new_changes(&mut self) -> Option<(String, String)> {
        let now = self.doc.text();
        let file = self.path.file_name().and_then(|s| s.to_str()).unwrap_or("draft.md").to_string();
        let c = changes(&file, &self.agent_seen, &now)?;
        let diff_path = self.path.with_file_name(format!(".{}.diff", self.name()));
        if fs::write(&diff_path, &c.diff).is_err() {
            return None;
        }
        self.agent_seen = now;
        let diff_name = diff_path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        Some((c.lines, diff_name))
    }

    /// Cmd+S: the draft saved, and the agent told what changed
    fn saved_message(&mut self) -> String {
        self.save_now();
        let name = self.name();
        match self.new_changes() {
            Some((lines, diff)) => format!("[draft] saved \"{name}\": lines {lines} changed (diff in {diff})"),
            None => format!("[draft] saved \"{name}\": no changes since your last look"),
        }
    }

    fn send(&mut self, msg: String) {
        match self.agent.as_mut() {
            Some(a) => a.send(msg),
            None => self.notice("Not linked to an agent pane", 4),
        }
    }

    /// Keys while the request input is open
    fn ask_key(&mut self, k: KeyEvent) {
        let Some(ask) = self.ask.as_mut() else { return };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Enter => self.finish_ask(true),
            KeyCode::Esc => self.finish_ask(false),
            KeyCode::Char('c') if ctrl => self.finish_ask(false),
            KeyCode::Backspace if (ctrl || alt) && ask.cursor > 0 => {
                let before = &ask.text[..ask.cursor];
                let trimmed = before.trim_end();
                let start = trimmed.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
                ask.text.replace_range(start..ask.cursor, "");
                ask.cursor = start;
            }
            KeyCode::Backspace if ask.cursor > 0 => {
                let prev = ask.text[..ask.cursor].char_indices().last().map(|(i, _)| i).unwrap_or(0);
                ask.text.replace_range(prev..ask.cursor, "");
                ask.cursor = prev;
            }
            KeyCode::Delete if ask.cursor < ask.text.len() => {
                let n = ask.text[ask.cursor..].chars().next().map(char::len_utf8).unwrap_or(0);
                ask.text.replace_range(ask.cursor..ask.cursor + n, "");
            }
            KeyCode::Left if ask.cursor > 0 => {
                ask.cursor = ask.text[..ask.cursor].char_indices().last().map(|(i, _)| i).unwrap_or(0);
            }
            KeyCode::Right if ask.cursor < ask.text.len() => {
                ask.cursor += ask.text[ask.cursor..].chars().next().map(char::len_utf8).unwrap_or(0);
            }
            KeyCode::Home => ask.cursor = 0,
            KeyCode::End => ask.cursor = ask.text.len(),
            KeyCode::Char(c) if !ctrl => {
                ask.text.insert(ask.cursor, c);
                ask.cursor += c.len_utf8();
            }
            _ => {}
        }
    }

    /// Closes the request input, sending its request: an ask about the
    /// selection, or a note on the whole draft
    fn finish_ask(&mut self, send: bool) {
        let Some(ask) = self.ask.take() else { return };
        let request = ask.text.trim().to_string();
        if !send || request.is_empty() {
            return;
        }
        self.save_now();
        let changed = self.new_changes();
        let msg = request_message(&self.name(), ask.place, changed, &request);
        self.popup = None;
        self.send(msg);
    }

    /// How the draft's destination writes: Slack's mrkdwn, plain text for an
    /// email, a commit message or a text draft, Markdown otherwise
    fn dialect(&self) -> Dialect {
        let name = self.name();
        let dest = name.split(' ').next().unwrap_or("");
        match dest {
            "slack" => Dialect::Mrkdwn,
            "email" => Dialect::Email,
            "commit" => Dialect::Commit,
            _ => match self.dests.get(dest).and_then(|d| d.get("markdown")).and_then(|v| v.as_bool()) {
                Some(false) => Dialect::Plain,
                _ => Dialect::Markdown,
            },
        }
    }

    fn refresh(&mut self) {
        if self.an_version != self.doc.version {
            self.an = analyze_as(&self.doc.lines, self.dialect());
            self.highlighter.apply(&mut self.an, &self.doc.lines);
            self.an_version = self.doc.version;
        }
    }

    fn raw_line(&self) -> usize {
        self.raw_pin.unwrap_or(self.doc.cursor.line)
    }

    fn note_colors(&self) -> (Color, Color) {
        self.agent.as_ref().map(|a| (a.profile.border, a.profile.text)).unwrap_or(NOTE_COLORS)
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx { lines: &self.doc.lines, an: &self.an, width: self.width, note: self.note_colors() }
    }

    /// Every line's rows as they show now
    fn rows(&self) -> Rc<Vec<Vec<Row>>> {
        let key = LayoutKey {
            version: self.doc.version,
            width: self.width,
            raw_line: self.raw_line(),
            raw_mode: self.raw_mode,
            note: self.note_colors(),
        };
        if let Some((k, rows)) = self.layout.borrow().as_ref() {
            if *k == key && self.an_version == self.doc.version {
                return rows.clone();
            }
        }
        let rows = Rc::new(self.lay_out());
        *self.layout.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    fn lay_out(&self) -> Vec<Vec<Row>> {
        let ctx = self.ctx();
        let raw_line = self.raw_line();
        let mut tables: HashMap<usize, Vec<Row>> = HashMap::new();
        if !self.raw_mode {
            for t in &self.an.tables {
                tables.extend(table_rows(&ctx, t, Some(raw_line)));
            }
        }
        (0..self.doc.lines.len())
            .map(|i| {
                let raw = self.raw_mode || i == raw_line;
                if !raw {
                    if let Some(r) = tables.remove(&i) {
                        return r;
                    }
                }
                line_rows(&ctx, i, raw)
            })
            .collect()
    }

    // ── scrolling ─────────────────────────────────────────────────────────

    fn clamp_top(&mut self, rows: &[Vec<Row>]) {
        let (l, o) = self.top;
        let l = l.min(rows.len() - 1);
        self.top = (l, o.min(rows[l].len() - 1));
    }

    fn scroll(&mut self, rows: &[Vec<Row>], down: bool, n: usize) {
        for _ in 0..n {
            let (l, o) = self.top;
            if down {
                if self.rows_below(rows, self.top) <= self.height / 2 {
                    break;
                }
                if o + 1 < rows[l].len() {
                    self.top = (l, o + 1);
                } else if l + 1 < rows.len() {
                    self.top = (l + 1, 0);
                }
            } else if o > 0 {
                self.top = (l, o - 1);
            } else if l > 0 {
                self.top = (l - 1, rows[l - 1].len() - 1);
            }
        }
    }

    /// Rows from p to the end, up to a screenful
    fn rows_below(&self, rows: &[Vec<Row>], p: (usize, usize)) -> usize {
        let mut n = rows[p.0].len() - p.1;
        for r in &rows[p.0 + 1..] {
            if n > self.height {
                break;
            }
            n += r.len();
        }
        n
    }

    /// How many rows below the top a row is, if it's at or below the top
    fn offset_of(&self, rows: &[Vec<Row>], target: (usize, usize)) -> Option<usize> {
        if target < self.top {
            return None;
        }
        let (l, o) = self.top;
        if target.0 == l {
            return Some(target.1 - o);
        }
        let mut n = rows[l].len() - o;
        for r in &rows[l + 1..target.0] {
            n += r.len();
        }
        Some(n + target.1)
    }

    fn scroll_to_cursor(&mut self, rows: &[Vec<Row>]) {
        let c = self.doc.cursor;
        let (ri, _) = cursor_xy(&rows[c.line], c.col);
        match self.offset_of(rows, (c.line, ri)) {
            None => self.top = (c.line, ri),
            Some(n) if n >= self.height => {
                let over = n + 1 - self.height;
                for _ in 0..over {
                    let (l, o) = self.top;
                    self.top = if o + 1 < rows[l].len() { (l, o + 1) } else { (l + 1, 0) };
                }
            }
            _ => {}
        }
    }

    // ── drawing ───────────────────────────────────────────────────────────

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        self.width = (area.width as usize).saturating_sub(2).max(10);
        self.height = (area.height as usize).saturating_sub(2).max(1);
        self.origin = (area.x + 1, area.y + 1);
        self.refresh();
        let rows = self.rows();
        self.clamp_top(&rows);
        if self.follow {
            self.scroll_to_cursor(&rows);
            self.follow = false;
        }
        let sel = self.doc.selection();
        let buf = f.buffer_mut();

        // header
        let head = Style::default().fg(DIM);
        let (spans, right) = self.header();
        let right = match self.agent.as_ref().filter(|a| a.working()) {
            Some(a) => format!("{} {} · {right}", a.profile.glyph, a.profile.name),
            None => right,
        };
        let rx = area.x + area.width.saturating_sub(right.chars().count() as u16 + 1);
        buf.set_line(area.x + 1, area.y, &Line::from(spans), rx.saturating_sub(area.x + 2));
        buf.set_string(rx, area.y, &right, head);

        // content
        self.screen.clear();
        let (mut l, mut o) = self.top;
        let mut y = 0;
        while y < self.height && l < rows.len() {
            if o >= rows[l].len() {
                l += 1;
                o = 0;
                continue;
            }
            let row = &rows[l][o];
            let sy = self.origin.1 + y as u16;
            if let Some(fill) = row.fill {
                for x in 0..self.width as u16 {
                    buf[(self.origin.0 + x, sy)].set_style(fill);
                }
            }
            let mut x = 0usize;
            for a in &row.atoms {
                if x + a.w > self.width {
                    break;
                }
                let mut style = a.style;
                if let (Some((s, e)), Some(src)) = (sel, a.src) {
                    let p = Pos::new(l, src);
                    if p >= s && p < e {
                        style = style.bg(SELECTION);
                    }
                }
                if a.w > 0 {
                    buf.set_stringn(self.origin.0 + x as u16, sy, &a.sym, a.w, style);
                }
                x += a.w;
            }
            self.screen.push((l, o));
            y += 1;
            o += 1;
        }

        // footer
        let fy = area.y + area.height - 1;
        let chars = self.doc.lines.iter().map(|l| l.chars().count() + 1).sum::<usize>().saturating_sub(1);
        let state = if self.doc.version != self.synced { "editing" } else { "saved" };
        let mut left = format!("─ {chars} chars · {state} ");
        if let Some((t, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(4) {
                left = format!("─ {t} ");
            }
        }
        let keys = " Ctrl+Enter ask · Ctrl+R reply · Ctrl+T text ─";
        let fill = (area.width as usize).saturating_sub(left.chars().count() + keys.chars().count());
        let line = format!("{left}{}{keys}", "─".repeat(fill));
        buf.set_stringn(area.x, fy, &line, area.width as usize, head);

        // the agent's box: the request being typed, a reply or notice, or
        // its working line
        let content = Rect { x: area.x, y: area.y + 1, width: area.width, height: self.height as u16 };
        if self.popup.as_ref().is_some_and(|(_, until)| until.is_some_and(|t| Instant::now() >= t)) {
            self.popup = None;
        }
        let profile = self.agent.as_ref().map(|a| a.profile.clone()).unwrap_or_else(|| crate::agent::Profile {
            name: "Agent".into(),
            border: Color::Rgb(0x9a, 0xa3, 0xb5),
            text: Color::Rgb(0xc8, 0xcc, 0xd4),
            glyph: "•".into(),
            working: "Working".into(),
        });
        let text = Style::default().fg(profile.text);
        if let Some(ask) = &self.ask {
            let inner = boxes::max_width(content) - 4;
            let width = inner.min(44.max(ask.text.chars().count() + 4));
            let (lines, (row, col)) = boxes::input_lines(&ask.text, ask.cursor, width);
            let lines: Vec<Line> = lines.into_iter().map(|l| Line::from(Span::styled(l, text))).collect();
            let place = ask.place.as_ref().map(|(p, _)| p.trim_start_matches("lines ").trim_start_matches("line ").to_string());
            let (x, y, _) = boxes::draw(f.buffer_mut(), content, &profile, place.as_deref(), &lines, width);
            f.set_cursor_position((x + col as u16, y + row as u16));
            return;
        }
        if let Some((lines, _)) = &self.popup {
            let lines: Vec<Line> = lines.iter().map(|l| Line::from(Span::styled(l.clone(), text))).collect();
            boxes::draw(f.buffer_mut(), content, &profile, None, &lines, 20);
        } else if let Some(a) = self.agent.as_ref().filter(|a| a.working()) {
            let secs = a.work_start.elapsed().as_secs();
            let time = if secs < 60 { format!("{secs}s") } else { format!("{}m {}s", secs / 60, secs % 60) };
            let line = Line::from(vec![
                Span::styled(profile.glyph.clone(), Style::default().fg(profile.border)),
                Span::styled(format!(" {} ({time})", profile.working), text),
            ]);
            boxes::draw(f.buffer_mut(), content, &profile, None, &[line], 20);
        }

        // cursor
        let c = self.doc.cursor;
        let (ri, cx) = cursor_xy(&rows[c.line], c.col);
        if let Some(n) = self.offset_of(&rows, (c.line, ri)) {
            if n < self.height && cx <= self.width {
                f.set_cursor_position((self.origin.0 + cx as u16, self.origin.1 + n as u16));
            }
        }
    }

    // ── input ─────────────────────────────────────────────────────────────

    fn handle(&mut self, ev: Event) {
        self.refresh();
        let before = self.doc.version;
        match ev {
            Event::Key(k) => self.key(k),
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(s) => {
                if let Some(ask) = self.ask.as_mut() {
                    let s = s.replace(['\n', '\r'], " ");
                    ask.text.insert_str(ask.cursor, &s);
                    ask.cursor += s.len();
                } else {
                    self.doc.insert(&s);
                    self.follow = true;
                }
            }
            _ => {}
        }
        if self.doc.version != before {
            self.last_edit = Instant::now();
            self.follow = true;
        }
    }

    fn move_to(&mut self, p: Pos, select: bool) {
        if select {
            if self.doc.anchor.is_none() {
                self.doc.anchor = Some(self.doc.cursor);
            }
        } else {
            self.doc.anchor = None;
        }
        self.doc.cursor = self.doc.clamp(p);
        self.follow = true;
    }

    fn vertical(&mut self, down: bool, select: bool) {
        let rows = self.rows();
        let c = self.doc.cursor;
        let (ri, x) = cursor_xy(&rows[c.line], c.col);
        let gx = *self.goal_x.get_or_insert(x);
        let ctx = self.ctx();
        let target = if !down {
            if ri > 0 {
                Some(Pos::new(c.line, hit(&rows[c.line], ri - 1, gx, self.doc.lines[c.line].len())))
            } else if c.line > 0 {
                // the line above shows raw once the cursor is on it
                let l = c.line - 1;
                let r = line_rows(&ctx, l, true);
                Some(Pos::new(l, hit(&r, r.len() - 1, gx, self.doc.lines[l].len())))
            } else {
                Some(Pos::new(0, 0))
            }
        } else if ri + 1 < rows[c.line].len() && rows[c.line][ri + 1].atoms.iter().any(|a| a.src.is_some()) {
            Some(Pos::new(c.line, hit(&rows[c.line], ri + 1, gx, self.doc.lines[c.line].len())))
        } else if c.line + 1 < self.doc.lines.len() {
            let l = c.line + 1;
            let r = line_rows(&ctx, l, true);
            Some(Pos::new(l, hit(&r, 0, gx, self.doc.lines[l].len())))
        } else {
            Some(Pos::new(c.line, self.doc.lines[c.line].len()))
        };
        if let Some(p) = target {
            self.move_to(p, select);
        }
        self.goal_x = Some(gx);
    }

    fn page(&mut self, down: bool) {
        let rows = self.rows();
        let h = self.height.saturating_sub(2).max(1);
        self.scroll(&rows, down, h);
        let rows = self.rows();
        let y = self.screen.len().min(self.height) / 2;
        if let Some(p) = self.pos_at_row(&rows, y, 0) {
            self.move_to(p, false);
        }
    }

    fn key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let m = k.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let cmd = ctrl || m.contains(KeyModifiers::SUPER);
        let shift = m.contains(KeyModifiers::SHIFT);
        let alt = m.contains(KeyModifiers::ALT);
        let keep_goal = matches!(k.code, KeyCode::Up | KeyCode::Down);
        if self.ask.is_some() {
            self.ask_key(k);
            return;
        }
        // a reply shown until the next key goes with it; the key still acts
        if matches!(self.popup, Some((_, None))) {
            self.popup = None;
        }
        let c = self.doc.cursor;
        match k.code {
            KeyCode::Char('q') if ctrl => self.quit = true,
            KeyCode::Char('s') if cmd => {
                self.save_now();
                if self.agent.is_some() {
                    let msg = self.saved_message();
                    self.send(msg);
                } else {
                    self.toast("Saved");
                }
            }
            KeyCode::Enter if ctrl && shift => {
                self.doc.note();
            }
            KeyCode::Enter if ctrl => {
                let place = self.doc.ask_place();
                self.ask = Some(Ask { text: String::new(), cursor: 0, place });
            }
            KeyCode::Char('r') if ctrl => self.show_reply(None),
            KeyCode::Char('z') | KeyCode::Char('Z') if cmd && shift => self.doc.redo(),
            KeyCode::Char('z') if cmd => self.doc.undo(),
            KeyCode::Char('y') if ctrl => self.doc.redo(),
            KeyCode::Char('c') if cmd => {
                if let Some(t) = self.doc.selected_text() {
                    copy(&t);
                }
            }
            KeyCode::Char('x') if cmd => {
                if let Some(t) = self.doc.selected_text() {
                    copy(&t);
                    self.doc.backspace();
                }
            }
            KeyCode::Char('v') if cmd => {
                if let Some(t) = paste() {
                    self.doc.insert(&t);
                }
            }
            KeyCode::Char('a') if cmd => {
                let last = self.doc.lines.len() - 1;
                self.doc.anchor = Some(Pos::new(0, 0));
                self.doc.cursor = Pos::new(last, self.doc.lines[last].len());
            }
            KeyCode::Char('t') if ctrl => self.raw_mode = !self.raw_mode,
            KeyCode::Char('w') if ctrl => self.doc.delete_word_back(),
            KeyCode::Char(ch) if !cmd => self.doc.insert(&ch.to_string()),
            KeyCode::Enter => self.doc.newline(),
            KeyCode::Tab => self.doc.insert("  "),
            KeyCode::Backspace if alt || ctrl => self.doc.delete_word_back(),
            KeyCode::Backspace => self.doc.backspace(),
            KeyCode::Delete => self.doc.delete(),
            KeyCode::Left => {
                let p = match self.doc.selection() {
                    Some((a, _)) if !shift => a,
                    _ if alt || ctrl => self.doc.word_left(c),
                    _ => self.doc.prev_boundary(c),
                };
                self.move_to(p, shift);
            }
            KeyCode::Right => {
                let p = match self.doc.selection() {
                    Some((_, b)) if !shift => b,
                    _ if alt || ctrl => self.doc.word_right(c),
                    _ => self.doc.next_boundary(c),
                };
                self.move_to(p, shift);
            }
            KeyCode::Up => self.vertical(false, shift),
            KeyCode::Down => self.vertical(true, shift),
            KeyCode::Home => {
                let p = if cmd { Pos::new(0, 0) } else { Pos::new(c.line, 0) };
                self.move_to(p, shift);
            }
            KeyCode::End => {
                let l = if cmd { self.doc.lines.len() - 1 } else { c.line };
                self.move_to(Pos::new(l, self.doc.lines[l].len()), shift);
            }
            KeyCode::PageUp => self.page(false),
            KeyCode::PageDown => self.page(true),
            KeyCode::Esc => self.doc.anchor = None,
            _ => {}
        }
        if !keep_goal {
            self.goal_x = None;
        }
    }

    fn pos_at_row(&self, rows: &[Vec<Row>], y: usize, x: usize) -> Option<Pos> {
        let &(l, ri) = self.screen.get(y).or(self.screen.last())?;
        let ri = ri.min(rows[l].len() - 1);
        Some(Pos::new(l, hit(&rows[l], ri, x, self.doc.lines[l].len())))
    }

    fn pos_at(&self, rows: &[Vec<Row>], col: u16, row: u16) -> Option<Pos> {
        if row < self.origin.1 {
            return None;
        }
        let y = (row - self.origin.1) as usize;
        let x = col.saturating_sub(self.origin.0) as usize;
        self.pos_at_row(rows, y, x)
    }

    fn mouse(&mut self, m: MouseEvent) {
        // wheel steps add up and apply once per batch of events
        match m.kind {
            MouseEventKind::ScrollDown => {
                self.pending_scroll += SCROLL_STEP as isize;
                return;
            }
            MouseEventKind::ScrollUp => {
                self.pending_scroll -= SCROLL_STEP as isize;
                return;
            }
            MouseEventKind::Moved => return,
            _ => {}
        }
        let rows = self.rows();
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                // a click anywhere cancels the request being typed
                if self.ask.is_some() {
                    self.finish_ask(false);
                    return;
                }
                self.popup = None;
                let Some(p) = self.pos_at(&rows, m.column, m.row) else { return };
                let p = self.doc.clamp(p);
                let count = match self.click {
                    Some((t, q, n)) if q.line == p.line && t.elapsed() < Duration::from_millis(400) => n % 3 + 1,
                    _ => 1,
                };
                self.click = Some((Instant::now(), p, count));
                // the clicked line shows raw from now on; keep the rows
                // above it where they are
                self.raw_pin = Some(p.line);
                match count {
                    2 => {
                        let (a, b) = self.doc.word_at(p);
                        self.doc.anchor = Some(a);
                        self.doc.cursor = b;
                    }
                    3 => {
                        self.doc.anchor = Some(Pos::new(p.line, 0));
                        self.doc.cursor = Pos::new(p.line, self.doc.lines[p.line].len());
                    }
                    _ => {
                        self.doc.anchor = Some(p);
                        self.doc.cursor = p;
                    }
                }
                self.goal_x = None;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(p) = self.pos_at(&rows, m.column, m.row) {
                    self.doc.cursor = self.doc.clamp(p);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.raw_pin = None;
                if self.doc.anchor == Some(self.doc.cursor) {
                    self.doc.anchor = None;
                }
            }
            _ => {}
        }
    }

    // ── the file ──────────────────────────────────────────────────────────

    fn toast(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now()));
    }

    /// Takes in what changed on disk: as it is when the draft has no unsaved
    /// edits, merged with them when it has
    fn poll_disk(&mut self) {
        let Ok(disk) = fs::read_to_string(&self.path) else { return };
        let disk = disk.replace("\r\n", "\n");
        if disk == self.base {
            return;
        }
        // a change the editor didn't write is the agent's: it knows the
        // text it wrote
        self.agent_seen = disk.clone();
        if self.doc.version == self.synced {
            self.doc.replace_text(&disk);
            self.synced = self.doc.version;
        } else {
            match diffy::merge(&self.base, &self.doc.text(), &disk) {
                Ok(merged) => self.doc.replace_text(&merged),
                Err(_) => self.toast("Your edit and the agent's overlap: yours kept"),
            }
        }
        self.base = disk;
    }

    fn save_now(&mut self) {
        if self.doc.version == self.synced {
            return;
        }
        self.poll_disk();
        let text = self.doc.text();
        if fs::write(&self.path, &text).is_ok() {
            self.base = text;
            self.synced = self.doc.version;
        }
    }

    /// The wheel steps read since the last frame, applied at once
    fn apply_scroll(&mut self) {
        if self.pending_scroll != 0 {
            let rows = self.rows();
            let n = self.pending_scroll.unsigned_abs();
            self.scroll(&rows, self.pending_scroll > 0, n);
            self.pending_scroll = 0;
        }
    }

    fn tick(&mut self) {
        if self.doc.version != self.synced && self.last_edit.elapsed() > Duration::from_millis(300) {
            self.save_now();
        }
        if self.last_poll.elapsed() > Duration::from_millis(250) {
            self.last_poll = Instant::now();
            self.poll_disk();
            self.poll_reply();
        }
        if let Some(a) = self.agent.as_mut() {
            a.poll();
            let notices: Vec<_> = a.notices.drain(..).collect();
            for n in notices {
                self.notice(&n.text, n.secs);
            }
        }
    }

    /// A new reply from the agent shows for 12 s
    fn poll_reply(&mut self) {
        if self.agent.is_none() {
            return;
        }
        let m = mtime(&reply_path(&self.path));
        if m != self.reply_mtime {
            self.reply_mtime = m;
            if m.is_some() && self.ask.is_none() {
                self.show_reply(Some(12));
            }
        }
    }

    pub fn run<B: Backend>(&mut self, term: &mut Terminal<B>) -> io::Result<()>
    where
        io::Error: From<B::Error>,
    {
        while !self.quit {
            term.draw(|f| self.draw(f))?;
            if event::poll(Duration::from_millis(100))? {
                loop {
                    let ev = event::read()?;
                    self.handle(ev);
                    if self.quit || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
                self.apply_scroll();
            }
            self.tick();
        }
        self.save_now();
        Ok(())
    }
}

/// What the agent gets for a request: an ask about a passage, by its place
/// and quote, or a note on the whole draft; with the draft's changes since
/// the agent's last look, when there are any
fn request_message(name: &str, place: Option<(String, String)>, changed: Option<(String, String)>, request: &str) -> String {
    let changed = changed.map(|(lines, diff)| format!(" [lines {lines} changed, diff in {diff}]")).unwrap_or_default();
    match place {
        Some((place, quote)) => format!("[draft] ask \"{name}\" {place} («{quote}»){changed}: {request}"),
        None => format!("[draft] note \"{name}\"{changed}: {request}"),
    }
}

fn copy(text: &str) {
    if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

fn paste() -> Option<String> {
    let out = Command::new("pbpaste").output().ok()?;
    String::from_utf8(out.stdout).ok()
}


#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyEventState;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static N: AtomicUsize = AtomicUsize::new(0);

    struct Harness {
        app: App,
        term: Terminal<TestBackend>,
        path: PathBuf,
    }

    impl Harness {
        fn new(text: &str, w: u16, h: u16) -> Self {
            let n = N.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!("draft-editor-test-{}-{n}.md", std::process::id()));
            fs::write(&path, text).unwrap();
            let mut h = Harness { app: App::new(path.clone(), text), term: Terminal::new(TestBackend::new(w, h)).unwrap(), path };
            h.frame();
            h
        }

        fn frame(&mut self) -> Vec<String> {
            let app = &mut self.app;
            self.term.draw(|f| app.draw(f)).unwrap();
            let buf = self.term.backend().buffer();
            (0..buf.area.height)
                .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect()
        }

        fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
            self.app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
        }

        fn click(&mut self, column: u16, row: u16) {
            self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
            self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
            self.frame();
        }

        fn wheel(&mut self, down: bool, n: usize) {
            let kind = if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp };
            for _ in 0..n {
                self.mouse(kind, 5, 5);
            }
            self.app.apply_scroll();
            self.frame();
        }

        fn typ(&mut self, s: &str) {
            for c in s.chars() {
                self.app.handle(Event::Key(KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::NONE,
                    kind: KeyEventKind::Press,
                    state: KeyEventState::NONE,
                }));
            }
            self.frame();
        }

        /// The screen row and column where text first shows
        fn find(&mut self, text: &str) -> (u16, u16) {
            for (y, row) in self.frame().iter().enumerate() {
                if let Some(b) = row.find(text) {
                    return (row[..b].chars().count() as u16, y as u16);
                }
            }
            panic!("{text:?} not on screen");
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn each_wheel_step_scrolls_one_row_and_leaves_the_cursor() {
        let mut h = Harness::new(&numbered(100), 40, 12);
        h.wheel(true, 3);
        assert!(h.frame()[1].contains("line 4"), "three steps, three rows");
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "the cursor stays where it was");
        h.wheel(true, 50);
        assert!(h.frame()[1].contains("line 54"), "fifty steps read at once, applied in one go");
        h.wheel(false, 53);
        assert!(h.frame()[1].contains("line 1 "));
    }

    #[test]
    fn a_click_in_a_wrapped_table_cell_lands_on_its_word_and_keeps_the_view() {
        let text = format!(
            "{}\n\n| Term | Meaning |\n|---|---|\n| Gateway | The new service on the edge that every request goes through |\n\nend",
            numbered(30)
        );
        let mut h = Harness::new(&text, 40, 16);
        h.wheel(true, 25);
        let top = h.app.top;
        let (x, y) = h.find("every");
        h.click(x, y);
        let l = h.app.doc.lines.iter().position(|l| l.starts_with("| Gateway")).unwrap();
        assert_eq!(h.app.doc.cursor, Pos::new(l, h.app.doc.lines[l].find("every").unwrap()));
        assert_eq!(h.app.top, top, "the rows above stay where they were");
    }

    #[test]
    fn a_click_on_a_link_title_lands_in_the_title() {
        let mut h = Harness::new("x\nSee [the doc](https://x.io/a/long/url) end", 60, 8);
        let (x, y) = h.find("doc");
        h.click(x, y);
        assert_eq!(h.app.doc.cursor, Pos::new(1, "See [the ".len()));
    }

    #[test]
    fn typing_is_saved_and_an_edit_on_disk_is_taken_in() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.typ("A");
        h.app.save_now();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "Aone\ntwo\nthree\n");
        fs::write(&h.path, "Aone\ntwo (agent)\nthree\n").unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.lines[1], "two (agent)", "no unsaved edits: the disk's text");
    }

    #[test]
    fn an_edit_on_disk_merges_with_unsaved_typing() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.typ("B");
        fs::write(&h.path, "one\ntwo\nthree (agent)\n").unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.text(), "Bone\ntwo\nthree (agent)\n", "both edits kept");
        h.app.save_now();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "Bone\ntwo\nthree (agent)\n");
    }

    #[test]
    fn requests_are_worded_as_the_skill_expects() {
        assert_eq!(
            request_message("slack #x (gist)", Some(("line 3:5-12".into(), "a quote".into())), None, "shorter?"),
            "[draft] ask \"slack #x (gist)\" line 3:5-12 («a quote»): shorter?"
        );
        assert_eq!(request_message("d", None, None, "tone it down"), "[draft] note \"d\": tone it down");
        assert_eq!(
            request_message("d", None, Some(("4".into(), ".d.diff".into())), "ok?"),
            "[draft] note \"d\" [lines 4 changed, diff in .d.diff]: ok?"
        );
    }

    #[test]
    fn a_save_tells_the_agent_only_what_changed_since_its_last_look() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.typ("X");
        let name = h.app.name();
        let diff_path = h.path.with_file_name(format!(".{name}.diff"));
        let msg = h.app.saved_message();
        assert_eq!(msg, format!("[draft] saved \"{name}\": lines 1 changed (diff in .{name}.diff)"));
        let diff = fs::read_to_string(&diff_path).unwrap();
        assert!(diff.contains("-one\n+Xone\n"), "{diff}");
        assert_eq!(h.app.saved_message(), format!("[draft] saved \"{name}\": no changes since your last look"));
        // the agent's own edit is what it has seen: the next diff starts there
        fs::write(&h.path, "Xone\ntwo (agent)\nthree\n").unwrap();
        h.app.poll_disk();
        h.typ("Y");
        h.app.saved_message();
        let diff = fs::read_to_string(&diff_path).unwrap();
        assert!(diff.contains("-Xone\n+XYone\n"), "{diff}");
        assert!(!diff.contains("-two") && !diff.contains("+two"), "the agent's own change isn't sent back: {diff}");
        let _ = fs::remove_file(diff_path);
    }

    #[test]
    fn ctrl_enter_opens_the_request_box_and_esc_closes_it() {
        let mut h = Harness::new("one\ntwo", 60, 12);
        let key = |code, modifiers| Event::Key(KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: KeyEventState::NONE });
        h.app.handle(key(KeyCode::Enter, KeyModifiers::CONTROL));
        h.typ("hi");
        let screen = h.frame().join("\n");
        assert!(screen.contains("› hi"), "the request box: {screen}");
        assert_eq!(h.app.doc.lines, vec!["one", "two"], "typing went to the box, not the draft");
        h.app.handle(key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!h.frame().join("\n").contains("› hi"));
        h.app.handle(key(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::SHIFT));
        assert_eq!(h.app.doc.lines[0], "⟦⟧one", "Ctrl+Shift+Enter: a note");
    }

    #[test]
    fn the_header_names_the_destination_target_and_gist() {
        let mut h = Harness::new("x", 70, 6);
        h.app.set_skill_root(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../skills/draft-beside"));
        h.app.path = PathBuf::from("/tmp/slack #general (release notes).md");
        let top = h.frame()[0].clone();
        assert!(top.contains("✎ SLACK · #general · release notes"), "{top}");
        assert!(top.trim_end().ends_with("mrkdwn"), "{top}");
        h.app.path = PathBuf::from("/tmp/linear-doc (gateway).md");
        let top = h.frame()[0].clone();
        assert!(top.contains("✎ LINEAR DOC · gateway") && top.trim_end().ends_with("markdown"), "{top}");
    }

    #[test]
    fn a_draft_is_read_the_way_its_destination_writes() {
        let dir = std::env::temp_dir().join(format!("draft-editor-dialect-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (name, raw_stars) in [("slack #x (t).md", false), ("email @a (t).md", true), ("linear-doc (t).md", false)] {
            let path = dir.join(name);
            fs::write(&path, "x\n*a* **b**").unwrap();
            let mut app = App::new(path.clone(), "x\n*a* **b**");
            app.set_skill_root(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../skills/draft-beside"));
            app.refresh();
            assert_eq!(!app.an.lines[1].is_hidden(0), raw_stars, "{name}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_cursor_line_shows_raw_and_others_rendered() {
        let mut h = Harness::new("**bold** one\n**bold** two", 40, 6);
        let screen = h.frame();
        assert!(screen[1].contains("**bold** one"), "the cursor's line as typed");
        assert!(screen[2].contains("bold two") && !screen[2].contains("**"), "the next line rendered");
    }
}
