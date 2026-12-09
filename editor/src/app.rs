// The editor: the draft's rows on screen, the keys and the mouse, and the
// file kept in step with the disk.
use crate::agent::{reply_lines, reply_path, Agent};
use crate::boxes::{self, Place};
use crate::changes::changes;
use crate::extras::Extra;
use crate::mascot::Mascot;
use crate::term::NoClear;
use crate::doc::{Doc, Pos};
use crate::highlight::Highlighter;
use crate::layout::{Atom, block_width, cursor_xy, hbar_offset, hbar_thumb, hit, line_rows, table_rows, Ctx, Row, DIM, NOTE_COLORS};
use crate::md::{analyze, analyze_as, Analysis, Dialect};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::Backend;
use ratatui::layout::{Position, Rect};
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
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const AUTOSAVE: Duration = Duration::from_millis(300);
const DISK_CHECK: Duration = Duration::from_secs(3);
const RESIZE_SETTLE: Duration = Duration::from_millis(30);
const FRAME: Duration = Duration::from_millis(16);
const GESTURE_REST: Duration = Duration::from_millis(150);

/// What wakes the editor's loop
enum Wake {
    Input(Event),
    Disk,
    Agent,
}

/// The header's underline and the scroll bar's line; the bar's part in view
const LINE: Color = Color::Rgb(0x4a, 0x4f, 0x5a);
const THUMB: Color = Color::Rgb(0xe0, 0xe2, 0xea);

const SELECTION: Color = Color::Rgb(0x3b, 0x4b, 0x6b);
const SCROLL_STEP: usize = 1;

pub struct App {
    doc: Doc,
    pub path: PathBuf,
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
    /// The draft's size and time on disk when last looked at, and when
    disk_stat: Option<(SystemTime, u64)>,
    disk_checked: Instant,
    disk_changed: bool,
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
    /// the next key), and its mascot's state (done, fail, idle)
    popup: Option<(Vec<String>, Option<Instant>, &'static str)>,
    /// The request being typed in the agent's box
    ask: Option<Ask>,
    reply_mtime: Option<SystemTime>,
    /// The draft as the agent last saw it: as it wrote it, or as a message
    /// last told it. Its messages carry the changes since.
    agent_seen: String,
    /// The destinations' labels and colours (assets/destinations.json), and
    /// the destination's logo's image id once it's sent to the terminal
    dests: serde_json::Value,
    logo: Option<u32>,
    find: Option<Find>,
    /// Where the last frame put the cursor
    cursor_at: Option<Position>,
    /// The scroll bar as last drawn, and while it's dragged, where in its
    /// part in view it was grabbed
    bar: Option<Bar>,
    /// Where in the part in view it was grabbed, and the pointer's row since
    bar_grab: Option<(usize, u16)>,
    /// How far each code block (by its first line) is scrolled sideways,
    /// counted in hscroll_version for the layout; the code blocks' bars on
    /// screen (row and block), and one grabbed: its block, where in its part
    /// in view, and the pointer's column since
    hscroll: HashMap<usize, usize>,
    hscroll_version: u64,
    hbars: Vec<(u16, usize)>,
    hbar_grab: Option<(usize, usize, u16)>,
    /// The scroll gesture under way. Its direction is settled once it's
    /// clear, and kept until the wheel rests, so a swipe's stray steps the
    /// other way move nothing: a sideways swipe over a code block doesn't
    /// scroll the draft, nor a scroll of the draft move a block sideways.
    gesture: Option<Gesture>,
    /// The agent's mascot, the kind it's for, and what its box shows since
    /// when, to animate it
    mascot: Option<Mascot>,
    mascot_kind: String,
    /// What stands before each ⟦note⟧: the mascot's still idle frame, or
    /// the agent's glyph; counted in marker_version for the layout
    note_marker: Vec<Atom>,
    marker_version: u64,
    box_shown: (String, Instant),
    mascot_next: Option<Instant>,
    /// The last text found, for F3 / Shift+F3, and the draft's version its
    /// matches stay highlighted for
    last_search: String,
    find_shown: Option<u64>,
    help: bool,
    /// The optional extras' checklist, while it's shown; the agent kind it
    /// was last offered for; and setting them up, once it's begun
    extras: Option<Offer>,
    extras_for: Option<String>,
    extras_work: Option<Arc<Mutex<Work>>>,
    /// The offer to bring the editor up to the plugin's version, while it's
    /// shown, and the version last offered, so a no isn't asked again
    update: Option<Update>,
    update_for: Option<String>,
    /// The editor to reopen the draft in, once the loop ends
    pub relaunch: Option<PathBuf>,
    /// The loop runs: the update and extras offers come up only then, never
    /// in tests
    running: bool,
}

/// The offer to update the editor to the plugin's version
enum Update {
    /// Asking; with a build of the plugin's checkout, which only a rebuild
    /// brings up to date, telling
    Ask { version: String, rebuild: bool },
    Downloading { version: String, progress: Arc<Mutex<crate::update::Progress>>, rx: Receiver<Result<PathBuf, String>> },
    Failed { version: String, error: String },
}

/// The optional extras offered: which are ticked, and the row the arrows
/// are on; once they're being set up, when the box closes by itself after
/// all went well
struct Offer {
    items: Vec<Extra>,
    ticked: Vec<bool>,
    current: usize,
    closes: Option<Instant>,
}

/// Setting up the ticked extras, in the background: the steps done of all of
/// them, the one under way, and each extra's outcome
#[derive(Default)]
struct Work {
    done: usize,
    total: usize,
    now: String,
    current: Option<Extra>,
    results: Vec<(Extra, Result<String, String>)>,
    finished: bool,
    /// The editor has taken the outcome in (the mascot and logo loaded again)
    taken_in: bool,
}

/// A scroll gesture. Its direction settles once it's clear (a touchpad's
/// up-down scroll carries about as many stray sideways steps as up-down
/// ones; a sideways swipe hardly any up-down), and switches when its latest
/// steps clearly go the other way: a scroll right after a swipe, before the
/// swipe's coasting has died down, is one gesture. Steps against its
/// direction move nothing. The rules come from recorded gestures
/// (tests/gestures.jsonl, made with the gesture-lab tool).
struct Gesture {
    h: usize,
    v: usize,
    sideways: Option<bool>,
    recent: std::collections::VecDeque<bool>,
    /// The code block its sideways steps are over, and its last step's time
    block: Option<usize>,
    last: Instant,
}

impl Gesture {
    fn new(now: Instant) -> Self {
        Gesture {
            h: 0,
            v: 0,
            sideways: None,
            recent: std::collections::VecDeque::new(),
            block: None,
            last: now,
        }
    }

