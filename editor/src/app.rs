// The editor: the draft's rows on screen, the keys and the mouse, and the
// file kept in step with the disk.
use crate::doc::{Doc, Pos};
use crate::highlight::Highlighter;
use crate::layout::{cursor_xy, hit, line_rows, table_rows, Ctx, Row, DIM};
use crate::md::{analyze, Analysis};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::Backend;
use ratatui::style::{Color, Modifier, Style};
use ratatui::{Frame, Terminal};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const SELECTION: Color = Color::Rgb(0x3b, 0x4b, 0x6b);
const SCROLL_STEP: usize = 1;

pub struct App {
    doc: Doc,
    path: PathBuf,
    title: String,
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    version: u64,
    width: usize,
    raw_line: usize,
    raw_mode: bool,
}

fn title_of(path: &PathBuf) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("draft");
    let (dest, rest) = stem.split_once(' ').unwrap_or((stem, ""));
    let gist = rest.rsplit_once('(').map(|(_, g)| g.trim_end_matches(')')).unwrap_or(rest);
    let dest = dest.replace('-', " ").to_uppercase();
    if gist.is_empty() { dest } else { format!("{dest} · {gist}") }
}

impl App {
    pub fn new(path: PathBuf, text: &str) -> Self {
        let doc = Doc::new(text);
        let an = analyze(&doc.lines);
        // coloured on the first refresh
        App {
            title: title_of(&path),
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
        }
    }

    fn refresh(&mut self) {
        if self.an_version != self.doc.version {
            self.an = analyze(&self.doc.lines);
            self.highlighter.apply(&mut self.an, &self.doc.lines);
            self.an_version = self.doc.version;
        }
    }

    fn raw_line(&self) -> usize {
        self.raw_pin.unwrap_or(self.doc.cursor.line)
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx { lines: &self.doc.lines, an: &self.an, width: self.width }
    }

    /// Every line's rows as they show now
    fn rows(&self) -> Rc<Vec<Vec<Row>>> {
        let key = LayoutKey {
            version: self.doc.version,
            width: self.width,
            raw_line: self.raw_line(),
            raw_mode: self.raw_mode,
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
        let right = if self.raw_mode { "markdown · text" } else { "markdown" };
        buf.set_stringn(area.x + 1, area.y, &self.title, area.width as usize - 2, head.add_modifier(Modifier::BOLD));
        let rx = area.x + area.width.saturating_sub(right.len() as u16 + 1);
        buf.set_string(rx, area.y, right, head);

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
        let keys = " Ctrl+T rich/text · Ctrl+Q quit ─";
        let fill = (area.width as usize).saturating_sub(left.chars().count() + keys.chars().count());
        let line = format!("{left}{}{keys}", "─".repeat(fill));
        buf.set_stringn(area.x, fy, &line, area.width as usize, head);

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
                self.doc.insert(&s);
                self.follow = true;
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
        let c = self.doc.cursor;
        match k.code {
            KeyCode::Char('q') if ctrl => self.quit = true,
            KeyCode::Char('s') if cmd => {
                self.save_now();
                self.toast("Saved");
            }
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
    fn the_cursor_line_shows_raw_and_others_rendered() {
        let mut h = Harness::new("**bold** one\n**bold** two", 40, 6);
        let screen = h.frame();
        assert!(screen[1].contains("**bold** one"), "the cursor's line as typed");
        assert!(screen[2].contains("bold two") && !screen[2].contains("**"), "the next line rendered");
    }
}