    /// A step (sideways or not, and which way): the steps to apply now, as
    /// sideways or not and how many which way
    fn step(&mut self, sideways: bool, dir: isize) -> Option<(bool, isize)> {
        self.recent.push_back(sideways);
        if self.recent.len() > 5 {
            self.recent.pop_front();
        }
        let Some(current) = self.sideways else {
            // nothing moves until it's clear: sideways once it's three or
            // more sideways steps and twice the up-down ones, up-down once
            // those outnumber the sideways (a mouse wheel's first click).
            // Then it moves from this step on; the steps before it stay
            // unapplied, which would jump the view
            if sideways {
                self.h += 1;
            } else {
                self.v += 1;
            }
            let settled = if self.h >= 3 && self.h > 2 * self.v {
                true
            } else if self.v > self.h {
                false
            } else {
                return None;
            };
            self.sideways = Some(settled);
            return Some((settled, dir));
        };
        let count = |n: usize, side: bool| self.recent.iter().rev().take(n).filter(|s| **s == side).count();
        // switches: to up-down on two of the last three steps, to sideways on
        // four of the last five
        if current && count(3, false) >= 2 {
            self.sideways = Some(false);
        } else if !current && count(5, true) >= 4 {
            self.sideways = Some(true);
        }
        (self.sideways == Some(sideways)).then_some((sideways, dir))
    }
}

/// The scroll bar on screen: its column and first row, its height, the part
/// in view (start and size, in its rows), and the draft's height in rows
#[derive(Clone, Copy)]
struct Bar {
    x: u16,
    y: u16,
    h: usize,
    start: usize,
    size: usize,
    total: usize,
}

/// The find box: its text, and where things were when it opened, to go back
/// to on Esc
struct Find {
    text: String,
    cursor: usize,
    origin: (Pos, Option<Pos>, (usize, usize)),
    current: Option<(Pos, Pos)>,
    count: (usize, usize),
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
    hscroll: u64,
    marker: u64,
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
            disk_stat: None,
            disk_checked: Instant::now(),
            disk_changed: false,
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
            dests: serde_json::from_str(crate::assets::DESTINATIONS).unwrap_or(serde_json::Value::Null),
            logo: None,
            find: None,
            cursor_at: None,
            bar: None,
            bar_grab: None,
            hscroll: HashMap::new(),
            hscroll_version: 0,
            hbars: Vec::new(),
            hbar_grab: None,
            gesture: None,
            mascot: None,
            mascot_kind: String::new(),
            note_marker: vec![Atom::deco("• ", Style::default().fg(NOTE_COLORS.1))],
            marker_version: 0,
            box_shown: (String::new(), Instant::now()),
            mascot_next: None,
            last_search: String::new(),
            find_shown: None,
            help: false,
            extras: None,
            extras_for: None,
            extras_work: None,
            update: None,
            update_for: None,
            relaunch: None,
            running: false,
        }
    }

    /// The destination's logo sent to the terminal as a 2-cell image: the
    /// service's own icon in the data folder's icons/ (extras.rs), else
    /// the plugin's generic one
    fn load_logo(&mut self) {
        let name = self.name();
        let d = self.dests.get(name.split(' ').next().unwrap_or(""));
        let (Some(icon), Some(id)) = (d.and_then(|d| d["icon"].as_str()), d.and_then(|d| d["image_id"].as_u64())) else {
            return;
        };
        let own = fs::read(crate::mascot::data_dir().join("icons").join(icon)).ok();
        if let Some(png) = own.or_else(|| crate::assets::logo(icon).map(<[u8]>::to_vec)) {
            if crate::mascot::send_image(&mut io::stdout(), &png, id as u32, 2, 1).is_ok() {
                self.logo = Some(id as u32);
            }
        }
    }

    /// The destination's colour (destinations.json)
    fn dest_color(&self) -> Color {
        let name = self.name();
        let dest = name.split(' ').next().unwrap_or("");
        self.dests
            .get(dest)
            .and_then(|d| d.get("color"))
            .and_then(|v| v.as_str())
            .and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok())
            .map(|v| Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
            .unwrap_or(Color::Rgb(0xe5, 0xc0, 0x7b))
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
        let color = self.dest_color();
        let dim = Style::default().fg(DIM);
        let text = Style::default().fg(Color::Rgb(0xe0, 0xe2, 0xea));
        let mut spans = match self.logo {
            Some(id) => vec![
                Span::styled(crate::mascot::cells(2, 0), Style::default().fg(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8))),
                Span::styled(format!(" {label}"), Style::default().fg(color).add_modifier(Modifier::BOLD)),
            ],
            None => vec![Span::styled(format!("✎ {label}"), Style::default().fg(color).add_modifier(Modifier::BOLD))],
        };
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
        self.update_note_marker();
    }

    fn name(&self) -> String {
        self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("draft").to_string()
    }

    fn agent_name(&self) -> String {
        self.agent.as_ref().map(|a| a.profile.name.clone()).unwrap_or_else(|| "Agent".into())
    }

    fn notice(&mut self, text: &str, secs: u64) {
        self.popup = Some((vec![text.to_string()], Some(Instant::now() + Duration::from_secs(secs)), "idle"));
    }

    /// The agent's last reply, for a while or until the next key
    fn show_reply(&mut self, secs: Option<u64>) {
        let lines = reply_lines(&self.path);
        if lines.is_empty() {
            let text = format!("No reply from {} yet", self.agent_name());
            self.notice(&text, 3);
            return;
        }
        self.popup = Some((lines, secs.map(|s| Instant::now() + Duration::from_secs(s)), "done"));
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

    /// The mascot frame for the box shown (key names it: a new box starts
    /// the animation over), noting when the next frame is due
    fn mascot_frame(&mut self, key: &str, state: &str) -> Option<Span<'static>> {
        if self.box_shown.0 != key {
            self.box_shown = (key.to_string(), Instant::now());
        }
        let (span, next) = self.mascot.as_ref()?.frame(state, self.box_shown.1.elapsed())?;
        self.mascot_next = next.map(|d| Instant::now() + d);
        Some(span)
    }

    /// The agent's mascot sent to the terminal, for the agent in its pane
    /// now
    fn load_mascot(&mut self) {
        let Some(a) = &self.agent else { return };
        if a.kind == self.mascot_kind {
            return;
        }
        self.mascot_kind = a.kind.clone();
        self.mascot = a.profile.mascot_image_id.and_then(|id| Mascot::load(&a.kind, id, &mut io::stdout()));
        self.update_note_marker();
    }

    /// Offers to bring the editor up to the plugin's version when it's
    /// another, once per version
    fn check_version(&mut self) {
        if self.update.is_some() {
            return;
        }
        let Some(skill) = crate::update::skill_dir() else { return };
        let Some(version) = crate::update::wanted(&skill) else { return };
        if self.update_for.as_deref() == Some(version.as_str()) {
            return;
        }
        self.update_for = Some(version.clone());
        self.extras = None;
        self.update = Some(Update::Ask { rebuild: crate::update::local_build(&skill).is_some(), version });
    }

    fn update_key(&mut self, k: KeyEvent) {
        match (&self.update, k.code) {
            (Some(Update::Downloading { .. }), _) => {}
            (Some(Update::Ask { rebuild: true, .. }), KeyCode::Esc | KeyCode::Enter) => self.update = None,
            (Some(Update::Ask { version, .. } | Update::Failed { version, .. }), KeyCode::Enter) => {
                let version = version.clone();
                let progress = Arc::new(Mutex::new(crate::update::Progress::default()));
                let (tx, rx) = channel();
                let (v, p) = (version.clone(), progress.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(crate::update::download(&v, p));
                });
                self.update = Some(Update::Downloading { version, progress, rx });
            }
            (Some(_), KeyCode::Esc) => self.update = None,
            _ => {}
        }
    }

    /// A finished download: the draft reopens in the new editor
    fn poll_update(&mut self) {
        let Some(Update::Downloading { version, rx, .. }) = &self.update else { return };
        let Ok(r) = rx.try_recv() else { return };
        let version = version.clone();
        match r {
            Ok(editor) => {
                self.update = None;
                self.relaunch = Some(editor);
                self.quit = true;
            }
            Err(error) => self.update = Some(Update::Failed { version, error }),
        }
    }

    /// Stops following the agent, before the editor ends or reopens
    pub fn stop_agent(&self) {
        if let Some(a) = &self.agent {
            a.stop();
        }
    }

    /// Offers the optional extras not set up yet, once, for the agent in
    /// its pane now
    fn offer_extras(&mut self) {
        let kind = self.agent.as_ref().map(|a| a.kind.clone()).unwrap_or_default();
        if self.extras_for.as_deref() == Some(kind.as_str()) || self.extras.is_some() || self.extras_work.is_some() || self.update.is_some() {
            return;
        }
        self.extras_for = Some(kind.clone());
        let has_mascot = self.agent.as_ref().is_some_and(|a| a.profile.mascot_image_id.is_some());
        let data = crate::mascot::data_dir();
        let items = crate::extras::to_offer(&data, &kind, has_mascot);
        if items.is_empty() {
            return;
        }
        crate::extras::remember(&data, &kind, &items);
        self.extras = Some(Offer { ticked: vec![true; items.len()], items, current: 0, closes: None });
    }

    fn extras_key(&mut self, k: KeyEvent) {
        let Some(o) = self.extras.as_mut() else { return };
        if let Some(w) = &self.extras_work {
            // while they're set up the box shows how far; Esc hides it and
            // the work goes on
            let finished = w.lock().unwrap().finished;
            if k.code == KeyCode::Esc || (finished && k.code == KeyCode::Enter) {
                self.extras = None;
                if finished {
                    self.extras_work = None;
                }
            }
            return;
        }
        let n = o.items.len();
        match k.code {
            KeyCode::Up => o.current = (o.current + n - 1) % n,
            KeyCode::Down => o.current = (o.current + 1) % n,
            KeyCode::Char(' ') => o.ticked[o.current] = !o.ticked[o.current],
            KeyCode::Esc => self.extras = None,
            KeyCode::Enter => {
                let wanted: Vec<Extra> = o.items.iter().zip(&o.ticked).filter(|(_, t)| **t).map(|(e, _)| *e).collect();
                if wanted.is_empty() {
                    self.extras = None;
                    return;
                }
                self.set_up_extras(wanted);
            }
            _ => {}
        }
    }

    /// Sets up the extras in the background; the box shows how far
    fn set_up_extras(&mut self, wanted: Vec<Extra>) {
        let kind = self.agent.as_ref().map(|a| a.kind.clone()).unwrap_or_default();
        let total = wanted.iter().map(|e| e.steps(&kind)).sum();
        let work = Arc::new(Mutex::new(Work { total, ..Work::default() }));
        self.extras_work = Some(work.clone());
        std::thread::spawn(move || {
            let data = crate::extras::data();
            for e in wanted {
                work.lock().unwrap().current = Some(e);
                let w = work.clone();
                let r = crate::extras::set_up(&data, e, &kind, &crate::extras::download, &mut |now| {
                    let mut w = w.lock().unwrap();
                    w.done = (w.done + 1).min(w.total);
                    w.now = now;
                });
                let mut w = work.lock().unwrap();
                w.results.push((e, r));
                w.current = None;
            }
            let mut w = work.lock().unwrap();
            w.done = w.total;
            w.finished = true;
        });
    }

    /// Setting up the extras finished: they show at once, and the box closes
    /// by itself shortly when all went well
    fn poll_extras(&mut self) {
        if self.extras.as_ref().and_then(|o| o.closes).is_some_and(|t| Instant::now() >= t) {
            self.extras = None;
            self.extras_work = None;
            return;
        }
        let Some(work) = self.extras_work.clone() else { return };
        let ok = {
            let mut w = work.lock().unwrap();
            if !w.finished || w.taken_in {
                return;
            }
            w.taken_in = true;
            w.results.iter().all(|(_, r)| r.is_ok())
        };
        self.mascot_kind.clear();
        self.load_mascot();
        self.load_logo();
        match self.extras.as_mut() {
            Some(o) if ok => o.closes = Some(Instant::now() + Duration::from_millis(1500)),
            Some(_) => {}
            None => self.extras_work = None,
        }
    }

    /// The marker before notes: the mascot's still idle frame, else the
    /// agent's glyph, in its text colour
    fn update_note_marker(&mut self) {
        let text = Style::default().fg(self.note_colors().1);
        let mut marker = Vec::new();
        match self.mascot.as_ref().and_then(|m| m.frame("idle", Duration::ZERO).map(|f| (f, m.cols))) {
            Some(((span, _), cols)) => marker.push(Atom { sym: span.content.to_string(), w: cols, style: span.style, src: None, target: None }),
            None => marker.push(Atom::deco(&self.agent.as_ref().map_or("•".to_string(), |a| a.profile.glyph.clone()), text)),
        }
        marker.push(Atom::deco(" ", text));
        self.note_marker = marker;
        self.marker_version += 1;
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

    // ── find ──────────────────────────────────────────────────────────────

    fn open_find(&mut self) {
        let origin = (self.doc.cursor, self.doc.anchor, self.top);
        let text = self.last_search.clone();
        let cursor = text.len();
        self.find = Some(Find { text, cursor, origin, current: None, count: (0, 0) });
        self.update_find(None);
    }

    /// The match to show: the first from where find started, or the next or
    /// previous one from the current, wrapping around the draft
    fn update_find(&mut self, step: Option<bool>) {
        let Some(f) = self.find.as_mut() else { return };
        let matches = self.doc.find_all(&f.text);
        if matches.is_empty() {
            f.current = None;
            f.count = (0, 0);
            return;
        }
        let i = match (step, f.current) {
            (Some(true), Some(cur)) => matches.iter().position(|m| m.0 > cur.0).unwrap_or(0),
            (Some(false), Some(cur)) => matches.iter().rposition(|m| m.0 < cur.0).unwrap_or(matches.len() - 1),
            _ => matches.iter().position(|m| m.0 >= f.origin.0).unwrap_or(0),
        };
        f.current = Some(matches[i]);
        f.count = (i + 1, matches.len());
        self.doc.anchor = None;
        self.doc.cursor = matches[i].0;
        self.follow = true;
    }

    fn find_key(&mut self, k: KeyEvent) {
        let Some(f) = self.find.as_mut() else { return };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        match k.code {
            KeyCode::Esc => {
                let (cursor, anchor, top) = f.origin;
                self.find = None;
                self.find_shown = None;
                self.doc.cursor = cursor;
                self.doc.anchor = anchor;
                self.top = top;
            }
            KeyCode::Char('c') if ctrl => {
                self.find = None;
                self.find_key(KeyEvent::from(KeyCode::Esc));
            }
            KeyCode::Enter if shift => self.update_find(Some(false)),
            KeyCode::Enter => {
                let f = self.find.take().unwrap();
                self.last_search = f.text;
                if let Some((a, b)) = f.current {
                    self.doc.anchor = Some(a);
                    self.doc.cursor = b;
                    self.find_shown = Some(self.doc.version);
                }
            }
            KeyCode::Down | KeyCode::F(3) if !shift => self.update_find(Some(true)),
            KeyCode::Up | KeyCode::F(3) => self.update_find(Some(false)),
            KeyCode::Backspace if f.cursor > 0 => {
                let prev = f.text[..f.cursor].char_indices().last().map(|(i, _)| i).unwrap_or(0);
                f.text.replace_range(prev..f.cursor, "");
                f.cursor = prev;
                self.update_find(None);
            }
            KeyCode::Left if f.cursor > 0 => {
                f.cursor = f.text[..f.cursor].char_indices().last().map(|(i, _)| i).unwrap_or(0);
            }
            KeyCode::Right if f.cursor < f.text.len() => {
                f.cursor += f.text[f.cursor..].chars().next().map(char::len_utf8).unwrap_or(0);
            }
            KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::SUPER) => {
                f.text.insert(f.cursor, c);
                f.cursor += c.len_utf8();
                self.update_find(None);
            }
            _ => {}
        }
    }

    /// F3 / Shift+F3 with the find box closed: the next or previous match of
    /// the last text found, selected
    fn find_again(&mut self, forward: bool) {
        let matches = self.doc.find_all(&self.last_search);
        let c = self.doc.selection().map(|s| s.0).unwrap_or(self.doc.cursor);
        let m = if forward {
            matches.iter().find(|m| m.0 > c).or(matches.first())
        } else {
            matches.iter().rev().find(|m| m.0 < c).or(matches.last())
        };
        if let Some(&(a, b)) = m {
            self.doc.anchor = Some(a);
            self.doc.cursor = b;
            self.find_shown = Some(self.doc.version);
            self.follow = true;
        }
    }

    /// The matches to highlight, and the current one
    fn find_marks(&self) -> (Vec<(Pos, Pos)>, Option<(Pos, Pos)>) {
        if let Some(f) = &self.find {
            return (self.doc.find_all(&f.text), f.current);
        }
        if self.find_shown == Some(self.doc.version) {
            return (self.doc.find_all(&self.last_search), None);
        }
        (Vec::new(), None)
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
        Ctx {
            lines: &self.doc.lines,
            an: &self.an,
            width: self.width,
            hscroll: &self.hscroll,
            note: self.note_colors(),
            note_marker: &self.note_marker,
        }
    }

    /// Every line's rows as they show now
    fn rows(&self) -> Rc<Vec<Vec<Row>>> {
        let key = LayoutKey {
            version: self.doc.version,
            width: self.width,
            raw_line: self.raw_line(),
            raw_mode: self.raw_mode,
            note: self.note_colors(),
            hscroll: self.hscroll_version,
            marker: self.marker_version,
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

    /// Scrolls so this many rows are off above the view, within the draft
    fn scroll_to_offset(&mut self, rows: &[Vec<Row>], offset: usize) {
        let total: usize = rows.iter().map(Vec::len).sum();
        let mut left = offset.min(total.saturating_sub(self.height));
        for (l, r) in rows.iter().enumerate() {
            if left < r.len() {
                self.top = (l, left);
                return;
            }
            left -= r.len();
        }
    }

    /// The pointer at row y of the scroll bar: the view follows, the part in
    /// view keeping where it was grabbed under the pointer
    fn drag_bar(&mut self, rows: &[Vec<Row>], y: u16) {
        let (Some(bar), Some((grab, last))) = (self.bar, self.bar_grab) else { return };
        // the view moves only as the pointer does
        if y == last {
            return;
        }
        self.bar_grab = Some((grab, y));
        let at = (y.saturating_sub(bar.y) as usize).saturating_sub(grab);
        // the bar's mapping turned around, rounded the same way, so the part
        // in view lands on the row the pointer is at
        let (max, track) = (bar.total - bar.h, (bar.h - bar.size).max(1));
        let offset = (at.min(track) * max + track / 2) / track;
        self.scroll_to_offset(rows, offset);
    }

    /// Scrolls a code block sideways, within its widest line
    fn set_hscroll(&mut self, block: usize, off: usize) {
        let total = block_width(&self.ctx(), block);
        let off = off.min(total.saturating_sub(self.width));
        if self.hscroll.get(&block).copied().unwrap_or(0) != off {
            self.hscroll.insert(block, off);
            self.hscroll_version += 1;
        }
    }

    /// The cursor's code block scrolled so the cursor is in view
    fn hscroll_to_cursor(&mut self) {
        let c = self.doc.cursor;
        let Some(block) = self.an.lines.get(c.line).and_then(|i| i.block) else { return };
        if self.an.lines[c.line].kind != crate::md::Kind::Code {
            return;
        }
        let x = unicode_width::UnicodeWidthStr::width(self.doc.lines[c.line][..c.col].replace('\t', "    ").as_str());
        let off = self.hscroll.get(&block).copied().unwrap_or(0);
        if x < off {
            self.set_hscroll(block, x);
        } else if x >= off + self.width {
            self.set_hscroll(block, x + 1 - self.width);
        }
    }

    /// A wheel step: up-down steps scroll the draft (added up and applied
    /// once per batch of events), sideways ones the code block under the
    /// pointer, as the gesture's direction allows
    fn wheel_step(&mut self, sideways: bool, dir: isize, row: u16) {
        let now = Instant::now();
        let mut g = match self.gesture.take() {
            Some(g) if now.duration_since(g.last) < GESTURE_REST => g,
            _ => Gesture::new(now),
        };
        g.last = now;
        if sideways {
            if let Some(b) = self.block_at(row) {
                g.block = Some(b);
            }
        }
        match g.step(sideways, dir) {
            Some((true, n)) => {
                if let Some(b) = g.block {
                    let off = self.hscroll.get(&b).copied().unwrap_or(0) as isize + 2 * n;
                    self.set_hscroll(b, off.max(0) as usize);
                }
            }
            Some((false, n)) => self.pending_scroll += n * SCROLL_STEP as isize,
            None => {}
        }
        self.gesture = Some(g);
    }

    /// The code block under the pointer, by the screen row
    fn block_at(&self, row: u16) -> Option<usize> {
        let y = row.checked_sub(self.origin.1)? as usize;
        let &(l, _) = self.screen.get(y)?;
        self.an.lines.get(l)?.block
    }

    /// How many rows are scrolled off above the view
    fn offset_from_start(&self, rows: &[Vec<Row>]) -> usize {
        let (l, o) = self.top;
        rows[..l.min(rows.len())].iter().map(Vec::len).sum::<usize>() + o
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
        self.cursor_at = None;
        let area = f.area();
        // the header, a line under it, the text (a margin left, a margin and
        // the scroll bar right), the footer
        self.width = (area.width as usize).saturating_sub(4).max(10);
        self.height = (area.height as usize).saturating_sub(3).max(1);
        self.origin = (area.x + 1, area.y + 2);
        self.refresh();
        let rows = self.rows();
        self.clamp_top(&rows);
        if self.follow {
            self.hscroll_to_cursor();
            let rows = self.rows();
            self.scroll_to_cursor(&rows);
            self.follow = false;
        }
        let rows = self.rows();
        let sel = self.doc.selection();
        let (found, current) = self.find_marks();
        let current_bg = self.dest_color();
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
        self.hbars.clear();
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
                if let Some(src) = a.src {
                    let p = Pos::new(l, src);
                    let within = |(s, e): (Pos, Pos)| p >= s && p < e;
                    if current.is_some_and(within) {
                        style = style.bg(current_bg).fg(Color::Rgb(0x1c, 0x1c, 0x1c));
                    } else if found.iter().any(|m| within(*m)) {
                        style = style.bg(Color::Rgb(0x6b, 0x53, 0x00)).fg(Color::Rgb(0xee, 0xf1, 0xf8));
                    }
                    if sel.is_some_and(within) {
                        style = style.bg(SELECTION);
                    }
                }
                if a.w > 0 {
                    buf.set_stringn(self.origin.0 + x as u16, sy, &a.sym, a.w, style);
                }
                x += a.w;
            }
            self.screen.push((l, o));
            if let Some(b) = row.hbar {
                self.hbars.push((sy, b));
            }
            y += 1;
            o += 1;
        }

        // the line under the header
        let line = Style::default().fg(LINE);
        buf.set_string(area.x, area.y + 1, "─".repeat(area.width as usize), line);

        // the scroll bar: a thin grey line, the part in view white, when the
        // draft is longer than the window
        let total: usize = rows.iter().map(Vec::len).sum();
        self.bar = None;
        if total > self.height {
            // the scroll range mapped onto the bar's free track, so the
            // draft's end puts the part in view at the bottom
            let above = self.offset_from_start(&rows);
            let h = self.height;
            let size = (h * h / total).clamp(1, h);
            let (max, track) = (total - h, h - size);
            let start = (above.min(max) * track + max / 2) / max;
            let x = area.x + area.width - 1;
            self.bar = Some(Bar { x, y: self.origin.1, h, start, size, total });
            for y in 0..h {
                let on = y >= start && y < start + size;
                let style = Style::default().fg(if on { THUMB } else { LINE });
                buf.set_string(x, self.origin.1 + y as u16, "│", style);
            }
        }

        // footer: the keybinds hint first; on a narrow window the count
        // goes, then the hint gets shorter
        let fy = area.y + area.height - 1;
        let width = area.width as usize;
        let chars = self.doc.lines.iter().map(|l| l.chars().count() + 1).sum::<usize>().saturating_sub(1);
        let hint = [" Ctrl+Shift+? Show keybinds ", " Ctrl+Shift+? keybinds "]
            .into_iter()
            .find(|h| width >= h.chars().count() + 4);
        let mut count = format!(" {chars} chars ");
        if let Some((t, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(4) {
                count = format!(" {t} ");
            }
        }
        let count_fits = width >= count.chars().count() + hint.map_or(0, |h| h.chars().count()) + 6;
        let border = Style::default().fg(LINE);
        let mut spans = vec![Span::styled("─", border)];
        if count_fits {
            spans.push(Span::styled(count, head));
        }
        let right_w = hint.map_or(0, |h| h.chars().count() + 1);
        let used: usize = spans.iter().map(|s| s.width()).sum();
        spans.push(Span::styled("─".repeat(width.saturating_sub(used + right_w)), border));
        if let Some(h) = hint {
            spans.push(Span::styled(h, head));
            spans.push(Span::styled("─", border));
        }
        buf.set_line(area.x, fy, &Line::from(spans), area.width);

        // the agent's box: the request being typed, a reply or notice, or
        // its working line
        let content = Rect { x: area.x, y: self.origin.1, width: area.width.saturating_sub(1), height: self.height as u16 };
        if self.popup.as_ref().is_some_and(|(_, until, _)| until.is_some_and(|t| Instant::now() >= t)) {
            self.popup = None;
        }
        let profile = self.agent.as_ref().map(|a| a.profile.clone()).unwrap_or_else(|| crate::agent::Profile {
            name: "Agent".into(),
            border: Color::Rgb(0x9a, 0xa3, 0xb5),
            text: Color::Rgb(0xc8, 0xcc, 0xd4),
            glyph: "•".into(),
            working: "Working".into(),
            mascot_image_id: None,
        });
        let text = Style::default().fg(profile.text);
        self.mascot_next = None;
        if let Some(u) = &self.update {
            let look = crate::agent::Profile {
                name: "Update".into(),
                border: self.dest_color(),
                text: Color::Rgb(0xe0, 0xe2, 0xea),
                glyph: String::new(),
                working: String::new(),
                mascot_image_id: None,
            };
            let (white, dim) = (Style::default().fg(look.text), Style::default().fg(Color::Rgb(0x8a, 0x90, 0x9c)));
            let key = Style::default().fg(look.border);
            let hints = |h: &[(&str, &str)]| -> Line<'static> {
                Line::from(h.iter().flat_map(|(k, d)| [Span::styled(k.to_string(), key), Span::styled(format!(" {d}   "), dim)]).collect::<Vec<_>>())
            };
            let have = crate::update::VERSION;
            let mut lines = vec![];
            match u {
                Update::Ask { version, rebuild } => {
                    lines.push(Line::from(Span::styled(format!("The editor is {have}, the plugin {version}."), white)));
                    if *rebuild {
                        lines.push(Line::from(Span::styled("Build it again: cargo build --release in editor/, then reopen the draft.", dim)));
                        lines.push(Line::default());
                        lines.push(hints(&[("Esc", "close")]));
                    } else {
                        lines.push(Line::from(Span::styled(format!("Update the editor to {version}? The draft reopens in it."), dim)));
                        lines.push(Line::default());
                        lines.push(hints(&[("Enter", "update"), ("Esc", "not now")]));
                    }
                }
                Update::Downloading { version, progress, .. } => {
                    let p = *progress.lock().unwrap();
                    // the bar and its label on one row of the box, however
                    // narrow the pane
                    let inner = (content.width as usize).saturating_sub(6).min(72);
                    let width = inner.saturating_sub(2 + crate::update::bar(p, 0).1.chars().count()).clamp(4, 36);
                    let (filled, label) = crate::update::bar(p, width);
                    lines.push(Line::from(Span::styled(format!("Downloading the editor {version}…"), white)));
                    lines.push(Line::default());
                    lines.push(Line::from(vec![
                        Span::styled("━".repeat(filled), Style::default().fg(look.border)),
                        Span::styled("━".repeat(width - filled), Style::default().fg(LINE)),
                        Span::styled(format!("  {label}"), dim),
                    ]));
                }
                Update::Failed { version, error } => {
                    lines.push(Line::from(Span::styled(format!("Couldn't update the editor to {version}: {error}"), white)));
                    lines.push(Line::default());
                    lines.push(hints(&[("Enter", "try again"), ("Esc", "close")]));
                }
            }
            boxes::draw_at(f.buffer_mut(), content, Place::Center, &look, None, &lines, 30, Some(72), None);
            return;
        }
        if let Some(o) = &self.extras {
            let look = crate::agent::Profile {
                name: "Extras".into(),
                border: self.dest_color(),
                text: Color::Rgb(0xe0, 0xe2, 0xea),
                glyph: String::new(),
                working: String::new(),
                mascot_image_id: None,
            };
            let (white, dim) = (Style::default().fg(look.text), Style::default().fg(Color::Rgb(0x8a, 0x90, 0x9c)));
            let (green, red) = (Style::default().fg(Color::Rgb(0x7f, 0xc9, 0x7f)), Style::default().fg(Color::Rgb(0xe0, 0x6c, 0x75)));
            let key = Style::default().fg(look.border);
            let hints = |h: &[(&str, &str)]| -> Line<'static> {
                Line::from(h.iter().flat_map(|(k, d)| [Span::styled(k.to_string(), key), Span::styled(format!(" {d}   "), dim)]).collect::<Vec<_>>())
            };
            let w = o.items.iter().map(|e| e.label(&profile.name).chars().count()).max().unwrap_or(0);
            let mut lines = Vec::new();
            match self.extras_work.as_ref().map(|w| w.lock().unwrap()) {
                None => {
                    lines.push(Line::from(Span::styled("Set up the extras?", white)));
                    lines.push(Line::from(Span::styled("Downloaded onto this machine. You won't be asked again.", dim)));
                    lines.push(Line::default());
                    for (i, e) in o.items.iter().enumerate() {
                        let (dot, dot_style, row) = if o.ticked[i] { ("●", green, white) } else { ("○", white, dim) };
                        lines.push(Line::from(vec![
                            Span::styled(if i == o.current { "› " } else { "  " }, key),
                            Span::styled(format!("{dot} "), dot_style),
                            Span::styled(format!("{:<w$}", e.label(&profile.name)), row),
                        ]));
                    }
                    lines.push(Line::default());
                    lines.push(hints(&[("↑↓", "move"), ("Space", "toggle"), ("Enter", "download"), ("Esc", "no thanks")]));
                }
                Some(work) => {
                    let failed = work.results.iter().any(|(_, r)| r.is_err());
                    let title = match (work.finished, failed) {
                        (false, _) => "Setting up the extras…",
                        (true, false) => "The extras are set up.",
                        (true, true) => "Some extras couldn't be set up.",
                    };
                    lines.push(Line::from(Span::styled(title, white)));
                    lines.push(Line::default());
                    for (i, e) in o.items.iter().enumerate() {
                        let label = Span::styled(format!("{:<w$}", e.label(&profile.name)), if o.ticked[i] { white } else { dim });
                        let result = work.results.iter().find(|(r, _)| r == e).map(|(_, r)| r);
                        let (mark, note) = match (o.ticked[i], result) {
                            (false, _) => (Span::styled("–", dim), Span::styled("skipped", dim)),
                            (true, Some(Ok(said))) => (Span::styled("✓", green), Span::styled(said.clone(), dim)),
                            (true, Some(Err(why))) => (Span::styled("✗", red), Span::styled(why.clone(), red)),
                            (true, None) if work.current == Some(*e) => (Span::styled("›", key), Span::styled(work.now.clone(), dim)),
                            (true, None) => (Span::styled("·", dim), Span::styled("waiting", dim)),
                        };
                        lines.push(Line::from(vec![Span::raw("  "), mark, Span::raw(" "), label, Span::raw("  "), note]));
                    }
                    lines.push(Line::default());
                    // the bar and its percentage on one row, however narrow
                    // the pane
                    let inner = (content.width as usize).saturating_sub(6).min(72);
                    let width = inner.saturating_sub(5).clamp(4, 48);
                    let (filled, pct) = match work.total {
                        0 => (width, 100),
                        t => (work.done * width / t, work.done * 100 / t),
                    };
                    lines.push(Line::from(vec![
                        Span::styled("━".repeat(filled), key),
                        Span::styled("━".repeat(width - filled), Style::default().fg(LINE)),
                        Span::styled(format!(" {pct:>3}%"), dim),
                    ]));
                    lines.push(Line::default());
                    lines.push(match (work.finished, failed) {
                        (false, _) => hints(&[("Esc", "hide; it carries on")]),
                        (true, false) => Line::from(Span::styled("Showing them now.", dim)),
                        (true, true) => hints(&[("Enter", "close"), ("Esc", "close")]),
                    });
                }
            }
            boxes::draw_at(f.buffer_mut(), content, Place::Center, &look, None, &lines, 30, Some(72), None);
            return;
        }
        if self.help {
            let look = crate::agent::Profile {
                name: "Keybinds".into(),
                border: self.dest_color(),
                text: Color::Rgb(0xe0, 0xe2, 0xea),
                glyph: String::new(),
                working: String::new(),
                mascot_image_id: None,
            };
            let keys = help_lines(&profile.name);
            let w = keys.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0) + 2;
            let lines: Vec<Line> = keys
                .iter()
                .map(|(k, d)| {
                    Line::from(vec![
                        Span::styled(format!("{k:<w$}"), Style::default().fg(look.border)),
                        Span::styled(d.clone(), Style::default().fg(look.text)),
                    ])
                })
                .collect();
            boxes::draw_at(f.buffer_mut(), content, Place::Center, &look, None, &lines, 30, Some(72), None);
            return;
        }
        if let Some(fd) = &self.find {
            let (lines, (row, col)) = boxes::input_lines(&fd.text, fd.cursor, 30);
            let lines: Vec<Line> = lines.into_iter().map(|l| Line::from(Span::styled(l, text))).collect();
            let count = format!("{}/{}", fd.count.0, fd.count.1);
            let look = crate::agent::Profile {
                name: "Find".into(),
                border: self.dest_color(),
                text: Color::Rgb(0xe0, 0xe2, 0xea),
                glyph: String::new(),
                working: String::new(),
                mascot_image_id: None,
            };
            let lines: Vec<Line> =
                lines.into_iter().map(|l| Line::from(Span::styled(l.to_string(), Style::default().fg(look.text)))).collect();
            let (x, y, _) = boxes::draw_at(f.buffer_mut(), content, Place::TopRight, &look, Some(&count), &lines, 30, Some(30), None);
            self.cursor_at = Some(Position::new(x + col as u16, y + row as u16));
            f.set_cursor_position((x + col as u16, y + row as u16));
            return;
        }
        if let Some(ask) = &self.ask {
            let inner = boxes::max_width(content) - 4;
            let width = inner.min(44.max(ask.text.chars().count() + 4));
            let (lines, (row, col)) = boxes::input_lines(&ask.text, ask.cursor, width);
            let lines: Vec<Line> = lines.into_iter().map(|l| Line::from(Span::styled(l, text))).collect();
            let place = ask.place.as_ref().map(|(p, _)| p.trim_start_matches("lines ").trim_start_matches("line ").to_string());
            let mascot = self.mascot_frame("ask", "idle");
            let (x, y, _) = boxes::draw(f.buffer_mut(), content, &profile, place.as_deref(), &lines, width, mascot);
            self.cursor_at = Some(Position::new(x + col as u16, y + row as u16));
            f.set_cursor_position((x + col as u16, y + row as u16));
            return;
        }
        if let Some((lines, _, state)) = self.popup.clone() {
            let lines: Vec<Line> = lines.iter().map(|l| Line::from(Span::styled(l.clone(), text))).collect();
            let key = format!("popup {state} {}", lines.len());
            let mascot = self.mascot_frame(&key, state);
            boxes::draw(f.buffer_mut(), content, &profile, None, &lines, 20, mascot);
        } else if let Some(start) = self.agent.as_ref().filter(|a| a.working()).map(|a| a.work_start) {
            let secs = start.elapsed().as_secs();
            let time = if secs < 60 { format!("{secs}s") } else { format!("{}m {}s", secs / 60, secs % 60) };
            let line = Line::from(vec![
                Span::styled(profile.glyph.clone(), Style::default().fg(profile.border)),
                Span::styled(format!(" {} ({time})", profile.working), text),
            ]);
            let mascot = self.mascot_frame("working", "working");
            boxes::draw(f.buffer_mut(), content, &profile, None, &[line], 20, mascot);
        } else {
            self.box_shown.0.clear();
        }

        // cursor
        let c = self.doc.cursor;
        let (ri, cx) = cursor_xy(&rows[c.line], c.col);
        if let Some(n) = self.offset_of(&rows, (c.line, ri)) {
            if n < self.height && cx <= self.width {
                self.cursor_at = Some(Position::new(self.origin.0 + cx as u16, self.origin.1 + n as u16));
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
        self.doc.keep_notes_whole();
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
        if self.help {
            self.help = false;
            return;
        }
        if self.update.is_some() {
            if k.code == KeyCode::Char('q') && ctrl {
                self.quit = true;
            }
            self.update_key(k);
            return;
        }
        if self.extras.is_some() {
            self.extras_key(k);
            return;
        }
        if self.ask.is_some() {
            self.ask_key(k);
            return;
        }
        if self.find.is_some() {
            self.find_key(k);
            return;
        }
        let sup = m.contains(KeyModifiers::SUPER);
        // a reply shown until the next key goes with it; the key still acts
        if matches!(self.popup, Some((_, None, _))) {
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
                if !self.doc.note() {
                    self.toast("Notes don't go inside notes");
                }
            }
            KeyCode::Enter if ctrl => {
                let place = self.doc.ask_place();
                self.ask = Some(Ask { text: String::new(), cursor: 0, place });
            }
            KeyCode::Char('r') if ctrl => self.show_reply(None),
            KeyCode::Char('f') if cmd => self.open_find(),
            KeyCode::F(3) => self.find_again(!shift),
            KeyCode::Char('?') if ctrl => self.help = true,
            KeyCode::Char('/') if ctrl && shift => self.help = true,
            KeyCode::Left if sup => self.move_to(Pos::new(c.line, 0), shift),
            KeyCode::Right if sup => self.move_to(Pos::new(c.line, self.doc.lines[c.line].len()), shift),
            KeyCode::Up if sup => self.move_to(Pos::new(0, 0), shift),
            KeyCode::Down if sup => {
                let l = self.doc.lines.len() - 1;
                self.move_to(Pos::new(l, self.doc.lines[l].len()), shift);
            }
            KeyCode::Backspace if sup => self.doc.delete_to_line_start(),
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
            // what Ghostty sends on macOS for Option+←/→ (Shift: select)
            KeyCode::Char('b' | 'B') if alt => {
                let select = shift || k.code == KeyCode::Char('B');
                let p = match self.doc.selection() {
                    Some((a, _)) if !select => a,
                    _ => self.doc.word_left(c),
                };
                self.move_to(p, select);
            }
            KeyCode::Char('f' | 'F') if alt => {
                let select = shift || k.code == KeyCode::Char('F');
                let p = match self.doc.selection() {
                    Some((_, b)) if !select => b,
                    _ => self.doc.word_right(c),
                };
                self.move_to(p, select);
            }
            // what Ghostty sends on macOS for Cmd+←/→ and Cmd+Backspace
            KeyCode::Char('a') if ctrl => self.move_to(Pos::new(c.line, 0), shift),
            KeyCode::Char('e') if ctrl => self.move_to(Pos::new(c.line, self.doc.lines[c.line].len()), shift),
            KeyCode::Char('u') if ctrl => self.doc.delete_to_line_start(),
            KeyCode::Char('a') if sup => {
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
        // Shift+wheel scrolls sideways
        let m = match m.kind {
            MouseEventKind::ScrollDown if m.modifiers.contains(KeyModifiers::SHIFT) => {
                MouseEvent { kind: MouseEventKind::ScrollRight, ..m }
            }
            MouseEventKind::ScrollUp if m.modifiers.contains(KeyModifiers::SHIFT) => {
                MouseEvent { kind: MouseEventKind::ScrollLeft, ..m }
            }
            _ => m,
        };
        let step = match m.kind {
            MouseEventKind::ScrollDown => Some((false, 1)),
            MouseEventKind::ScrollUp => Some((false, -1)),
            MouseEventKind::ScrollRight => Some((true, 1)),
            MouseEventKind::ScrollLeft => Some((true, -1)),
            _ => None,
        };
        if let Some((sideways, dir)) = step {
            self.wheel_step(sideways, dir, m.row);
            return;
        }
        if m.kind == MouseEventKind::Moved {
            return;
        }
        let rows = self.rows();
        // a code block's bar: grabbed where it's pressed (its grey line
        // brings the part in view there first), then dragged
        let bar_at = |s: &Self, row: u16| s.hbars.iter().find(|(y, _)| *y == row).map(|&(_, b)| b);
        let x = m.column.saturating_sub(self.origin.0) as usize;
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) if bar_at(self, m.row).is_some() && x < self.width => {
                let b = bar_at(self, m.row).unwrap();
                let total = block_width(&self.ctx(), b);
                let (start, size) = hbar_thumb(self.width, total, self.hscroll.get(&b).copied().unwrap_or(0));
                if x >= start && x < start + size {
                    self.hbar_grab = Some((b, x - start, m.column));
                } else {
                    self.hbar_grab = Some((b, size / 2, m.column));
                    self.set_hscroll(b, hbar_offset(self.width, total, x.saturating_sub(size / 2)));
                }
                return;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.hbar_grab.is_some() => {
                let (b, grab, last) = self.hbar_grab.unwrap();
                if m.column != last {
                    self.hbar_grab = Some((b, grab, m.column));
                    let total = block_width(&self.ctx(), b);
                    self.set_hscroll(b, hbar_offset(self.width, total, x.saturating_sub(grab)));
                }
                return;
            }
            MouseEventKind::Up(MouseButton::Left) if self.hbar_grab.is_some() => {
                self.hbar_grab = None;
                return;
            }
            _ => {}
        }
        match m.kind {
            // the scroll bar: grabbed where it's pressed (its grey line
            // brings the part in view there first), then dragged
            MouseEventKind::Down(MouseButton::Left)
                if self.bar.is_some_and(|b| m.column == b.x && m.row >= b.y && ((m.row - b.y) as usize) < b.h) =>
            {
                let b = self.bar.unwrap();
                let y = (m.row - b.y) as usize;
                if y >= b.start && y < b.start + b.size {
                    // grabbed: the view stays until the pointer moves
                    self.bar_grab = Some((y - b.start, m.row));
                } else {
                    self.bar_grab = Some((b.size / 2, u16::MAX));
                    self.drag_bar(&rows, m.row);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.bar_grab.is_some() => self.drag_bar(&rows, m.row),
            MouseEventKind::Up(MouseButton::Left) if self.bar_grab.is_some() => self.bar_grab = None,
            MouseEventKind::Down(MouseButton::Left) => {
                // a click anywhere cancels the request being typed, and ends
                // finding where it is
                if self.ask.is_some() {
                    self.finish_ask(false);
                    return;
                }
                if let Some(f) = self.find.take() {
                    self.last_search = f.text;
                }
                self.help = false;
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
                        self.doc.keep_notes_whole();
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
                    self.doc.keep_notes_whole();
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
        if self.doc.version != self.synced && self.last_edit.elapsed() >= AUTOSAVE {
            self.save_now();
        }
        if self.popup.as_ref().is_some_and(|(_, until, _)| until.is_some_and(|t| Instant::now() >= t)) {
            self.popup = None;
        }
        // the draft is read again only when its size or time changed: the
        // OS reports changes, and every few seconds it's checked anyway
        if self.disk_changed || self.disk_checked.elapsed() >= DISK_CHECK {
            self.disk_changed = false;
            self.disk_checked = Instant::now();
            let stat = fs::metadata(&self.path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
            if stat != self.disk_stat {
                self.disk_stat = stat;
                self.poll_disk();
            }
            self.poll_reply();
            if self.running {
                self.check_version();
            }
        }
        if self.agent.as_ref().is_some_and(|a| a.kind != self.mascot_kind) && !self.mascot_kind.is_empty() {
            self.load_mascot();
        }
        if self.running {
            self.offer_extras();
        }
        self.poll_extras();
        self.poll_update();
        if let Some(a) = self.agent.as_mut() {
            a.poll();
            let notices: Vec<_> = a.notices.drain(..).collect();
            for n in notices {
                self.notice(&n.text, n.secs);
                if let Some(p) = self.popup.as_mut() {
                    p.2 = "fail";
                }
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

    /// What the screen shows besides the text, to redraw only when it
    /// changes: a redraw moves the cursor, which restarts its blink
    fn shown_state(&self) -> (u64, u64, bool, bool, String, bool) {
        let agent = self.agent.as_ref().map(|a| format!("{}{}", a.kind, a.status)).unwrap_or_default();
        let working = self.agent.as_ref().is_some_and(|a| a.working());
        (self.doc.version, self.synced, self.popup.is_some(), self.toast.is_some(), agent, working)
    }

    /// Something on screen counts time: the working line's seconds, a
    /// notice or reply about to close
    fn timed(&self) -> bool {
        self.popup.is_some()
            || matches!(self.update, Some(Update::Downloading { .. }))
            || self.extras_work.is_some()
            || self.toast.as_ref().is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(5))
            || self.agent.as_ref().is_some_and(|a| a.working())
    }

    /// When the loop next has something to do with no news: autosave, a
    /// notice or reply closing, the working line's next second, the agent's
    /// retry, the disk's check
    fn next_deadline(&self) -> Instant {
        let now = Instant::now();
        let mut d = self.disk_checked + DISK_CHECK;
        let mut at = |t: Instant| d = d.min(t);
        if self.doc.version != self.synced {
            at(self.last_edit + AUTOSAVE);
        }
        if let Some((_, Some(until), _)) = &self.popup {
            at(*until);
        }
        if let Some((_, shown)) = &self.toast {
            let end = *shown + Duration::from_secs(4);
            if end > now {
                at(end);
            }
        }
        if let Some(t) = self.mascot_next {
            at(t);
        }
        if let Some(a) = &self.agent {
            if a.working() {
                let secs = a.work_start.elapsed().as_secs() + 1;
                at(a.work_start + Duration::from_secs(secs));
            }
            if let Some(t) = a.next_deadline() {
                at(t);
            }
        }
        if self.extras_work.is_some() {
            at(now + Duration::from_millis(100));
        }
        if let Some(t) = self.extras.as_ref().and_then(|o| o.closes) {
            at(t);
        }
        if matches!(self.update, Some(Update::Downloading { .. })) {
            at(now + Duration::from_millis(100));
        }
        d
    }

    /// Wakes for news, the file changing on disk (the draft, the agent's
    /// reply), or the next deadline; with nothing due it sleeps
    fn watch_files(&self, tx: Sender<Wake>) -> Option<notify::RecommendedWatcher> {
        use notify::Watcher;
        let dir = self.path.parent()?.to_path_buf();
        let names = [self.path.file_name()?.to_owned(), reply_path(&self.path).file_name()?.to_owned()];
        let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                if ev.paths.iter().any(|p| p.file_name().is_some_and(|n| names.iter().any(|m| m == n))) {
                    let _ = tx.send(Wake::Disk);
                }
            }
        })
        .ok()?;
        w.watch(&dir, notify::RecursiveMode::NonRecursive).ok()?;
        Some(w)
    }

    pub fn run<B: Backend>(&mut self, term: &mut Terminal<NoClear<B>>) -> io::Result<()>
    where
        io::Error: From<B::Error>,
    {
        let (tx, rx) = channel::<Wake>();
        {
            let tx = tx.clone();
            thread::spawn(move || {
                while let Ok(ev) = event::read() {
                    if tx.send(Wake::Input(ev)).is_err() {
                        break;
                    }
                }
            });
        }
        let _watcher = self.watch_files(tx.clone());
        crate::extras::migrate(&crate::extras::data());
        self.load_logo();
        self.load_mascot();
        self.running = true;
        self.check_version();
        self.offer_extras();
        if let Some(a) = &self.agent {
            let tx = Mutex::new(tx.clone());
            a.set_waker(Arc::new(move || {
                let _ = tx.lock().unwrap().send(Wake::Agent);
            }));
        }
        let mut dirty = true;
        let mut drawn = Instant::now() - FRAME;
        while !self.quit {
            // at most one frame per FRAME: a stream of events in between
            // (a touchpad's scroll) is taken in as one
            if dirty && drawn.elapsed() >= FRAME {
                let frame = term.draw(|f| self.draw(f))?.buffer.clone();
                term.backend_mut().repaint_if_cleared(&frame, self.cursor_at)?;
                dirty = false;
                drawn = Instant::now();
            }
            let mut due = self.next_deadline();
            if dirty {
                due = due.min(drawn + FRAME);
            }
            let wait = due.saturating_duration_since(Instant::now());
            let mut wakes: Vec<Wake> = rx.recv_timeout(wait).into_iter().collect();
            wakes.extend(rx.try_iter());
            // a resize comes in a burst while the window is dragged: drawn
            // once it settles
            while wakes.iter().any(|w| matches!(w, Wake::Input(Event::Resize(..)))) {
                match rx.recv_timeout(RESIZE_SETTLE) {
                    Ok(w) => {
                        let more = matches!(w, Wake::Input(Event::Resize(..)));
                        wakes.push(w);
                        wakes.extend(rx.try_iter());
                        if !more {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let before = self.shown_state();
            if wakes.is_empty() {
                // a deadline: the working line's seconds move on
                dirty |= self.timed();
            }
            for w in wakes {
                match w {
                    Wake::Input(ev) => {
                        dirty |= !matches!(&ev, Event::Mouse(m) if m.kind == MouseEventKind::Moved);
                        self.handle(ev);
                    }
                    Wake::Disk => self.disk_changed = true,
                    Wake::Agent => {}
                }
            }
            self.apply_scroll();
            self.tick();
            dirty |= self.shown_state() != before;
        }
        self.save_now();
        Ok(())
    }
}

/// The keybinds popup's rows
fn help_lines(agent: &str) -> Vec<(String, String)> {
    [
        ("Ctrl+Enter", format!("ask {agent} about the selection, or a note on the draft")),
        ("Ctrl+Shift+Enter", format!("a ⟦note⟧ to {agent}, around the selection")),
        ("Cmd+S", format!("save and tell {agent}")),
        ("Ctrl+R", format!("{agent}'s last reply")),
        ("Ctrl+T", "rich / text".to_string()),
        ("Ctrl+F", "find; F3 / Shift+F3 the next and previous".to_string()),
        ("Cmd+Z / Cmd+Shift+Z", format!("undo / redo, {agent}'s edits too")),
        ("Cmd+C / X / V", "copy / cut / paste".to_string()),
        ("Cmd+A", "select all".to_string()),
        ("Option+← →", "a word left / right (Shift: select)".to_string()),
        ("Cmd+← → ↑ ↓", "line start / end, draft start / end".to_string()),
        ("Option / Cmd+Backspace", "delete a word / to the line start".to_string()),
        ("Ctrl+Q", "quit".to_string()),
    ]
    .into_iter()
    .map(|(k, d)| (k.to_string(), d))
    .collect()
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
        assert!(h.frame()[2].contains("line 4"), "three steps, three rows");
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "the cursor stays where it was");
        h.wheel(true, 50);
        assert!(h.frame()[2].contains("line 54"), "fifty steps read at once, applied in one go");
        h.wheel(false, 53);
        assert!(h.frame()[2].contains("line 1 "));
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
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(!h.frame().join("\n").contains("› hi"));
        h.app.handle(key(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::SHIFT));
        assert_eq!(h.app.doc.lines[0], "⟦⟧one", "Ctrl+Shift+Enter: a note");
    }

    #[test]
    fn the_extras_box_shows_how_far_setting_them_up_is() {
        let mut h = Harness::new("draft text", 100, 18);
        h.app.extras = Some(Offer { items: vec![Extra::Mascot, Extra::Icons], ticked: vec![true, true], current: 0, closes: None });
        let work = Arc::new(Mutex::new(Work { done: 3, total: 10, now: "working (140615-claude-code)".into(), current: Some(Extra::Mascot), ..Work::default() }));
        h.app.extras_work = Some(work.clone());
        let screen = h.frame().join("\n");
        assert!(screen.contains("Setting up the extras…"), "{screen}");
        assert!(screen.contains("› Agent's mascot on its box  working (140615-claude-code)"), "{screen}");
        assert!(screen.contains("· The services' own icons    waiting"), "{screen}");
        assert!(screen.contains("  30%"), "{screen}");
        press(&mut h, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(h.app.doc.lines[0], "draft text");
        {
            let mut w = work.lock().unwrap();
            w.results = vec![(Extra::Mascot, Ok("4 states".into())), (Extra::Icons, Err("couldn't download any of them".into()))];
            (w.done, w.finished, w.current) = (10, true, None);
        }
        let screen = h.frame().join("\n");
        assert!(screen.contains("Some extras couldn't be set up."), "{screen}");
        assert!(screen.contains("✓ Agent's mascot on its box  4 states") && screen.contains("✗ The services' own icons    couldn't download"), "{screen}");
        assert!(screen.contains(" 100%"), "{screen}");
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert!(h.app.extras.is_none() && h.app.extras_work.is_none(), "closed");
    }

    #[test]
    fn the_update_offer_asks_shows_the_download_and_goes_with_esc() {
        let mut h = Harness::new("draft text", 90, 16);
        h.app.update = Some(Update::Ask { version: "9.9.9".into(), rebuild: false });
        let screen = h.frame().join("\n");
        assert!(screen.contains(&format!("The editor is {}, the plugin 9.9.9.", crate::update::VERSION)), "{screen}");
        assert!(screen.contains("Update the editor to 9.9.9? The draft reopens in it."), "{screen}");
        press(&mut h, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(h.app.doc.lines[0], "draft text", "keys go to the offer, not the draft");
        let progress = Arc::new(Mutex::new(crate::update::Progress { done: 1_300_000, total: Some(2_600_000) }));
        let (_tx, rx) = channel();
        h.app.update = Some(Update::Downloading { version: "9.9.9".into(), progress, rx });
        let screen = h.frame().join("\n");
        assert!(screen.contains("Downloading the editor 9.9.9…"), "{screen}");
        assert!(screen.contains(&format!("{}{}   50%  1.3 / 2.6 MB", "━".repeat(18), "━".repeat(18))), "{screen}");
        let mut narrow = Harness::new("draft text", 40, 16);
        let (_tx2, rx2) = channel();
        let half = Arc::new(Mutex::new(crate::update::Progress { done: 1_300_000, total: Some(2_600_000) }));
        narrow.app.update = Some(Update::Downloading { version: "9.9.9".into(), progress: half, rx: rx2 });
        let row = narrow.frame().into_iter().find(|r| r.contains("50%")).unwrap();
        assert!(row.contains("━━━━ ") && row.contains("1.3 / 2.6 MB"), "the bar fits a narrow pane: {row}");
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(h.app.update.is_some(), "a download isn't dropped");
        h.app.update = Some(Update::Failed { version: "9.9.9".into(), error: "no release build of version 9.9.9 was found".into() });
        assert!(h.frame().join("\n").contains("Couldn't update the editor to 9.9.9: no release build"));
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(h.app.update.is_none());
        h.app.update = Some(Update::Ask { version: "9.9.9".into(), rebuild: true });
        assert!(h.frame().join("\n").contains("Build it again: cargo build --release in editor/"));
    }

    #[test]
    fn the_extras_checklist_ticks_with_space_and_goes_with_esc() {
        let mut h = Harness::new("draft text", 80, 16);
        h.app.extras = Some(Offer { items: vec![Extra::Mascot, Extra::Icons], ticked: vec![true, true], current: 0, closes: None });
        let screen = h.frame().join("\n");
        assert!(screen.contains("Set up the extras?"), "{screen}");
        assert!(screen.contains("› ● Agent's mascot on its box") && screen.contains("  ● The services' own icons"), "{screen}");
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        press(&mut h, KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(h.frame().join("\n").contains("› ○ The services' own icons"));
        assert_eq!(h.app.doc.lines[0], "draft text", "keys go to the checklist, not the draft");
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(h.app.extras.is_none() && !h.frame().join("\n").contains("Set up the extras?"));
    }

    #[test]
    fn the_header_names_the_destination_target_and_gist() {
        let mut h = Harness::new("x", 70, 6);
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
            app.refresh();
            assert_eq!(!app.an.lines[1].is_hidden(0), raw_stars, "{name}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    fn press(h: &mut Harness, code: KeyCode, modifiers: KeyModifiers) {
        h.app.handle(Event::Key(KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: KeyEventState::NONE }));
        h.frame();
    }

    #[test]
    fn find_steps_through_matches_selects_one_and_esc_goes_back() {
        let mut h = Harness::new("alpha beta\nBeta gamma\nbeta", 60, 10);
        h.app.doc.cursor = Pos::new(0, 2);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("beta");
        assert!(h.frame()[2].contains("Find · 1/3") && !h.frame()[2].contains("Agent"), "{}", h.frame()[2]);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 6), "the first match from where find started");
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(1, 0), "ignoring case");
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(1, 0), Pos::new(1, 4))));
        press(&mut h, KeyCode::F(3), KeyModifiers::NONE);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(2, 0), Pos::new(2, 4))), "F3: the next");
        press(&mut h, KeyCode::Char('f'), KeyModifiers::SUPER);
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(2, 0), Pos::new(2, 4))), "Esc: back as it was");
    }

    #[test]
    fn every_match_is_highlighted_the_current_one_apart() {
        let mut h = Harness::new("top\nbeta one\nmore beta\nbeta", 60, 10);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("beta");
        let buf = h.term.backend().buffer().clone();
        let bgs: Vec<_> = (2..5u16)
            .map(|y| {
                let y = y + 1;
                let row: String = (0..60u16).map(|x| buf[(x, y)].symbol().to_string()).collect();
                let x = row.find("beta").unwrap() as u16;
                buf[(x, y)].bg
            })
            .collect();
        assert!(bgs.iter().all(|c| *c != Color::Reset), "every match has a background: {bgs:?}");
        assert_ne!(bgs[0], bgs[1], "the current one stands apart");
    }

    #[test]
    fn cmd_arrows_go_to_line_and_draft_ends_and_cmd_backspace_deletes_to_line_start() {
        let mut h = Harness::new("one two\nthree", 40, 8);
        h.app.doc.cursor = Pos::new(0, 4);
        press(&mut h, KeyCode::Right, KeyModifiers::SUPER);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 7));
        press(&mut h, KeyCode::Left, KeyModifiers::SUPER | KeyModifiers::SHIFT);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(0, 0), Pos::new(0, 7))));
        press(&mut h, KeyCode::Down, KeyModifiers::SUPER);
        assert_eq!(h.app.doc.cursor, Pos::new(1, 5));
        press(&mut h, KeyCode::Left, KeyModifiers::ALT);
        press(&mut h, KeyCode::Right, KeyModifiers::NONE);
        press(&mut h, KeyCode::Backspace, KeyModifiers::SUPER);
        assert_eq!(h.app.doc.lines[1], "hree");
    }

    #[test]
    fn option_arrows_as_ghostty_sends_them_move_and_select_by_word() {
        let mut h = Harness::new("one two three", 40, 8);
        h.app.doc.cursor = Pos::new(0, 13);
        press(&mut h, KeyCode::Char('b'), KeyModifiers::ALT);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 8), "Option+←");
        press(&mut h, KeyCode::Char('B'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(0, 4), Pos::new(0, 8))), "Shift+Option+←");
        press(&mut h, KeyCode::Char('f'), KeyModifiers::ALT);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 8), "Option+→ on a selection: its end");
        assert_eq!(h.app.doc.selection(), None);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::ALT);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 13), "Option+→: the next word's end");
        assert_eq!(h.app.doc.lines, vec!["one two three"], "no letters typed");
    }

    #[test]
    fn cmd_keys_as_ghostty_sends_them_go_to_line_ends_and_delete_to_its_start() {
        let mut h = Harness::new("one two three", 40, 8);
        h.app.doc.cursor = Pos::new(0, 5);
        press(&mut h, KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "Cmd+← (Ctrl+A)");
        press(&mut h, KeyCode::Char('e'), KeyModifiers::CONTROL);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 13), "Cmd+→ (Ctrl+E)");
        press(&mut h, KeyCode::Char('a'), KeyModifiers::SUPER);
        assert_eq!(h.app.doc.selection(), Some((Pos::new(0, 0), Pos::new(0, 13))), "Cmd+A selects all");
        h.app.doc.anchor = None;
        h.app.doc.cursor = Pos::new(0, 8);
        press(&mut h, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(h.app.doc.lines[0], "three", "Cmd+Backspace (Ctrl+U)");
    }

    #[test]
    fn ctrl_shift_question_shows_the_keybinds_until_a_key() {
        let mut h = Harness::new("x", 90, 24);
        press(&mut h, KeyCode::Char('?'), KeyModifiers::CONTROL | KeyModifiers::SHIFT);
        let screen = h.frame().join("\n");
        assert!(screen.contains("╭ Keybinds ─") && screen.contains("ask Agent about the selection"), "{screen}");
        press(&mut h, KeyCode::Char('a'), KeyModifiers::NONE);
        assert!(!h.frame().join("\n").contains("╭ Keybinds"), "closed");
        assert_eq!(h.app.doc.lines[0], "x", "the closing key does nothing else");
    }

    #[test]
    fn a_line_under_the_header_and_a_scroll_bar_showing_the_part_in_view() {
        let mut h = Harness::new(&numbered(100), 40, 12);
        assert!(h.frame()[1].chars().all(|c| c == '─'), "the line under the header");
        let bar = |h: &mut Harness| -> Vec<bool> {
            h.frame();
            let buf = h.term.backend().buffer().clone();
            (2..11u16).map(|y| {
                assert_eq!(buf[(39, y)].symbol(), "│");
                buf[(39, y)].fg == THUMB
            }).collect()
        };
        let top = bar(&mut h);
        assert!(top[0] && !top[8], "at the start, the bar's top part: {top:?}");
        h.wheel(true, 200);
        let bottom = bar(&mut h);
        assert!(!bottom[0] && bottom[8], "at the end, its bottom part: {bottom:?}");
        let mut short = Harness::new("one line", 40, 12);
        let buf = { short.frame(); short.term.backend().buffer().clone() };
        assert_eq!(buf[(39, 3)].symbol(), " ", "no bar when it all fits");
    }

    #[test]
    fn the_bar_lands_where_dragged_at_every_row() {
        for n in [100, 137, 1000] {
            let mut h = Harness::new(&numbered(n), 40, 40);
            let b = h.app.bar.expect("a bar");
            h.mouse(MouseEventKind::Down(MouseButton::Left), b.x, b.y);
            for y in 0..=(b.h - b.size) as u16 {
                h.mouse(MouseEventKind::Drag(MouseButton::Left), b.x, b.y + y);
                h.frame();
                assert_eq!(h.app.bar.unwrap().start, y as usize, "{n} lines, row {y}");
            }
            h.mouse(MouseEventKind::Up(MouseButton::Left), b.x, b.y);
        }
    }

    #[test]
    fn grabbing_the_part_in_view_leaves_the_view_until_the_pointer_moves() {
        let mut h = Harness::new(&numbered(137), 40, 20);
        h.wheel(true, 7);
        let top = h.app.top;
        let b = h.app.bar.unwrap();
        let on = b.y + (b.start + b.size - 1) as u16;
        h.mouse(MouseEventKind::Down(MouseButton::Left), b.x, on);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), b.x, on);
        h.mouse(MouseEventKind::Up(MouseButton::Left), b.x, on);
        h.frame();
        assert_eq!(h.app.top, top, "pressed and let go in place: the view stays");
    }

    #[test]
    fn the_bar_is_at_the_bottom_once_the_last_line_is_in_view() {
        for n in [50, 100, 137, 1000] {
            let mut h = Harness::new(&numbered(n), 40, 20);
            h.wheel(true, n);
            let b = h.app.bar.unwrap();
            assert_eq!(b.start + b.size, b.h, "{n} lines");
            h.wheel(false, n);
            assert_eq!(h.app.bar.unwrap().start, 0, "{n} lines, back at the top");
        }
    }

    #[test]
    fn the_scroll_bar_drags_the_view_and_leaves_the_cursor() {
        let mut h = Harness::new(&numbered(100), 40, 12);
        let b = h.app.bar.expect("a bar");
        h.mouse(MouseEventKind::Down(MouseButton::Left), b.x, b.y);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), b.x, b.y + 4);
        h.frame();
        assert_eq!(h.app.bar.unwrap().start, 4, "the part in view under the pointer");
        h.mouse(MouseEventKind::Drag(MouseButton::Left), b.x, b.y + 20);
        h.mouse(MouseEventKind::Up(MouseButton::Left), b.x, b.y + 20);
        assert!(h.frame()[10].contains("line 100"), "dragged past the end: the end");
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "the cursor stays");
        h.mouse(MouseEventKind::Down(MouseButton::Left), b.x, b.y);
        h.mouse(MouseEventKind::Up(MouseButton::Left), b.x, b.y);
        assert!(h.frame()[2].contains("line 1 "), "a click on the grey line jumps there");
    }

    #[test]
    fn the_footer_drops_the_count_then_shortens_the_hint_as_the_window_narrows() {
        let foot = |w: u16| {
            let mut h = Harness::new("hello", w, 6);
            h.frame()[5].trim_end().to_string()
        };
        assert_eq!(foot(60), format!("─ 5 chars {}─ Ctrl+Shift+? Show keybinds ─", "─".repeat(20)));
        assert_eq!(foot(40), format!("─{}─ Ctrl+Shift+? Show keybinds ─", "─".repeat(9)), "no room for the count");
        assert_eq!(foot(30), format!("─{}─ Ctrl+Shift+? keybinds ─", "─".repeat(4)), "the short hint");
        assert_eq!(foot(20), format!("─ 5 chars {}", "─".repeat(10)), "no room for a hint: the count alone");
        assert_eq!(foot(12), "─".repeat(12), "nothing fits but the line");
    }

    #[test]
    fn a_code_block_scrolls_sideways_instead_of_wrapping() {
        let long = format!("let x = \"{}\"; // end", "a".repeat(60));
        let text = format!("top\n```rust\n{long}\nshort\n```\nafter");
        let mut h = Harness::new(&text, 40, 12);
        let screen = h.frame();
        assert!(screen[4].contains("let x") && screen[5].contains("short"), "one row per code line: {screen:#?}");
        let bar = h.app.hbars.first().copied().expect("the closing fence is a bar");
        assert_eq!(bar.0, 6);
        // a sideways swipe over the block
        for _ in 0..4 {
            h.mouse(MouseEventKind::ScrollRight, 5, 4);
        }
        assert_eq!(h.app.hscroll.get(&1), Some(&4), "moving from the third step on, two cells a step");
        assert!(h.frame()[4].contains("= \"aaa"), "{}", h.frame()[4]);
        // the cursor going to the line's end brings it into view
        h.app.doc.cursor = Pos::new(2, 0);
        press(&mut h, KeyCode::End, KeyModifiers::NONE);
        assert!(h.frame()[4].trim_end().ends_with("// end"), "{}", h.frame()[4]);
        // dragging the bar back to its start
        let b = h.app.hbars[0];
        let total = block_width(&h.app.ctx(), 1);
        let (start, _) = hbar_thumb(h.app.width, total, h.app.hscroll[&1]);
        let x0 = h.app.origin.0 + start as u16;
        h.mouse(MouseEventKind::Down(MouseButton::Left), x0, b.0);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), h.app.origin.0, b.0);
        h.mouse(MouseEventKind::Up(MouseButton::Left), h.app.origin.0, b.0);
        assert_eq!(h.app.hscroll.get(&1), Some(&0));
        assert_eq!(h.app.doc.cursor.line, 2, "the bar takes the click, not the text");
    }

    #[test]
    fn a_scroll_gesture_keeps_its_direction_until_the_wheel_rests() {
        let long = format!("x = \"{}\"", "a".repeat(80));
        let text = format!("```py\n{long}\n```\n{}", numbered(80));
        let mut h = Harness::new(&text, 40, 12);
        let top = h.app.top;
        // a sideways swipe over the block, a little diagonal
        for k in 0..9 {
            let kind = if k % 3 == 2 { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollRight };
            h.mouse(kind, 5, 3);
        }
        h.app.apply_scroll();
        assert!(h.app.hscroll.get(&0).is_some_and(|o| *o > 0), "the block scrolled");
        assert_eq!(h.app.top, top, "the draft didn't");
        let off = h.app.hscroll[&0];
        // after a rest, a scroll of the draft with the pointer on the block,
        // starting with stray sideways steps
        h.app.gesture = None;
        for kind in [MouseEventKind::ScrollRight, MouseEventKind::ScrollRight, MouseEventKind::ScrollDown] {
            h.mouse(kind, 5, 3);
        }
        for k in 0..9 {
            let kind = if k % 3 == 2 { MouseEventKind::ScrollRight } else { MouseEventKind::ScrollDown };
            h.mouse(kind, 5, 3);
        }
        h.app.apply_scroll();
        h.frame();
        assert_ne!(h.app.top, top, "the draft scrolled");
        assert_eq!(h.app.hscroll[&0], off, "the block didn't move");
    }

    /// Recorded touchpad gestures, each labelled with what was meant
    fn recorded() -> Vec<(bool, Vec<bool>)> {
        include_str!("../tests/gestures.jsonl")
            .lines()
            .map(|l| {
                let g: serde_json::Value = serde_json::from_str(l).unwrap();
                let steps = g["steps"].as_array().unwrap().iter().map(|s| matches!(s["d"].as_str(), Some("L" | "R"))).collect();
                (g["label"] == "h", steps)
            })
            .collect()
    }

    /// The steps a gesture moves, each sideways or not
    fn replay(steps: &[bool]) -> Vec<Option<bool>> {
        let mut g = Gesture::new(Instant::now());
        steps.iter().map(|&s| g.step(s, 1).map(|(side, _)| side)).collect()
    }

    #[test]
    fn a_gesture_moves_one_step_at_a_time_never_a_held_bunch() {
        for (_, steps) in recorded() {
            let mut g = Gesture::new(Instant::now());
            for s in steps {
                if let Some((_, n)) = g.step(s, 1) {
                    assert_eq!(n, 1);
                }
            }
        }
    }

    #[test]
    fn recorded_gestures_move_only_the_way_they_were_meant() {
        for (i, (meant, steps)) in recorded().iter().enumerate() {
            let moved = replay(steps);
            assert!(moved.iter().flatten().all(|s| s == meant), "gesture {i} moved the other way: {moved:?}");
            assert!(moved.iter().any(|s| s.is_some()), "gesture {i} moved nothing");
        }
    }

    #[test]
    fn a_gesture_right_after_another_switches_its_way_within_a_few_steps() {
        let all = recorded();
        for (a, (meant_a, first)) in all.iter().enumerate() {
            for (b, (meant_b, second)) in all.iter().enumerate() {
                if meant_a == meant_b {
                    continue;
                }
                let moved = replay(&[first.clone(), second.clone()].concat());
                let k = moved[first.len()..].iter().position(|s| *s == Some(*meant_b));
                assert!(k.is_some_and(|k| k <= 4), "gesture {b} straight after {a} stuck: {k:?}");
            }
        }
    }

    #[test]
    fn shift_arrows_and_drags_take_notes_whole() {
        let mut h = Harness::new("ab ⟦xy⟧ cd", 40, 6);
        h.app.doc.cursor = Pos::new(0, 2);
        for _ in 0..2 {
            press(&mut h, KeyCode::Right, KeyModifiers::SHIFT);
        }
        let after = "ab ⟦xy⟧".len();
        assert_eq!(h.app.doc.selection(), Some((Pos::new(0, 2), Pos::new(0, after))), "Shift+→ into the note: the whole note");
        h.app.doc.anchor = None;
        h.app.doc.cursor = Pos::new(0, "ab ⟦x".len());
        press(&mut h, KeyCode::Right, KeyModifiers::SHIFT | KeyModifiers::ALT);
        press(&mut h, KeyCode::Right, KeyModifiers::SHIFT);
        let (_, end) = h.app.doc.selection().unwrap();
        assert_eq!(end, Pos::new(0, "ab ⟦xy".len()), "from inside, it stops at the ⟧");
    }

    #[test]
    fn a_note_has_the_agents_marker_before_it() {
        let mut h = Harness::new("x\nsay ⟦shorter⟧ here", 40, 6);
        assert!(h.frame()[3].contains("say • ⟦shorter⟧"), "{}", h.frame()[3]);
        assert!(h.app.an.lines[1].note_opens == vec![4]);
    }

    #[test]
    fn the_cursor_line_shows_raw_and_others_rendered() {
        let mut h = Harness::new("**bold** one\n**bold** two", 40, 6);
        let screen = h.frame();
        assert!(screen[2].contains("**bold** one"), "the cursor's line as typed");
        assert!(screen[3].contains("bold two") && !screen[3].contains("**"), "the next line rendered");
    }
}
