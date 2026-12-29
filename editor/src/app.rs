// The editor: the draft's rows on screen, the keys and the mouse, and the
// file kept in step with the disk.
use crate::agent::{reply_lines, reply_path, Agent, Sent};
use crate::boxes::{self, Place};
use crate::changes::{self, changes};
use crate::extras::Extra;
use crate::mascot::Mascot;
use crate::term::NoClear;
use crate::doc::{Doc, Pos};
use crate::edit::{Edit, Field, Motion, Selecting};
use crate::highlight::Highlighter;
use crate::layout::{Atom, block_width, cursor_xy, hbar_offset, hbar_thumb, hit, line_rows, table_rows, Ctx, Row, DIM, NOTE_COLORS};
use crate::md::{analyze, analyze_as, heading_anchors, Analysis, Dialect, Flags, Kind};
use crate::meta::{self, Meta};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::Backend;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::{Frame, Terminal};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const AUTOSAVE: Duration = Duration::from_millis(300);
const DISK_CHECK: Duration = Duration::from_secs(3);
/// How long the draft's size and time on disk hold still before it's read
const DISK_SETTLE: Duration = Duration::from_millis(30);
/// How long after a failed save the next try waits
const SAVE_RETRY: Duration = Duration::from_secs(5);
const RESIZE_SETTLE: Duration = Duration::from_millis(30);
const FRAME: Duration = Duration::from_millis(16);
const GESTURE_REST: Duration = Duration::from_millis(150);

/// What wakes the editor's loop
enum Wake {
    Input(Event),
    Disk,
    Agent,
    /// Background work moved on: the extras setting up, the editor's
    /// update downloading
    Work,
}

/// The header's underline and the scroll bar's line; the bar's part in view
const LINE: Color = Color::Rgb(0x4a, 0x4f, 0x5a);
const THUMB: Color = Color::Rgb(0xe0, 0xe2, 0xea);

pub const SELECTION: Color = Color::Rgb(0x3b, 0x4b, 0x6b);
const SCROLL_STEP: usize = 1;
/// How often a drag past the view's top or bottom scrolls it
const DRAG_SCROLL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Closed {
    Killed,
    Kept,
}

/// The pointer while the button is down in the draft
struct Drag {
    /// The pointer's last cell
    at: (u16, u16),
    /// When the view next scrolls toward a pointer past its edge
    scroll_at: Instant,
}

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
    select: Selecting,
    drag: Option<Drag>,
    /// Ctrl+Q's box asks to kill or hide the draft
    quitting: bool,
    /// How the draft was closed, for the agent to hear: killed (its files
    /// deleted) or kept
    closed: Option<Closed>,
    /// The text as last read from or written to disk
    base: String,
    synced: u64,
    last_edit: Instant,
    /// The draft's size and time on disk when last looked at, and when
    disk_stat: Option<DiskStat>,
    disk_checked: Instant,
    disk_changed: bool,
    /// A new size and time on disk, and since when, waiting to hold still
    disk_settle: Option<(Option<DiskStat>, Instant)>,
    /// After a failed save: when to try again, and why it failed
    save_retry: Option<Instant>,
    save_error: Option<String>,
    toast: Option<(String, Instant)>,
    /// The links a Ctrl+click opened, for the tests to read
    #[cfg(test)]
    opened: Vec<String>,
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
    /// The draft as the agent last saw it: as opened or as the last message
    /// it replied to told it, with its own edits since applied. Its messages
    /// carry the changes since.
    agent_seen: String,
    /// The messages the agent hasn't replied to yet, oldest first
    told: VecDeque<Told>,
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
    /// The plugin's skill folder once looked for, and its manifest's time
    /// when last read
    skill: Option<Option<PathBuf>>,
    manifest_mtime: Option<SystemTime>,
    /// The editor to reopen the draft in, once the loop ends
    pub relaunch: Option<PathBuf>,
    /// The loop runs: the update and extras offers come up only then, never
    /// in tests
    running: bool,
    /// The data folder (paths.rs)
    data: PathBuf,
    /// The terminal's default text and background colours, which a box's
    /// backdrop fades toward
    pub colors: ((u8, u8, u8), (u8, u8, u8)),
    /// Wakes the loop from a background thread, once the loop runs
    waker: Option<crate::agent::Waker>,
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
    field: Field,
    origin: (Pos, Option<Pos>, (usize, usize)),
    current: Option<(Pos, Pos)>,
    count: (usize, usize),
}

/// A message to the agent not yet replied to: the draft as it told it,
/// with the agent's own edits since applied; the id the agent's queue gave
/// it, and when it reached the agent
struct Told {
    text: String,
    id: Option<u64>,
    delivered: Option<SystemTime>,
}

struct Ask {
    field: Field,
    /// The selection's place and quote, for an ask about it; none for a
    /// note on the whole draft
    place: Option<(String, String)>,
}

fn mtime(p: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// A file's time and size on disk
type DiskStat = (SystemTime, u64);

fn disk_stat(p: &Path) -> Option<DiskStat> {
    fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
}

/// Writes the draft whole or not at all, so a reader never sees half of it:
/// to a file beside it, then renamed over it; in place in a folder the
/// editor can't add files to. A read-only draft stays unwritten. Gives the
/// written file's time and size on disk.
fn write_draft(path: &Path, text: &str) -> io::Result<Option<DiskStat>> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let perms = match fs::metadata(&target) {
        Ok(m) if m.permissions().readonly() => return Err(io::ErrorKind::PermissionDenied.into()),
        Ok(m) => Some(m.permissions()),
        Err(_) => None,
    };
    let name = target.file_name().and_then(|s| s.to_str()).unwrap_or("draft.md");
    let tmp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    if let Err(e) = fs::write(&tmp, text) {
        let _ = fs::remove_file(&tmp);
        if e.kind() != io::ErrorKind::PermissionDenied {
            return Err(e);
        }
        fs::write(&target, text)?;
        return Ok(disk_stat(&target));
    }
    let written = (|| {
        if let Some(p) = perms {
            fs::set_permissions(&tmp, p)?;
        }
        // a rename keeps the file's time, so this is the draft's once renamed
        let stat = disk_stat(&tmp);
        fs::rename(&tmp, &target)?;
        Ok(stat)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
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
        let mut doc = Doc::new(text);
        // the text starts after the front matter and the blank lines after it
        if let Some(m) = Meta::parse(&doc.lines) {
            let blank = doc.lines[m.end..].iter().take_while(|l| l.trim().is_empty()).count();
            doc.cursor = doc.clamp(Pos::new(m.end + blank, 0));
        }
        let an = analyze(&doc.lines);
        let on_disk = disk_stat(&path);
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
            select: Selecting::default(),
            drag: None,
            quitting: false,
            closed: None,
            base: text.replace("\r\n", "\n"),
            synced: 0,
            last_edit: Instant::now(),
            disk_stat: on_disk,
            disk_checked: Instant::now(),
            disk_changed: false,
            disk_settle: None,
            save_retry: None,
            save_error: None,
            toast: None,
            #[cfg(test)]
            opened: Vec::new(),
            quit: false,
            layout: RefCell::new(None),
            pending_scroll: 0,
            highlighter: Highlighter::default(),
            agent: None,
            popup: None,
            ask: None,
            reply_mtime: None,
            agent_seen: text.replace("\r\n", "\n"),
            told: VecDeque::new(),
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
            skill: None,
            manifest_mtime: None,
            relaunch: None,
            running: false,
            data: crate::paths::data_dir(),
            colors: boxes::DEFAULT_COLORS,
            waker: None,
        }
    }

    /// The destination's logo sent to the terminal as a 2-cell image: the
    /// service's own icon in the data folder's icons/ (extras.rs), else
    /// the plugin's generic one
    fn load_logo(&mut self) {
        let (_, d) = self.dest();
        let (Some(icon), Some(id)) = (d["icon"].as_str(), d["image_id"].as_u64()) else {
            return;
        };
        let icon = icon.to_string();
        let own = fs::read(self.data.join("icons").join(&icon)).ok();
        if let Some(png) = own.or_else(|| crate::assets::logo(&icon).map(<[u8]>::to_vec)) {
            if crate::mascot::send_image(&mut io::stdout(), &png, id as u32, 2, 1).is_ok() {
                self.logo = Some(id as u32);
            }
        }
    }

    /// The draft's destination, as its front matter names it (plain
    /// Markdown without one), and what destinations.json says of it
    fn dest(&self) -> (String, &serde_json::Value) {
        let key = Meta::parse(&self.doc.lines).and_then(|m| m.destination().map(str::to_string)).unwrap_or_else(|| "markdown".into());
        let d = self.dests.get(&key).unwrap_or(&serde_json::Value::Null);
        (key, d)
    }

    /// The destination's logo's image id, while it's the one sent
    fn logo_shown(&self) -> Option<u32> {
        let id = self.dest().1["image_id"].as_u64().map(|v| v as u32);
        self.logo.filter(|l| Some(*l) == id)
    }

    /// The destination's colour (destinations.json)
    fn dest_color(&self) -> Color {
        self.dest()
            .1
            .get("color")
            .and_then(|v| v.as_str())
            .and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok())
            .map(|v| Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
            .unwrap_or(Color::Rgb(0xe5, 0xc0, 0x7b))
    }

    /// The header: the destination's label in its colour, then the front
    /// matter's fields the destination names for it ("SLACK · #general ·
    /// release notes"), or else the file's name
    fn header(&self) -> (Vec<Span<'static>>, String) {
        let (dest, d) = self.dest();
        let label = d.get("label").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| dest.to_uppercase());
        let meta = Meta::parse(&self.doc.lines).unwrap_or_default();
        let mut parts: Vec<String> = d["header"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| meta.get(k.as_str()?).map(str::to_string))
            .collect();
        if parts.is_empty() {
            parts.push(self.name());
        }
        let color = self.dest_color();
        let dim = Style::default().fg(DIM);
        let text = Style::default().fg(Color::Rgb(0xe0, 0xe2, 0xea));
        let mut spans = match self.logo_shown() {
            Some(id) => vec![
                Span::styled(crate::mascot::cells(2, 0), Style::default().fg(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8))),
                Span::styled(format!(" {label}"), Style::default().fg(color).add_modifier(Modifier::BOLD)),
            ],
            None => vec![Span::styled(format!("✎ {label}"), Style::default().fg(color).add_modifier(Modifier::BOLD))],
        };
        for part in parts {
            spans.push(Span::styled(" · ", dim));
            spans.push(Span::styled(part, text));
        }
        let markdown = d.get("markdown").and_then(|v| v.as_bool()).unwrap_or(true);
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

    /// For a message about to go to the agent: the draft's changes since the
    /// agent last saw it, written to .<name>.diff, their lines and the diff
    /// file's name. What it has seen moves on only once it replies, so until
    /// then each diff takes in the ones before it. The message is recorded
    /// as told; `send` gives it its id.
    fn new_changes(&mut self) -> Option<(String, String)> {
        let now = self.doc.text();
        self.told.push_back(Told { text: now.clone(), id: None, delivered: None });
        let file = self.path.file_name().and_then(|s| s.to_str()).unwrap_or("draft.md").to_string();
        let c = changes(&file, &self.agent_seen, &now)?;
        let diff_path = self.path.with_file_name(format!(".{}.diff", self.name()));
        if fs::write(&diff_path, &c.diff).is_err() {
            return None;
        }
        let diff_name = diff_path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        Some((c.lines, diff_name))
    }

    /// Whether a message goes out to an agent
    fn linked(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| a.linked())
    }

    /// Cmd+S: the draft saved, and the agent told what changed
    fn saved_message(&mut self) -> String {
        self.save_now();
        let name = self.name();
        let changed = if self.linked() { self.new_changes() } else { None };
        match changed {
            Some((lines, diff)) => format!("[draft] saved \"{name}\": lines {lines} changed (diff in {diff})"),
            None => format!("[draft] saved \"{name}\": no changes since your last look"),
        }
    }

    fn send(&mut self, msg: String) {
        let id = match self.agent.as_mut() {
            Some(a) => a.send(msg),
            None => {
                self.notice("Not linked to an agent pane", 4);
                None
            }
        };
        // the message new_changes recorded last is this one
        match id {
            Some(id) => {
                if let Some(t) = self.told.back_mut().filter(|t| t.id.is_none()) {
                    t.id = Some(id);
                }
            }
            None => self.told.retain(|t| t.id.is_some()),
        }
    }

    /// Takes in what became of the messages sent: one dropped was never
    /// told, one delivered waits for the reply that comes after it
    fn take_sent(&mut self) {
        let Some(a) = self.agent.as_mut() else { return };
        for s in a.sent.drain(..) {
            match s {
                Sent::Delivered(id, at) => {
                    if let Some(t) = self.told.iter_mut().find(|t| t.id == Some(id)) {
                        t.delivered = Some(at);
                    }
                }
                Sent::Dropped(id) => self.told.retain(|t| t.id != Some(id)),
            }
        }
    }

    /// Keys while the request input is open
    fn ask_key(&mut self, k: KeyEvent) {
        let Some(ask) = self.ask.as_mut() else { return };
        match k.code {
            KeyCode::Enter => self.finish_ask(true),
            KeyCode::Esc => self.finish_ask(false),
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => self.finish_ask(false),
            _ => {
                ask.field.key(&k);
            }
        }
    }

    /// The mascot frame for the box shown (key names it: a new box starts
    /// the animation over), noting when the next frame is due; played once,
    /// it then holds its last frame
    fn mascot_frame(&mut self, key: &str, state: &str, once: bool) -> Option<Span<'static>> {
        if self.box_shown.0 != key {
            self.box_shown = (key.to_string(), Instant::now());
        }
        let (span, next) = self.mascot.as_ref()?.frame(state, self.box_shown.1.elapsed(), once)?;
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
        self.mascot = a.profile.mascot_image_id.and_then(|id| Mascot::load(&self.data, &a.kind, id, &mut io::stdout()));
        self.update_note_marker();
    }

    /// Offers to bring the editor up to the plugin's version when it's
    /// another, once per version
    fn check_version(&mut self) {
        if self.update.is_some() {
            return;
        }
        let skill = self.skill.get_or_insert_with(crate::update::skill_dir).clone();
        if let Some(skill) = skill {
            self.check_version_in(&skill);
        }
    }

    /// The plugin's version, read again only when its manifest's time
    /// changes: this runs every few seconds
    fn check_version_in(&mut self, skill: &std::path::Path) {
        let stamp = mtime(&crate::update::manifest(skill));
        if stamp == self.manifest_mtime {
            return;
        }
        self.manifest_mtime = stamp;
        let Some(version) = crate::update::wanted(skill) else { return };
        if self.update_for.as_deref() == Some(version.as_str()) {
            return;
        }
        self.update_for = Some(version.clone());
        self.extras = None;
        self.update = Some(Update::Ask { rebuild: crate::update::local_build(skill).is_some(), version });
    }

    fn update_key(&mut self, k: KeyEvent) {
        match (&self.update, k.code) {
            (Some(Update::Downloading { .. }), _) => {}
            (Some(Update::Ask { rebuild: true, .. }), KeyCode::Esc | KeyCode::Enter) => self.update = None,
            (Some(Update::Ask { version, .. } | Update::Failed { version, .. }), KeyCode::Enter) => {
                let version = version.clone();
                // another draft may have installed it already
                let have = crate::update::installed(&self.data, &version);
                if have.is_file() {
                    self.reopen_in(have);
                    return;
                }
                let Some(skill) = crate::update::skill_dir() else {
                    self.update = Some(Update::Failed { version, error: "can't find the skill's install.sh".into() });
                    return;
                };
                let progress = Arc::new(Mutex::new(crate::update::Progress::default()));
                let (tx, rx) = channel();
                let (p, waker) = (progress.clone(), self.waker.clone());
                std::thread::spawn(move || {
                    let wake = || {
                        if let Some(w) = &waker {
                            w();
                        }
                    };
                    let _ = tx.send(crate::update::download(crate::update::install_command(&skill), p, &wake));
                    wake();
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
            Ok(editor) => self.reopen_in(editor),
            Err(error) => self.update = Some(Update::Failed { version, error }),
        }
    }

    /// Ends the loop, for the draft to reopen in this editor
    fn reopen_in(&mut self, editor: PathBuf) {
        self.update = None;
        self.relaunch = Some(editor);
        self.quit = true;
    }

    /// Ends the editor, the draft killed or kept
    fn close(&mut self, how: Closed) {
        self.quitting = false;
        self.closed = Some(how);
        self.quit = true;
    }

    /// What the agent hears when the user closes the draft: nothing for it
    /// to answer
    fn closed_message(&self, how: Closed) -> String {
        let name = self.name();
        match how {
            Closed::Killed => format!("[draft] killed \"{name}\": the user closed its editor and deleted the draft and the files beside it; no reply needed"),
            Closed::Kept => format!("[draft] closed \"{name}\": the user closed its editor and kept the draft; no reply needed"),
        }
    }

    /// The draft's end once the loop stops: killed, its files deleted;
    /// otherwise saved. The agent is told how it was closed, if it can take
    /// a prompt now: the editor doesn't stay to retry.
    fn finish(&mut self) {
        if self.closed == Some(Closed::Killed) {
            let _ = fs::remove_file(&self.path);
            let _ = fs::remove_file(reply_path(&self.path));
            let _ = fs::remove_file(self.path.with_file_name(format!(".{}.diff", self.name())));
        } else {
            self.save_now();
        }
        let Some(how) = self.closed else { return };
        let msg = self.closed_message(how);
        if let Some(a) = self.agent.as_ref().filter(|a| a.linked()) {
            a.send_now(&msg);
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
        let data = self.data.clone();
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
        let data = self.data.clone();
        let waker = self.waker.clone();
        let wake = move || {
            if let Some(w) = &waker {
                w();
            }
        };
        std::thread::spawn(move || {
            for e in wanted {
                work.lock().unwrap().current = Some(e);
                wake();
                let w = work.clone();
                let r = crate::extras::set_up(&data, e, &kind, &crate::extras::download, &mut |now| {
                    {
                        let mut w = w.lock().unwrap();
                        w.done = (w.done + 1).min(w.total);
                        w.now = now;
                    }
                    wake();
                });
                let mut w = work.lock().unwrap();
                w.results.push((e, r));
                w.current = None;
            }
            {
                let mut w = work.lock().unwrap();
                w.done = w.total;
                w.finished = true;
            }
            wake();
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
        match self.mascot.as_ref().and_then(|m| m.frame("idle", Duration::ZERO, false).map(|f| (f, m.cols))) {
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
        let request = ask.field.text().trim().to_string();
        if !send || request.is_empty() {
            return;
        }
        self.save_now();
        let changed = if self.linked() { self.new_changes() } else { None };
        let msg = request_message(&self.name(), ask.place, changed, &request);
        self.popup = None;
        self.send(msg);
    }

    /// How the draft's destination writes: Slack's mrkdwn, plain text for an
    /// email, a commit message or a text draft, Markdown otherwise
    fn dialect(&self) -> Dialect {
        let (dest, d) = self.dest();
        match dest.as_str() {
            "slack" => Dialect::Mrkdwn,
            "commit" => Dialect::Commit,
            _ => match d.get("markdown").and_then(|v| v.as_bool()) {
                Some(false) => Dialect::Plain,
                _ => Dialect::Markdown,
            },
        }
    }

    // ── find ──────────────────────────────────────────────────────────────

    fn open_find(&mut self) {
        let origin = (self.doc.cursor, self.doc.anchor, self.top);
        let field = Field::new(&self.last_search, true);
        self.find = Some(Find { field, origin, current: None, count: (0, 0) });
        self.update_find(None);
    }

    /// The match to show: the first from where find started, or the next or
    /// previous one from the current, wrapping around the draft
    fn update_find(&mut self, step: Option<bool>) {
        let Some(f) = self.find.as_mut() else { return };
        let matches = self.doc.find_all(f.field.text());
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
            KeyCode::Esc => self.cancel_find(),
            KeyCode::Char('c') if ctrl => self.cancel_find(),
            KeyCode::Enter if shift => self.update_find(Some(false)),
            KeyCode::Enter => {
                let f = self.find.take().unwrap();
                self.last_search = f.field.text().to_string();
                if let Some(m) = f.current {
                    self.select_match(m);
                }
            }
            KeyCode::Down | KeyCode::F(3) if !shift => self.update_find(Some(true)),
            KeyCode::Up | KeyCode::F(3) => self.update_find(Some(false)),
            _ => {
                let before = f.field.doc.version;
                f.field.key(&k);
                if f.field.doc.version != before {
                    self.update_find(None);
                }
            }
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
        if let Some(&m) = m {
            self.select_match(m);
            self.follow = true;
        }
    }

    /// Esc or Ctrl+C in the find box: it closes, and the cursor, the
    /// selection and the view go back to where they were when it opened,
    /// within the draft as it is now
    fn cancel_find(&mut self) {
        let Some(f) = self.find.take() else { return };
        let (cursor, anchor, top) = f.origin;
        self.find_shown = None;
        self.doc.cursor = self.doc.clamp(cursor);
        self.doc.anchor = anchor.map(|a| self.doc.clamp(a));
        self.top = top;
    }

    /// A match selected, its matches left highlighted; a selection takes a
    /// ⟦note⟧ whole or not at all
    fn select_match(&mut self, (a, b): (Pos, Pos)) {
        self.doc.anchor = Some(self.doc.clamp(a));
        self.doc.cursor = self.doc.clamp(b);
        self.doc.keep_notes_whole();
        self.find_shown = Some(self.doc.version);
    }

    /// The matches to highlight, and the current one
    fn find_marks(&self) -> (Vec<(Pos, Pos)>, Option<(Pos, Pos)>) {
        if let Some(f) = &self.find {
            return (self.doc.find_all(f.field.text()), f.current);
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
            self.check_meta();
            // a sideways scroll is kept by its block's first line: one no
            // longer starting a block is dropped
            let an = &self.an;
            let kept = self.hscroll.len();
            self.hscroll.retain(|&b, _| an.lines.get(b).is_some_and(|i| i.block == Some(b)));
            if self.hscroll.len() != kept {
                self.hscroll_version += 1;
            }
            self.an_version = self.doc.version;
            if self.running && self.logo_shown().is_none() {
                self.load_logo();
            }
        }
    }

    /// The front matter against its destination: the fields it still needs,
    /// and values it doesn't allow marked
    fn check_meta(&mut self) {
        let Some(m) = Meta::parse(&self.doc.lines) else { return };
        let (_, d) = self.dest();
        let mut missing = if m.destination().is_none() { vec!["destination".to_string()] } else { Vec::new() };
        missing.extend(m.missing(d));
        let invalid = m.invalid(d);
        self.an.missing = missing;
        for l in invalid {
            if let Kind::MetaField { value, .. } = self.an.lines[l].kind {
                self.an.lines[l].styles.push((value..self.doc.lines[l].len(), Flags { over: true, ..Flags::default() }));
            }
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

    /// Every line's rows as they show now, the draft analysed first if it
    /// changed since
    fn rows(&mut self) -> Rc<Vec<Vec<Row>>> {
        self.refresh();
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
            if *k == key {
                return rows.clone();
            }
        }
        let rows = Rc::new(self.lay_out());
        *self.layout.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// Each block's sideways scroll within its widest line, which the text
    /// or the width may have narrowed since it was set
    fn clamped_hscroll(&self) -> HashMap<usize, usize> {
        let ctx = self.ctx();
        self.hscroll.iter().map(|(&b, &off)| (b, off.min(block_width(&ctx, b).saturating_sub(self.width)))).collect()
    }

    fn lay_out(&self) -> Vec<Vec<Row>> {
        let hscroll = self.clamped_hscroll();
        let ctx = Ctx { hscroll: &hscroll, ..self.ctx() };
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

    /// The view's first row kept within the draft's rows: the draft may have
    /// got shorter since the last frame
    fn clamp_top(&mut self, rows: &[Vec<Row>]) {
        let (l, o) = self.top;
        let l = l.min(rows.len() - 1);
        self.top = (l, o.min(rows[l].len() - 1));
    }

    fn scroll(&mut self, rows: &[Vec<Row>], down: bool, n: usize) {
        self.clamp_top(rows);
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
        self.refresh();
        let total = block_width(&self.ctx(), block);
        let off = off.min(total.saturating_sub(self.width));
        if self.hscroll.get(&block).copied().unwrap_or(0) != off {
            self.hscroll.insert(block, off);
            self.hscroll_version += 1;
        }
    }

    /// The cursor's code block scrolled so the cursor is in view
    fn hscroll_to_cursor(&mut self) {
        self.refresh();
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
            self.refresh();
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

    /// The box taking the keys, if one is open: its title and lines, for
    /// content this wide. The first open of: closing the draft, the
    /// editor's update, the extras, the keybinds.
    fn dialog(&self, look: &boxes::Look, agent: &str, width: usize) -> Option<(&'static str, Vec<Line<'static>>)> {
        let (white, dim, key) = (look.text(), look.dim(), look.key());
        let say = |s: String, style: Style| Line::from(Span::styled(s, style));
        // a progress bar and its label on one row, however narrow the pane
        let inner = width.saturating_sub(6).min(72);
        let bar = |filled: usize, width: usize, label: String| {
            Line::from(vec![
                Span::styled("━".repeat(filled), key),
                Span::styled("━".repeat(width - filled), Style::default().fg(LINE)),
                Span::styled(label, dim),
            ])
        };
        if self.quitting {
            let choice = |k: &str, what: &str, how: &str| {
                Line::from(vec![Span::styled(format!("{k}  "), key), Span::styled(format!("{what} "), white), Span::styled(how.to_string(), dim)])
            };
            let lines = vec![
                choice("Q", "Kill", "delete the draft and its files"),
                choice("H", "Hide", "close the editor, keep the draft"),
                Line::default(),
                look.hints(&[("Esc", "cancel")]),
            ];
            return Some(("Close", lines));
        }
        if let Some(u) = &self.update {
            let have = crate::update::VERSION;
            let lines = match u {
                Update::Ask { version, rebuild: true } => vec![
                    say(format!("The editor is {have}, the plugin {version}."), white),
                    say("Build it again: cargo build --release in editor/, then reopen the draft.".into(), dim),
                    Line::default(),
                    look.hints(&[("Esc", "close")]),
                ],
                Update::Ask { version, rebuild: false } => vec![
                    say(format!("The editor is {have}, the plugin {version}."), white),
                    say(format!("Update the editor to {version}? The draft reopens in it."), dim),
                    Line::default(),
                    look.hints(&[("Enter", "update"), ("Esc", "not now")]),
                ],
                Update::Downloading { version, progress, .. } => {
                    let p = *progress.lock().unwrap();
                    let w = inner.saturating_sub(2 + crate::update::bar(p, 0).1.chars().count()).clamp(4, 36);
                    let (filled, label) = crate::update::bar(p, w);
                    vec![say(format!("Downloading the editor {version}…"), white), Line::default(), bar(filled, w, format!("  {label}"))]
                }
                Update::Failed { version, error } => vec![
                    say(format!("Couldn't update the editor to {version}: {error}"), white),
                    Line::default(),
                    look.hints(&[("Enter", "try again"), ("Esc", "close")]),
                ],
            };
            return Some(("Update", lines));
        }
        if let Some(o) = &self.extras {
            let (green, red) = (Style::default().fg(Color::Rgb(0x7f, 0xc9, 0x7f)), Style::default().fg(Color::Rgb(0xe0, 0x6c, 0x75)));
            let w = o.items.iter().map(|e| e.label(agent).chars().count()).max().unwrap_or(0);
            let mut lines = Vec::new();
            match self.extras_work.as_ref().map(|w| w.lock().unwrap()) {
                None => {
                    lines.push(say("Set up the extras?".into(), white));
                    lines.push(say("Downloaded onto this machine. You won't be asked again.".into(), dim));
                    lines.push(Line::default());
                    for (i, e) in o.items.iter().enumerate() {
                        let (dot, dot_style, row) = if o.ticked[i] { ("●", green, white) } else { ("○", white, dim) };
                        lines.push(Line::from(vec![
                            Span::styled(if i == o.current { "› " } else { "  " }, key),
                            Span::styled(format!("{dot} "), dot_style),
                            Span::styled(format!("{:<w$}", e.label(agent)), row),
                        ]));
                    }
                    lines.push(Line::default());
                    lines.push(look.hints(&[("↑↓", "move"), ("Space", "toggle"), ("Enter", "download"), ("Esc", "no thanks")]));
                }
                Some(work) => {
                    let failed = work.results.iter().any(|(_, r)| r.is_err());
                    let title = match (work.finished, failed) {
                        (false, _) => "Setting up the extras…",
                        (true, false) => "The extras are set up.",
                        (true, true) => "Some extras couldn't be set up.",
                    };
                    lines.push(say(title.into(), white));
                    lines.push(Line::default());
                    for (i, e) in o.items.iter().enumerate() {
                        let label = Span::styled(format!("{:<w$}", e.label(agent)), if o.ticked[i] { white } else { dim });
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
                    let w = inner.saturating_sub(5).clamp(4, 48);
                    let (filled, pct) = match work.total {
                        0 => (w, 100),
                        t => (work.done * w / t, work.done * 100 / t),
                    };
                    lines.push(bar(filled, w, format!(" {pct:>3}%")));
                    lines.push(Line::default());
                    lines.push(match (work.finished, failed) {
                        (false, _) => look.hints(&[("Esc", "hide; it carries on")]),
                        (true, false) => say("Showing them now.".into(), dim),
                        (true, true) => look.hints(&[("Enter", "close"), ("Esc", "close")]),
                    });
                }
            }
            return Some(("Extras", lines));
        }
        if self.help {
            let keys = help_lines(agent);
            let w = keys.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0) + 2;
            let lines = keys.iter().map(|(k, d)| Line::from(vec![Span::styled(format!("{k:<w$}"), key), Span::styled(d.clone(), white)])).collect();
            return Some(("Keybinds", lines));
        }
        None
    }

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
        let chars = meta::body(&self.doc.text()).trim_end_matches('\n').chars().count();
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
        // a box that takes the keys: over everything, the rest faded
        let look = boxes::Look { accent: self.dest_color() };
        if let Some((title, lines)) = self.dialog(&look, &profile.name, content.width as usize) {
            boxes::dialog(f.buffer_mut(), area, content, self.colors, &look, title, &lines);
            return;
        }
        if let Some(fd) = self.find.as_mut() {
            let width = boxes::max_width(content).min(34) - 4;
            let (lines, at) = fd.field.lines(width, look.text());
            let count = format!("{}/{}", fd.count.0, fd.count.1);
            let frame = look.frame("Find");
            let (x, y, _) =
                boxes::draw_at(f.buffer_mut(), content, Place::TopRight, &frame, Some(&count), &lines, width, Some(width), None);
            let cursor = fd.field.placed(x, y, at);
            self.show_cursor(f, cursor);
            return;
        }
        if let Some(ask) = self.ask.as_mut() {
            let width = (boxes::max_width(content) - 4).min(44.max(unicode_width::UnicodeWidthStr::width(ask.field.text()) + 4));
            let (lines, at) = ask.field.lines(width, text);
            let place = ask.place.as_ref().map(|(p, _)| p.trim_start_matches("lines ").trim_start_matches("line ").to_string());
            let mascot = self.mascot_frame("ask", "idle", false);
            let (x, y, _) = boxes::draw(f.buffer_mut(), content, &profile, place.as_deref(), &lines, width, mascot);
            let cursor = self.ask.as_mut().unwrap().field.placed(x, y, at);
            self.show_cursor(f, cursor);
            return;
        }
        if let Some((lines, until, state)) = self.popup.clone() {
            let lines: Vec<Line> = lines.iter().map(|l| Line::from(Span::styled(l.clone(), text))).collect();
            let key = format!("popup {state} {}", lines.len());
            // a box kept until the next key plays its mascot once
            let mascot = self.mascot_frame(&key, state, until.is_none());
            boxes::draw(f.buffer_mut(), content, &profile, None, &lines, 20, mascot);
        } else if let Some(start) = self.agent.as_ref().filter(|a| a.working()).map(|a| a.work_start) {
            let secs = start.elapsed().as_secs();
            let time = if secs < 60 { format!("{secs}s") } else { format!("{}m {}s", secs / 60, secs % 60) };
            let line = Line::from(vec![
                Span::styled(profile.glyph.clone(), Style::default().fg(profile.border)),
                Span::styled(format!(" {} ({time})", profile.working), text),
            ]);
            let mascot = self.mascot_frame("working", "working", false);
            boxes::draw(f.buffer_mut(), content, &profile, None, &[line], 20, mascot);
        } else {
            self.box_shown.0.clear();
        }

        // cursor
        let c = self.doc.cursor;
        let (ri, cx) = cursor_xy(&rows[c.line], c.col);
        if let Some(n) = self.offset_of(&rows, (c.line, ri)) {
            if n < self.height && cx <= self.width {
                self.show_cursor(f, Position::new(self.origin.0 + cx as u16, self.origin.1 + n as u16));
            }
        }
    }

    fn show_cursor(&mut self, f: &mut Frame, p: Position) {
        self.cursor_at = Some(p);
        f.set_cursor_position(p);
    }

    // ── input ─────────────────────────────────────────────────────────────

    /// An input event. The draft is analysed again only once something reads
    /// the analysis, so a batch of keys costs one analysis, not one per key.
    fn handle(&mut self, ev: Event) {
        let before = self.doc.version;
        match ev {
            Event::Key(k) => self.key(k),
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(s) => {
                if let Some(ask) = self.ask.as_mut() {
                    ask.field.insert(&s);
                } else if let Some(f) = self.find.as_mut() {
                    f.field.insert(&s);
                    self.update_find(None);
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
        self.doc.move_to(p, select);
        self.follow = true;
    }

    fn vertical(&mut self, down: bool, select: bool) {
        let c = self.doc.cursor;
        // the cursor's line shows raw (unless a click pins another): its rows
        // alone, rather than the whole draft laid out at every step of a
        // held arrow key
        let cur = if self.raw_line() == c.line {
            self.refresh();
            let hscroll = self.clamped_hscroll();
            line_rows(&Ctx { hscroll: &hscroll, ..self.ctx() }, c.line, true)
        } else {
            self.rows()[c.line].clone()
        };
        let (ri, x) = cursor_xy(&cur, c.col);
        let gx = *self.goal_x.get_or_insert(x);
        let hscroll = self.clamped_hscroll();
        let ctx = Ctx { hscroll: &hscroll, ..self.ctx() };
        let target = if !down {
            if ri > 0 {
                Some(Pos::new(c.line, hit(&cur, ri - 1, gx, self.doc.lines[c.line].len())))
            } else if c.line > 0 {
                // the line above shows raw once the cursor is on it
                let l = c.line - 1;
                let r = line_rows(&ctx, l, true);
                Some(Pos::new(l, hit(&r, r.len() - 1, gx, self.doc.lines[l].len())))
            } else {
                Some(Pos::new(0, 0))
            }
        } else if ri + 1 < cur.len() && cur[ri + 1].atoms.iter().any(|a| a.src.is_some()) {
            Some(Pos::new(c.line, hit(&cur, ri + 1, gx, self.doc.lines[c.line].len())))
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

    /// PageUp / PageDown: the view moves a page less two rows and the cursor
    /// as far, keeping its row in the view (the middle row when it was out
    /// of view). Where the view can't move a whole page, at the draft's
    /// start or end, the cursor moves the rest.
    fn page(&mut self, down: bool) {
        let rows = self.rows();
        self.clamp_top(&rows);
        let page = self.height.saturating_sub(2).max(1);
        let c = self.doc.cursor;
        let (ri, x) = cursor_xy(&rows[c.line], c.col);
        let gx = *self.goal_x.get_or_insert(x);
        let top = row_index(&rows, self.top);
        let at = row_index(&rows, (c.line, ri));
        let y = if at >= top && at < top + self.height { at - top } else { self.height / 2 };
        self.scroll(&rows, down, page);
        let new_top = row_index(&rows, self.top);
        let rest = page.saturating_sub(new_top.abs_diff(top));
        let target = if down { new_top + y + rest } else { (new_top + y).saturating_sub(rest) };
        let (l, r) = row_at(&rows, target);
        self.move_to(Pos::new(l, hit(&rows[l], r, gx, self.doc.lines[l].len())), false);
        self.goal_x = Some(gx);
    }

    fn key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let m = k.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let cmd = ctrl || m.contains(KeyModifiers::SUPER);
        let shift = m.contains(KeyModifiers::SHIFT);
        let keep_goal = matches!(k.code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown);
        if self.quitting {
            match k.code {
                KeyCode::Char('q' | 'Q') => self.close(Closed::Killed),
                KeyCode::Char('h' | 'H') => self.close(Closed::Kept),
                KeyCode::Esc => self.quitting = false,
                KeyCode::Char('c') if ctrl => self.quitting = false,
                _ => {}
            }
            return;
        }
        if self.help {
            self.help = false;
            return;
        }
        if self.update.is_some() {
            if k.code == KeyCode::Char('q') && ctrl {
                self.quitting = true;
                return;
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
        // a reply shown until the next key goes with it; the key still acts
        if matches!(self.popup, Some((_, None, _))) {
            self.popup = None;
        }
        match k.code {
            KeyCode::Char('q') if ctrl => self.quitting = true,
            KeyCode::Char('s') if cmd => {
                if !self.save_now() {
                    let why = self.save_error.clone().unwrap_or_default();
                    self.toast(&format!("Couldn't save: {why}"));
                } else if self.agent.is_some() {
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
                self.ask = Some(Ask { field: Field::new("", false), place });
            }
            KeyCode::Char('r') if ctrl => self.show_reply(None),
            KeyCode::Char('f') if cmd => self.open_find(),
            KeyCode::F(3) => self.find_again(!shift),
            KeyCode::Char('?') if ctrl => self.help = true,
            KeyCode::Char('/') if ctrl && shift => self.help = true,
            KeyCode::Char('t') if ctrl => self.raw_mode = !self.raw_mode,
            KeyCode::Enter => self.doc.newline(),
            KeyCode::Tab => self.doc.insert("  "),
            KeyCode::PageUp => self.page(false),
            KeyCode::PageDown => self.page(true),
            KeyCode::Esc => self.doc.anchor = None,
            _ => match Edit::of(&k) {
                Some(Edit::Move(m @ (Motion::Up | Motion::Down), select)) => self.vertical(m == Motion::Down, select),
                Some(e) => {
                    if matches!(e, Edit::Move(..)) {
                        self.follow = true;
                    }
                    e.apply(&mut self.doc);
                }
                None => {}
            },
        }
        if !keep_goal {
            self.goal_x = None;
        }
    }

    fn pos_at_row(&self, rows: &[Vec<Row>], y: usize, x: usize) -> Option<Pos> {
        let &(l, ri) = self.screen.get(y).or(self.screen.last())?;
        // the screen is the last frame's: the draft may have got shorter
        let row = rows.get(l)?;
        let ri = ri.min(row.len() - 1);
        Some(Pos::new(l, hit(row, ri, x, self.doc.lines[l].len())))
    }

    fn pos_at(&self, rows: &[Vec<Row>], col: u16, row: u16) -> Option<Pos> {
        if row < self.origin.1 {
            return None;
        }
        let y = (row - self.origin.1) as usize;
        let x = col.saturating_sub(self.origin.0) as usize;
        self.pos_at_row(rows, y, x)
    }

    /// How many rows past the view's top (negative) or bottom the dragging
    /// pointer is; 0 within it
    fn drag_past(&self) -> isize {
        let Some(d) = &self.drag else { return 0 };
        let y = d.at.1 as isize - self.origin.1 as isize;
        if y < 0 {
            y
        } else {
            (y - self.height as isize + 1).max(0)
        }
    }

    /// Grows the dragged selection to the pointer (`Selecting`): a pointer
    /// past the view's edge takes the row at that edge
    fn drag_select(&mut self, rows: &[Vec<Row>]) {
        let Some(d) = &self.drag else { return };
        let x = d.at.0.saturating_sub(self.origin.0) as usize;
        let past = self.drag_past();
        let p = if past == 0 {
            let y = (d.at.1 - self.origin.1) as usize;
            self.pos_at_row(rows, y, x)
        } else {
            let edge = if past < 0 { 0 } else { self.height - 1 };
            let (l, ri) = row_at(rows, row_index(rows, self.top) + edge);
            Some(Pos::new(l, hit(&rows[l], ri, x, self.doc.lines[l].len())))
        };
        if let Some(p) = p.map(|p| self.doc.clamp(p)) {
            self.select.drag(&mut self.doc, p);
        }
    }

    /// While a drag's pointer is past the view's top or bottom, scrolls
    /// toward it, faster the farther past it is, and grows the selection
    fn drag_scroll(&mut self) {
        let past = self.drag_past();
        if past == 0 || self.drag.as_ref().is_some_and(|d| Instant::now() < d.scroll_at) {
            return;
        }
        let rows = self.rows();
        self.scroll(&rows, past > 0, 1 + past.unsigned_abs() / 2);
        if let Some(d) = &mut self.drag {
            d.scroll_at = Instant::now() + DRAG_SCROLL;
        }
        self.drag_select(&rows);
    }

    fn mouse(&mut self, m: MouseEvent) {
        if self.quitting {
            if matches!(m.kind, MouseEventKind::Down(_)) {
                self.quitting = false;
            }
            return;
        }
        // a box the keys go to takes the mouse from the draft too
        if self.extras.is_some() || self.update.is_some() {
            return;
        }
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
        let field = self.ask.as_mut().map(|a| &mut a.field).or(self.find.as_mut().map(|f| &mut f.field));
        if field.is_some_and(|f| f.mouse(&m)) {
            return;
        }
        let rows = self.rows();
        // Ctrl+click on a link opens it; macOS may turn a Ctrl+click into
        // a right click
        if let MouseEventKind::Down(MouseButton::Left | MouseButton::Right) = m.kind {
            if m.modifiers.contains(KeyModifiers::CONTROL) {
                let url = self.pos_at(&rows, m.column, m.row).and_then(|p| {
                    let p = self.doc.clamp(p);
                    self.an.lines.get(p.line)?.link_at(p.col).map(str::to_string)
                });
                if let Some(url) = url {
                    self.open_link(&url);
                }
                return;
            }
        }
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
                    self.last_search = f.field.text().to_string();
                }
                self.help = false;
                self.popup = None;
                let Some(p) = self.pos_at(&rows, m.column, m.row) else { return };
                let p = self.doc.clamp(p);
                // the clicked line shows raw from now on; keep the rows
                // above it where they are
                self.raw_pin = Some(p.line);
                self.select.press(&mut self.doc, p);
                self.goal_x = None;
                self.drag = Some(Drag { at: (m.column, m.row), scroll_at: Instant::now() + DRAG_SCROLL });
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(d) = &mut self.drag {
                    d.at = (m.column, m.row);
                }
                self.drag_select(&rows);
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.drag = None;
                self.raw_pin = None;
                self.select.release(&mut self.doc);
            }
            _ => {}
        }
    }

    /// Puts the heading with this anchor at the top of the view, the cursor
    /// at its start
    fn go_to_anchor(&mut self, anchor: &str) {
        let anchor = anchor.replace("%20", "-").to_lowercase();
        let found = heading_anchors(&self.doc.lines, &self.an).into_iter().find(|(_, a)| *a == anchor);
        let Some((line, _)) = found else {
            self.toast(&format!("No heading #{anchor} in the draft"));
            return;
        };
        let col = self.an.lines[line].heading_end;
        self.doc.anchor = None;
        self.doc.cursor = Pos::new(line, col);
        self.goal_x = None;
        let rows = self.rows();
        let above: usize = rows[..line].iter().map(Vec::len).sum();
        self.scroll_to_offset(&rows, above);
    }

    /// Opens a link in its app: a URL as it is, a path from the draft's
    /// folder
    fn open_link(&mut self, url: &str) {
        if let Some(anchor) = url.strip_prefix('#') {
            self.go_to_anchor(anchor);
            return;
        }
        let target = if url.contains("://") || url.starts_with("mailto:") {
            url.to_string()
        } else if url.is_empty() {
            return;
        } else {
            let dir = self.path.parent().unwrap_or(Path::new("."));
            dir.join(url).to_string_lossy().into_owned()
        };
        #[cfg(test)]
        self.opened.push(target);
        #[cfg(not(test))]
        {
            let prog = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            use std::process::{Command, Stdio};
            let child = Command::new(prog).arg(&target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            match child {
                // waited on so it doesn't linger as a zombie
                Ok(mut c) => drop(thread::spawn(move || c.wait())),
                Err(why) => self.toast(&format!("Couldn't open the link: {why}")),
            }
        }
    }

    // ── the file ──────────────────────────────────────────────────────────

    fn toast(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now()));
    }

    /// Takes in what changed on disk: as it is when the draft has no unsaved
    /// edits, merged with them when it has, the user's side kept where the
    /// two overlap
    fn poll_disk(&mut self) {
        let Ok(disk) = fs::read_to_string(&self.path) else { return };
        let disk = disk.replace("\r\n", "\n");
        if disk == self.base {
            return;
        }
        // a change the editor didn't write is the agent's, and it knows the
        // lines it wrote, but not the user's edits elsewhere it hasn't been
        // told of
        self.agent_seen = changes::merge(&self.base, &disk, &self.agent_seen).0;
        for t in self.told.iter_mut() {
            t.text = changes::merge(&self.base, &disk, &t.text).0;
        }
        if self.doc.version == self.synced {
            self.take_text(&disk);
            self.synced = self.doc.version;
        } else {
            let (merged, overlap) = changes::merge(&self.base, &self.doc.text(), &disk);
            self.take_text(&merged);
            if overlap {
                self.toast("Your edit and the agent's overlap: yours kept there");
            }
        }
        self.base = disk;
    }

    /// Puts a reloaded or merged text in, the view's first line, the find
    /// box's places and the sideways scrolls kept on their text like the
    /// cursor
    fn take_text(&mut self, text: &str) {
        let map = self.doc.replace_text_mapped(text);
        let last = self.doc.lines.len() - 1;
        let view = |(l, o): (usize, usize)| {
            let (line, same) = map.line(l);
            if same && line <= last { (line, o) } else { (line.min(last), 0) }
        };
        self.top = view(self.top);
        if let Some(f) = self.find.as_mut() {
            let doc = &self.doc;
            let (cursor, anchor, top) = f.origin;
            f.origin = (doc.clamp(map.pos(cursor)), anchor.map(|a| doc.clamp(map.pos(a))), view(top));
            // the current match stays while its text is there, else the next
            // one after where it was takes over
            let matches = doc.find_all(f.field.text());
            let i = f.current.map(|(a, b)| (doc.clamp(map.pos(a)), doc.clamp(map.pos(b)))).and_then(|m| {
                let after = matches.iter().position(|x| x.0 >= m.0).or((!matches.is_empty()).then_some(0));
                matches.iter().position(|x| *x == m).or(after)
            });
            f.current = i.map(|i| matches[i]);
            f.count = i.map_or((0, 0), |i| (i + 1, matches.len()));
        }
        if !self.hscroll.is_empty() {
            let moved: HashMap<usize, usize> = self.hscroll.iter().map(|(&b, &off)| (map.line(b).0, off)).collect();
            if moved != self.hscroll {
                self.hscroll = moved;
                self.hscroll_version += 1;
            }
        }
    }

    /// Takes in a change on disk the editor hasn't read yet, once the
    /// draft's size and time have held still, before writing over it
    fn take_in_disk(&mut self) {
        let mut stat = disk_stat(&self.path);
        if stat == self.disk_stat {
            return;
        }
        let mut since = match self.disk_settle {
            Some((s, at)) if s == stat => at,
            _ => Instant::now(),
        };
        let give_up = Instant::now() + 10 * DISK_SETTLE;
        while since.elapsed() < DISK_SETTLE && Instant::now() < give_up {
            thread::sleep(Duration::from_millis(5));
            let now = disk_stat(&self.path);
            if now != stat {
                stat = now;
                since = Instant::now();
            }
        }
        self.disk_stat = stat;
        self.disk_settle = None;
        self.poll_disk();
    }

    /// Writes the unsaved edits; false when that failed. A failure is told
    /// once, and autosave tries again after SAVE_RETRY.
    fn save_now(&mut self) -> bool {
        if self.doc.version == self.synced {
            return true;
        }
        self.take_in_disk();
        let text = self.doc.text();
        match write_draft(&self.path, &text) {
            Ok(stat) => {
                self.base = text;
                self.synced = self.doc.version;
                // the editor's own write isn't read back
                self.disk_stat = stat;
                self.save_retry = None;
                self.save_error = None;
                true
            }
            Err(e) => {
                let why = e.to_string();
                let why = why.split(" (os error").next().unwrap_or_default().to_string();
                if self.save_error.as_deref() != Some(why.as_str()) {
                    self.toast(&format!("Couldn't save: {why}"));
                }
                self.save_error = Some(why);
                self.save_retry = Some(Instant::now() + SAVE_RETRY);
                false
            }
        }
    }

    /// Reads the draft once a change to its size or time has held still for
    /// DISK_SETTLE, so a write under way isn't read half done
    fn check_disk(&mut self) {
        let stat = disk_stat(&self.path);
        if stat == self.disk_stat {
            self.disk_settle = None;
            return;
        }
        match self.disk_settle {
            Some((s, at)) if s == stat => {
                if at.elapsed() >= DISK_SETTLE {
                    self.disk_settle = None;
                    self.disk_stat = stat;
                    self.poll_disk();
                }
            }
            _ => self.disk_settle = Some((stat, Instant::now())),
        }
    }

    /// When autosave is next due
    fn autosave_at(&self) -> Option<Instant> {
        if self.doc.version == self.synced {
            return None;
        }
        let at = self.last_edit + AUTOSAVE;
        Some(self.save_retry.map_or(at, |t| t.max(at)))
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
        self.drag_scroll();
        if self.autosave_at().is_some_and(|t| Instant::now() >= t) && self.disk_settle.is_none() {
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
            self.check_disk();
            self.poll_reply();
            if self.running {
                self.check_version();
            }
        }
        if self.agent.as_ref().is_some_and(|a| a.kind != self.mascot_kind) && !self.mascot_kind.is_empty() {
            self.load_mascot();
        }
        if self.disk_settle.is_some_and(|(_, at)| at.elapsed() >= DISK_SETTLE) {
            self.check_disk();
        }
        if self.running {
            self.offer_extras();
        }
        self.poll_extras();
        self.poll_update();
        if let Some(a) = self.agent.as_mut() {
            a.poll();
            let notices: Vec<_> = a.notices.drain(..).collect();
            self.take_sent();
            for n in notices {
                self.notice(&n.text, n.secs);
                if let Some(p) = self.popup.as_mut() {
                    p.2 = "fail";
                }
            }
        }
    }

    /// A new reply from the agent shows for 12 s, once the request box is
    /// closed. The agent has then seen the draft as the newest message that
    /// reached it before the reply was written told it: one turn can answer
    /// several messages with one reply.
    fn poll_reply(&mut self) {
        let Some(a) = self.agent.as_mut() else { return };
        if self.ask.is_some() {
            return;
        }
        // a delivery the agent's queue already has news of counts
        a.poll();
        self.take_sent();
        let path = reply_path(&self.path);
        let m = mtime(&path);
        if m == self.reply_mtime {
            return;
        }
        // an empty file is a reply still being written, or none: looked at
        // again on the next check
        if m.is_some() && fs::read_to_string(&path).map_or(true, |t| t.trim().is_empty()) {
            return;
        }
        self.reply_mtime = m;
        let Some(m) = m else { return };
        while let Some(t) = self.told.front().filter(|t| t.delivered.is_some_and(|d| d <= m)) {
            self.agent_seen = t.text.clone();
            self.told.pop_front();
        }
        self.show_reply(Some(12));
    }

    /// What the screen shows besides the text, to redraw only when it
    /// changes: a redraw moves the cursor, which restarts its blink
    fn shown_state(&self) -> (u64, u64, bool, bool, String, bool, bool) {
        let agent = self.agent.as_ref().map(|a| format!("{}{}", a.kind, a.status)).unwrap_or_default();
        let working = self.agent.as_ref().is_some_and(|a| a.working());
        (self.doc.version, self.synced, self.popup.is_some(), self.toast.is_some(), agent, working, self.extras.is_some())
    }

    /// Something on screen counts time: the working line's seconds, a
    /// notice or reply about to close, a mascot's next frame due. A mascot
    /// frame past due must redraw: only a frame sets the next one, and a
    /// deadline left in the past wakes the loop at once, again and again.
    fn timed(&self) -> bool {
        self.popup.is_some()
            || self.mascot_next.is_some_and(|t| Instant::now() >= t)
            || self.toast.as_ref().is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(5))
            || self.agent.as_ref().is_some_and(|a| a.working())
            || self.drag_past() != 0
    }

    /// When the loop next has something to do with no news: autosave, a
    /// notice or reply closing, the working line's next second, the agent's
    /// retry, the disk's check
    fn next_deadline(&self) -> Instant {
        let now = Instant::now();
        let mut d = self.disk_checked + DISK_CHECK;
        let mut at = |t: Instant| d = d.min(t);
        if let Some(t) = self.autosave_at() {
            at(t);
        }
        if let Some((_, since)) = self.disk_settle {
            at(since + DISK_SETTLE);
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
        if let Some(d) = self.drag.as_ref().filter(|_| self.drag_past() != 0) {
            at(d.scroll_at);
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
        if let Some(t) = self.extras.as_ref().and_then(|o| o.closes) {
            at(t);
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
        {
            let tx = tx.clone();
            self.waker = Some(Arc::new(move || {
                let _ = tx.send(Wake::Work);
            }));
        }
        crate::extras::migrate(&self.data);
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
                    Wake::Work => dirty = true,
                }
            }
            self.apply_scroll();
            self.tick();
            dirty |= self.shown_state() != before;
        }
        self.finish();
        Ok(())
    }
}

/// How many rows of the draft come before a line's row
fn row_index(rows: &[Vec<Row>], (l, o): (usize, usize)) -> usize {
    rows[..l].iter().map(Vec::len).sum::<usize>() + o
}

/// The row this many rows from the draft's start, as its line and row
/// within it; the last row past the end
fn row_at(rows: &[Vec<Row>], mut n: usize) -> (usize, usize) {
    for (l, r) in rows.iter().enumerate() {
        if n < r.len() {
            return (l, n);
        }
        n -= r.len();
    }
    let l = rows.len() - 1;
    (l, rows[l].len() - 1)
}

/// The keybinds popup's rows
fn help_lines(agent: &str) -> Vec<(String, String)> {
    keybinds(agent, cfg!(target_os = "macos"))
}

/// The keybinds on macOS, or elsewhere: Ctrl for Cmd, Alt for Option
fn keybinds(agent: &str, mac: bool) -> Vec<(String, String)> {
    let pick = |m: &'static str, other: &'static str| if mac { m } else { other };
    [
        ("Ctrl+Enter", format!("ask {agent} about the selection, or a note on the draft")),
        ("Ctrl+Shift+Enter", format!("a ⟦note⟧ to {agent}, around the selection")),
        (pick("Cmd+S", "Ctrl+S"), format!("save and tell {agent}")),
        ("Ctrl+R", format!("{agent}'s last reply")),
        ("Ctrl+T", "rich / text".to_string()),
        ("Ctrl+F", "find; F3 / Shift+F3 the next and previous".to_string()),
        (pick("Cmd+Z / Cmd+Shift+Z", "Ctrl+Z / Ctrl+Y"), format!("undo / redo, {agent}'s edits too")),
        (pick("Cmd+C / X / V", "Ctrl+C / X / V"), "copy / cut / paste".to_string()),
        (pick("Cmd+A", "Ctrl+A"), "select all".to_string()),
        (pick("Option+← →", "Ctrl / Alt+← →"), "a word left / right (Shift: select)".to_string()),
        if mac {
            ("Cmd+← → ↑ ↓", "line start / end, draft start / end".to_string())
        } else {
            ("Home / End", "line start / end; with Ctrl, draft start / end".to_string())
        },
        (pick("Option / Cmd+Backspace", "Ctrl+Backspace / Ctrl+U"), "delete a word / to the line start".to_string()),
        ("Ctrl+Q", "close: then Q kills the draft, H keeps it".to_string()),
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
            // never the user's own data folder
            h.app.data = std::env::temp_dir().join(format!("draft-editor-test-data-{}-{n}", std::process::id()));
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
            let _ = fs::remove_file(reply_path(&self.path));
            let _ = fs::remove_file(self.diff_path());
        }
    }

    impl Harness {
        /// Links the draft to an agent in the tests' stand-in herdr
        fn link(&mut self) {
            self.app.agent = Some(Agent::with("w1:p1".into(), "claude".into(), crate::herdr::tests::fake().0));
        }

        fn diff_path(&self) -> PathBuf {
            self.path.with_file_name(format!(".{}.diff", self.app.name()))
        }

        /// Links the draft to an agent the tests' stand-in herdr has in its
        /// pane, idle so messages reach it; herdr's folder, to change the
        /// agent in
        fn link_live(&mut self) -> PathBuf {
            let (herdr, dir) = crate::herdr::tests::fake();
            fs::write(dir.join("agent"), "claude idle\n").unwrap();
            self.app.agent = Some(Agent::with("w1:p1".into(), "claude".into(), herdr));
            dir
        }

        /// Cmd+S's message sent, once it reached the agent or was dropped
        fn save(&mut self) -> String {
            let msg = self.app.saved_message();
            self.app.send(msg.clone());
            let start = Instant::now();
            while self.app.told.iter().any(|t| t.delivered.is_none()) {
                assert!(start.elapsed() < Duration::from_secs(10), "the message's send never ended");
                thread::sleep(Duration::from_millis(5));
                self.app.agent.as_mut().unwrap().poll();
                self.app.take_sent();
            }
            msg
        }

        /// The agent replies, after what reached it so far
        fn reply(&mut self, text: &str) {
            let path = reply_path(&self.path);
            fs::write(&path, text).unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now()).unwrap();
            self.app.poll_reply();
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
    fn a_ctrl_click_on_a_link_opens_it_and_leaves_the_cursor() {
        let mut h = Harness::new("x\nSee [the doc](https://x.io/a) or https://y.io/b, [notes](notes.md) end", 80, 8);
        let ctrl_click = |h: &mut Harness, word: &str| {
            let (x, y) = h.find(word);
            let ev = MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::CONTROL };
            h.app.handle(Event::Mouse(ev));
            h.frame();
        };
        let before = h.app.doc.cursor;
        ctrl_click(&mut h, "doc");
        ctrl_click(&mut h, "y.io");
        ctrl_click(&mut h, "notes");
        ctrl_click(&mut h, "See");
        let notes = h.path.parent().unwrap().join("notes.md").to_string_lossy().into_owned();
        assert_eq!(h.app.opened, vec!["https://x.io/a".to_string(), "https://y.io/b".to_string(), notes]);
        assert_eq!(h.app.doc.cursor, before);
    }

    #[test]
    fn a_ctrl_click_on_an_internal_link_goes_to_its_heading() {
        let mut text = String::from("See [the plan](#the-plan) or [nowhere](#nope)\n");
        for i in 0..40 {
            text.push_str(&format!("filler {i}\n"));
        }
        text.push_str("## The plan\nbody\n");
        let mut h = Harness::new(&text, 60, 12);
        let ctrl_click = |h: &mut Harness, word: &str| {
            let (x, y) = h.find(word);
            let ev = MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::CONTROL };
            h.app.handle(Event::Mouse(ev));
            h.frame()
        };
        ctrl_click(&mut h, "nowhere");
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "an unknown anchor goes nowhere");
        let screen = ctrl_click(&mut h, "plan").join("\n");
        assert_eq!(h.app.doc.cursor, Pos::new(41, 3));
        assert!(screen.contains("## The plan") && !screen.contains("filler 30"), "{screen}");
        assert!(h.app.opened.is_empty());
    }

    #[test]
    fn a_drag_after_a_double_click_selects_whole_words() {
        let mut h = Harness::new("alpha beta gamma\ndelta epsilon zeta", 60, 10);
        let (bx, by) = h.find("beta");
        let (ex, ey) = h.find("epsilon");
        h.click(bx + 1, by);
        h.mouse(MouseEventKind::Down(MouseButton::Left), bx + 1, by);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), ex + 2, ey);
        assert_eq!(h.app.doc.selected_text().as_deref(), Some("beta gamma\ndelta epsilon"));
        let (ax, ay) = h.find("alpha");
        h.mouse(MouseEventKind::Drag(MouseButton::Left), ax + 2, ay);
        assert_eq!(h.app.doc.selected_text().as_deref(), Some("alpha beta"));
        h.mouse(MouseEventKind::Up(MouseButton::Left), ax + 2, ay);
    }

    #[test]
    fn a_drag_after_a_triple_click_selects_whole_lines() {
        let mut h = Harness::new("one two\nthree four\nfive six", 60, 10);
        let (x, y) = h.find("four");
        h.click(x, y);
        h.click(x, y);
        h.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        let (fx, fy) = h.find("five");
        h.mouse(MouseEventKind::Drag(MouseButton::Left), fx, fy);
        assert_eq!(h.app.doc.selected_text().as_deref(), Some("three four\nfive six"));
        let (ox, oy) = h.find("two");
        h.mouse(MouseEventKind::Drag(MouseButton::Left), ox, oy);
        assert_eq!(h.app.doc.selected_text().as_deref(), Some("one two\nthree four"));
    }

    #[test]
    fn a_drag_past_the_bottom_scrolls_and_selects_on_while_held() {
        let mut h = Harness::new(&numbered(100), 40, 12);
        let (x, y) = h.find("line 2");
        h.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        // the pointer held still on the footer, past the text's last row
        h.mouse(MouseEventKind::Drag(MouseButton::Left), x, 11);
        let start = h.app.doc.cursor.line;
        for _ in 0..5 {
            h.app.drag.as_mut().unwrap().scroll_at = Instant::now();
            assert!(h.app.timed());
            h.app.tick();
            h.frame();
        }
        assert!(h.app.top.0 >= 5, "scrolled: {:?}", h.app.top);
        assert_eq!(h.app.doc.cursor.line, start + 5);
        assert_eq!(h.app.doc.anchor, Some(Pos::new(1, 0)));
        h.mouse(MouseEventKind::Up(MouseButton::Left), x, 11);
        let top = h.app.top;
        h.app.tick();
        assert_eq!(h.app.top, top, "the scrolling stops with the button");
    }

    #[test]
    fn ctrl_q_then_q_kills_the_draft_and_its_files() {
        let mut h = Harness::new("hello", 60, 12);
        fs::write(reply_path(&h.path), "a reply").unwrap();
        press(&mut h, KeyCode::Char('q'), KeyModifiers::CONTROL);
        press(&mut h, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(h.app.quit);
        h.app.finish();
        assert!(!h.path.exists() && !reply_path(&h.path).exists());
        let name = h.app.name();
        assert_eq!(
            h.app.closed_message(Closed::Killed),
            format!("[draft] killed \"{name}\": the user closed its editor and deleted the draft and the files beside it; no reply needed")
        );
    }

    #[test]
    fn ctrl_q_shows_its_box_and_h_keeps_the_draft() {
        let mut h = Harness::new("hello", 60, 12);
        press(&mut h, KeyCode::Char('q'), KeyModifiers::CONTROL);
        let screen = h.frame().join("\n");
        assert!(screen.contains("Q  Kill") && screen.contains("H  Hide"), "{screen}");
        press(&mut h, KeyCode::Char('x'), KeyModifiers::NONE);
        assert!(!h.app.quit && h.app.doc.text() == "hello", "other keys do nothing");
        press(&mut h, KeyCode::Char('h'), KeyModifiers::NONE);
        assert!(h.app.quit);
        h.app.finish();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "hello");
        assert!(h.app.closed_message(Closed::Kept).starts_with("[draft] closed \""));
    }

    #[test]
    fn esc_or_a_click_takes_the_close_box_away() {
        let mut h = Harness::new("hello", 60, 12);
        press(&mut h, KeyCode::Char('q'), KeyModifiers::CONTROL);
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(!h.app.quitting && !h.app.quit);
        press(&mut h, KeyCode::Char('q'), KeyModifiers::CONTROL);
        h.click(3, 3);
        assert!(!h.app.quitting && !h.app.quit);
        h.typ("a");
        assert!(h.app.doc.text().contains('a'), "the draft takes keys again");
    }

    #[test]
    fn every_box_that_takes_the_keys_fades_the_draft_behind_it() {
        let mut h = Harness::new("# Heading\nsome text", 70, 24);
        let (x, y) = h.find("Heading");
        let color = |h: &mut Harness| {
            h.frame();
            h.term.backend().buffer()[(x, y)].fg
        };
        let plain = color(&mut h);
        let open: [(&str, fn(&mut App)); 4] = [
            ("keybinds", |a| a.help = true),
            ("update", |a| a.update = Some(Update::Ask { version: "9.9.9".into(), rebuild: false })),
            ("close", |a| a.quitting = true),
            ("extras", |a| a.extras = Some(Offer { items: vec![Extra::Mascot], ticked: vec![true], current: 0, closes: None })),
        ];
        for (name, show) in open {
            show(&mut h.app);
            assert_ne!(color(&mut h), plain, "{name} fades the draft");
            (h.app.help, h.app.update, h.app.quitting, h.app.extras) = (false, None, false, None);
            assert_eq!(color(&mut h), plain, "{name} closed");
        }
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
    fn a_reload_keeps_the_cursor_and_the_view_on_their_text() {
        let text = numbered(40);
        let mut h = Harness::new(&text, 40, 10);
        h.wheel(true, 15);
        let (top, _) = h.app.top;
        assert!(top > 0);
        h.app.doc.cursor = Pos::new(19, 2);
        // the agent adds lines above both
        fs::write(&h.path, format!("new a\nnew b\nnew c\n{text}")).unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.cursor, Pos::new(22, 2));
        assert_eq!(h.app.top, (top + 3, 0));
        h.typ("Z");
        assert_eq!(h.app.doc.lines[22], "liZne 20", "typing lands in the line the cursor was in");
        // and removes some, with unsaved typing merged
        let disk = fs::read_to_string(&h.path).unwrap();
        let fewer: Vec<&str> = disk.lines().skip(5).collect();
        fs::write(&h.path, fewer.join("\n")).unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.lines[h.app.doc.cursor.line], "liZne 20");
        assert_eq!(h.app.doc.cursor.col, 3);
        assert_eq!(h.app.top, (top - 2, 0));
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
        h.link_live();
        h.typ("X");
        let name = h.app.name();
        let diff_path = h.diff_path();
        let msg = h.save();
        assert_eq!(msg, format!("[draft] saved \"{name}\": lines 1 changed (diff in .{name}.diff)"));
        let diff = fs::read_to_string(&diff_path).unwrap();
        assert!(diff.contains("-one\n+Xone\n"), "{diff}");
        h.reply("Looks good");
        assert_eq!(h.save(), format!("[draft] saved \"{name}\": no changes since your last look"));
        h.reply("Still good");
        // the agent's own edit is what it has seen: the next diff starts there
        fs::write(&h.path, "Xone\ntwo (agent)\nthree\n").unwrap();
        h.app.poll_disk();
        h.typ("Y");
        h.save();
        let diff = fs::read_to_string(&diff_path).unwrap();
        assert!(diff.contains("-Xone\n+XYone\n"), "{diff}");
        assert!(!diff.contains("-two") && !diff.contains("+two"), "the agent's own change isn't sent back: {diff}");
        let _ = fs::remove_file(diff_path);
    }

    #[test]
    fn messages_the_agent_hasnt_replied_to_stay_in_the_diff() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        let herdr = h.link_live();
        h.typ("X");
        h.save();
        h.app.doc.move_to(Pos::new(2, 0), false);
        h.typ("Z");
        let msg = h.save();
        assert!(msg.contains("lines 1, 3 changed"), "{msg}");
        let diff = fs::read_to_string(h.diff_path()).unwrap();
        assert!(diff.contains("+Xone") && diff.contains("+Zthree"), "the first message's change too: {diff}");
        // one turn answered both: its one reply covers them
        h.reply("Fixed both");
        assert!(h.save().ends_with("no changes since your last look"));
        h.reply("Nothing to do");
        h.app.doc.move_to(Pos::new(1, 0), false);
        h.typ("Y");
        h.save();
        // the next one waits on a prompt in the agent's pane: not delivered
        fs::write(herdr.join("agent"), "claude blocked\n").unwrap();
        h.app.doc.move_to(Pos::new(2, 0), false);
        h.typ("W");
        let msg = h.app.saved_message();
        h.app.send(msg);
        h.reply("Fixed Y");
        assert_eq!(h.app.told.len(), 1, "the reply came before the second reached the agent");
        h.app.doc.move_to(Pos::new(0, 0), false);
        h.typ("V");
        let msg = h.app.saved_message();
        assert!(msg.contains("lines 1, 3 changed"), "{msg}");
        let diff = fs::read_to_string(h.diff_path()).unwrap();
        assert!(diff.contains("+WZthree") && !diff.contains("+XYtwo") && !diff.contains("+Ytwo"), "{diff}");
    }

    #[test]
    fn a_message_that_was_dropped_isnt_waited_on() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        let herdr = h.link_live();
        fs::write(herdr.join("agent"), "none\n").unwrap();
        h.typ("X");
        h.save();
        assert!(h.app.told.is_empty(), "the agent never got it");
        fs::write(herdr.join("agent"), "claude idle\n").unwrap();
        h.app.doc.move_to(Pos::new(1, 0), false);
        h.typ("Y");
        let msg = h.save();
        assert!(msg.contains("lines 1-2 changed"), "the dropped one's change goes with the next: {msg}");
        h.reply("Fixed both");
        h.app.doc.move_to(Pos::new(2, 0), false);
        h.typ("Z");
        let msg = h.save();
        assert!(msg.contains("lines 3 changed"), "the reply answered the message that went out: {msg}");
        let diff = fs::read_to_string(h.diff_path()).unwrap();
        assert!(!diff.contains("+Ytwo") && !diff.contains("+Xone"), "{diff}");
    }

    #[test]
    fn an_empty_reply_file_is_no_reply() {
        let mut h = Harness::new("one\n", 40, 10);
        h.link_live();
        h.typ("X");
        h.save();
        h.reply("");
        h.reply(" \n\n");
        assert!(h.app.popup.is_none(), "nothing shown");
        assert_eq!(h.app.told.len(), 1, "the message still waits on its reply");
        h.reply("Done");
        assert_eq!(h.app.popup.as_ref().map(|p| p.0.clone()), Some(vec!["Done".to_string()]));
        assert!(h.app.told.is_empty());
    }

    #[test]
    fn without_an_agent_a_message_moves_nothing_on() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.typ("X");
        h.app.saved_message();
        h.app.ask = Some(Ask { field: Field::new("shorter?", false), place: None });
        h.app.finish_ask(true);
        assert!(!h.diff_path().exists(), "no diff for a message that doesn't go out");
        h.link();
        assert!(h.app.saved_message().contains("lines 1 changed"));
    }

    #[test]
    fn an_agent_edit_leaves_the_users_unseen_edits_in_the_diff() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.link();
        h.typ("X");
        h.app.save_now();
        fs::write(&h.path, "Xone\ntwo\nthree (agent)\n").unwrap();
        h.app.poll_disk();
        let msg = h.app.saved_message();
        assert!(msg.contains("lines 1 changed"), "{msg}");
        let diff = fs::read_to_string(h.diff_path()).unwrap();
        assert!(diff.contains("+Xone") && !diff.contains("agent"), "{diff}");
    }

    #[test]
    fn an_overlap_keeps_the_users_side_and_the_rest_of_the_agents_edit() {
        let text: String = (1..=10).map(|i| format!("l{i}\n")).collect();
        let mut h = Harness::new(&text, 40, 14);
        h.typ("U");
        fs::write(&h.path, text.replace("l1\n", "l1 agent\n").replace("l10\n", "l10 agent\n")).unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.lines[0], "Ul1", "the user's side where they overlap");
        assert_eq!(h.app.doc.lines[9], "l10 agent", "the agent's edit elsewhere taken in");
        assert!(h.app.toast.as_ref().is_some_and(|(t, _)| t.contains("overlap")));
        h.app.save_now();
        assert!(fs::read_to_string(&h.path).unwrap().ends_with("l9\nl10 agent\n"));
    }

    #[test]
    fn a_failed_autosave_is_told_once_and_tried_again_later() {
        use std::os::unix::fs::PermissionsExt;
        let mut h = Harness::new("one\n", 40, 10);
        fs::set_permissions(&h.path, fs::Permissions::from_mode(0o444)).unwrap();
        h.typ("X");
        h.app.last_edit = Instant::now() - AUTOSAVE;
        h.app.tick();
        assert_eq!(h.app.toast.as_ref().map(|(t, _)| t.as_str()), Some("Couldn't save: permission denied"));
        assert!(h.app.next_deadline() > Instant::now() + Duration::from_secs(1), "no busy retrying");
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "one\n");
        h.app.toast = None;
        h.app.save_retry = Some(Instant::now());
        h.app.tick();
        assert!(h.app.toast.is_none(), "the same failure isn't told again");
        fs::set_permissions(&h.path, fs::Permissions::from_mode(0o644)).unwrap();
        h.app.save_retry = Some(Instant::now());
        h.app.tick();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "Xone\n");
        assert!(h.app.save_retry.is_none() && h.app.save_error.is_none());
    }

    #[test]
    fn a_save_replaces_the_draft_whole_and_isnt_read_back() {
        let mut h = Harness::new("one\n", 40, 10);
        h.typ("X");
        assert!(h.app.save_now());
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "Xone\n");
        let name = h.path.file_name().unwrap().to_str().unwrap().to_string();
        let dir = h.path.parent().unwrap();
        let left: Vec<_> = fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!(".{name}"))).collect();
        assert!(left.is_empty(), "no file left beside it");
        assert_eq!(h.app.disk_stat, disk_stat(&h.path));
        h.app.disk_changed = true;
        h.app.tick();
        assert!(h.app.disk_settle.is_none(), "the editor's own write isn't read again");
    }

    #[test]
    fn a_draft_in_a_folder_the_editor_cant_add_to_is_written_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("draft-editor-ro-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("d.md");
        fs::write(&path, "one\n").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let written = write_draft(&path, "two\n");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(written.unwrap(), disk_stat(&path));
        assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_on_disk_is_read_once_it_holds_still() {
        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.typ("X");
        fs::write(&h.path, "one\ntw").unwrap();
        h.app.disk_changed = true;
        h.app.tick();
        assert_eq!(h.app.doc.text(), "Xone\ntwo\nthree\n", "not read while it may still be written");
        fs::write(&h.path, "one\ntwo\nthree (agent)\n").unwrap();
        thread::sleep(DISK_SETTLE + Duration::from_millis(10));
        h.app.tick();
        assert_eq!(h.app.doc.text(), "Xone\ntwo\nthree\n", "it changed again: waits again");
        thread::sleep(DISK_SETTLE + Duration::from_millis(10));
        h.app.tick();
        assert_eq!(h.app.doc.text(), "Xone\ntwo\nthree (agent)\n", "the whole write, merged with the typing");
    }

    #[test]
    fn tick_autosaves_after_the_pause_and_takes_in_changes_on_disk() {
        let mut h = Harness::new("one\ntwo\n", 40, 10);
        h.typ("A");
        h.app.tick();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "one\ntwo\n", "not while typing");
        h.app.last_edit = Instant::now() - AUTOSAVE;
        h.app.tick();
        assert_eq!(fs::read_to_string(&h.path).unwrap(), "Aone\ntwo\n", "saved after the pause");
        fs::write(&h.path, "Aone\ntwo (agent)\n").unwrap();
        h.app.disk_checked = Instant::now() - DISK_CHECK;
        h.app.tick();
        thread::sleep(DISK_SETTLE + Duration::from_millis(10));
        h.app.tick();
        assert_eq!(h.app.doc.lines[1], "two (agent)", "found by the disk's check, with no news from the OS");
    }

    #[test]
    fn a_reply_while_the_request_box_is_open_shows_once_it_closes() {
        let mut h = Harness::new("one\n", 40, 12);
        h.link();
        press(&mut h, KeyCode::Enter, KeyModifiers::CONTROL);
        h.reply("Done: tightened the intro");
        assert!(h.app.popup.is_none(), "not over the request being typed");
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        h.app.poll_reply();
        assert_eq!(h.app.popup.as_ref().map(|p| p.0.clone()), Some(vec!["Done: tightened the intro".to_string()]));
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
    fn the_mouse_leaves_the_draft_alone_behind_the_extras_box() {
        let mut h = Harness::new("one two three\nfour\n", 60, 20);
        h.frame();
        h.app.extras = Some(Offer { items: vec![Extra::Mascot], ticked: vec![true], current: 0, closes: None });
        let before = (h.app.doc.cursor, h.app.doc.anchor);
        h.mouse(MouseEventKind::Down(MouseButton::Left), 8, 3);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), 2, 4);
        assert_eq!((h.app.doc.cursor, h.app.doc.anchor), before);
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
    fn an_update_already_installed_reopens_the_draft_at_once() {
        let mut h = Harness::new("draft text", 90, 16);
        let data = std::env::temp_dir().join(format!("draft-editor-app-installed-{}", std::process::id()));
        let bin = crate::update::installed(&data, "9.9.9");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "").unwrap();
        h.app.data = data.clone();
        h.app.update = Some(Update::Ask { version: "9.9.9".into(), rebuild: false });
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert!(h.app.update.is_none(), "no download");
        assert_eq!(h.app.relaunch, Some(bin));
        assert!(h.app.quit);
        let _ = fs::remove_dir_all(data);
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
    fn the_header_names_the_destination_and_its_fields_from_the_front_matter() {
        let mut h = Harness::new("---\ndestination: slack\nchannel: #general\ntopic: release notes\n---\nx", 70, 6);
        let top = h.frame()[0].clone();
        assert!(top.contains("✎ SLACK · #general · release notes"), "{top}");
        assert!(top.trim_end().ends_with("mrkdwn"), "{top}");
        h.app.doc.replace_text("---\ndestination: linear-doc\ntitle: gateway\n---\n");
        let top = h.frame()[0].clone();
        assert!(top.contains("✎ LINEAR DOC · gateway") && top.trim_end().ends_with("markdown"), "{top}");
        h.app.doc.replace_text("no front matter");
        h.app.path = PathBuf::from("/tmp/notes.md");
        let top = h.frame()[0].clone();
        assert!(top.contains("✎ MARKDOWN · notes") && top.trim_end().ends_with("markdown"), "{top}");
    }

    #[test]
    fn the_front_matter_shows_as_a_card_naming_what_the_destination_still_needs() {
        let mut h = Harness::new("---\ndestination: linear-issue\ntitle: Gateway retries\npriority: soon\n---\nBody", 60, 10);
        let screen = h.frame();
        assert!(screen[2].starts_with(" ╭───"), "{}", screen[2]);
        assert!(screen[3].starts_with(" │ destination  linear-issue"), "{}", screen[3]);
        assert!(screen[4].starts_with(" │ title        Gateway retries"), "{}", screen[4]);
        assert!(screen[6].starts_with(" ╰─ missing: team ─"), "{}", screen[6]);
        let x = screen[5].find("soon").unwrap() as u16;
        assert_eq!(h.term.backend().buffer()[(x, 5)].fg, Color::Rgb(0xff, 0x5f, 0x5f), "a priority Linear doesn't have");
        assert!(screen[9].contains(" 4 chars "), "the count leaves the front matter out: {}", screen[9]);
        assert_eq!(h.app.doc.cursor, Pos::new(5, 0), "it opens with the cursor on the text");
        h.app.doc.cursor = Pos::new(2, 0);
        assert!(h.frame()[4].starts_with(" title: Gateway retries"), "the cursor's line as typed");
    }

    #[test]
    fn a_draft_is_read_the_way_its_destination_writes() {
        let dir = std::env::temp_dir().join(format!("draft-editor-dialect-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (dest, raw_stars) in [("slack", false), ("email", true), ("linear-doc", false), ("markdown", false)] {
            let path = dir.join(format!("{dest}.md"));
            let text = format!("---\ndestination: {dest}\n---\nx\n*a* **b**");
            fs::write(&path, &text).unwrap();
            let mut app = App::new(path.clone(), &text);
            app.refresh();
            assert_eq!(!app.an.lines[4].is_hidden(0), raw_stars, "{dest}");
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
        if cfg!(target_os = "macos") {
            assert_eq!(h.app.doc.cursor, Pos::new(0, 0), "Cmd+← (Ctrl+A)");
        } else {
            assert_eq!(h.app.doc.selection(), Some((Pos::new(0, 0), Pos::new(0, 13))), "Ctrl+A selects all");
        }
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
    fn the_keybinds_name_ctrl_and_alt_off_macos() {
        let keys = |mac| keybinds("Agent", mac).into_iter().map(|(k, _)| k).collect::<Vec<_>>().join(" ");
        assert!(keys(true).contains("Cmd+C / X / V") && keys(true).contains("Option"));
        let other = keys(false);
        assert!(!other.contains("Cmd") && !other.contains("Option"), "{other}");
        assert!(other.contains("Ctrl+C / X / V") && other.contains("Ctrl+A"), "{other}");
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

    /// A key handled with no frame after it, as in a batch of events
    fn key_only(h: &mut Harness, code: KeyCode, modifiers: KeyModifiers) {
        h.app.handle(Event::Key(KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: KeyEventState::NONE }));
    }

    /// Scrolled far down a long draft, which the agent then makes 5 lines
    /// long, with no frame since
    fn shrunk_below_the_view() -> Harness {
        let mut h = Harness::new(&numbered(100), 40, 12);
        h.wheel(true, 80);
        fs::write(&h.path, numbered(5)).unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.doc.lines.len(), 5);
        h
    }

    #[test]
    fn the_wheel_and_page_keys_after_the_draft_got_shorter_scroll_within_it() {
        for (what, down) in [("wheel", false), ("wheel", true), ("page", false), ("page", true)] {
            let mut h = shrunk_below_the_view();
            if what == "wheel" {
                h.mouse(if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, 5, 5);
                h.app.apply_scroll();
            } else {
                key_only(&mut h, if down { KeyCode::PageDown } else { KeyCode::PageUp }, KeyModifiers::NONE);
            }
            let screen = h.frame().join("\n");
            assert!(screen.contains("line 5"), "{what} {down}: {screen}");
        }
        // the draft emptied by the user, then a page down, in one batch
        let mut h = Harness::new(&numbered(100), 40, 12);
        h.wheel(true, 80);
        key_only(&mut h, KeyCode::Char('a'), KeyModifiers::SUPER);
        key_only(&mut h, KeyCode::Backspace, KeyModifiers::NONE);
        key_only(&mut h, KeyCode::PageDown, KeyModifiers::NONE);
        h.frame();
        assert_eq!(h.app.doc.lines, vec![""]);
    }

    #[test]
    fn a_click_after_the_draft_got_shorter_stays_within_it() {
        let mut h = shrunk_below_the_view();
        h.mouse(MouseEventKind::Down(MouseButton::Left), 5, 5);
        h.mouse(MouseEventKind::Drag(MouseButton::Left), 6, 6);
        h.mouse(MouseEventKind::Up(MouseButton::Left), 6, 6);
        h.frame();
        assert!(h.app.doc.cursor.line < 5);
    }

    #[test]
    fn esc_in_find_after_the_draft_got_shorter_goes_back_within_it() {
        let mut h = Harness::new(&numbered(50), 40, 12);
        h.app.doc.anchor = Some(Pos::new(45, 2));
        h.app.doc.cursor = Pos::new(40, 3);
        h.app.follow = true;
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("line 2");
        fs::write(&h.path, numbered(5)).unwrap();
        h.app.poll_disk();
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert!(h.app.find.is_none());
        // their lines are gone: where the lines after them would start
        assert_eq!(h.app.doc.cursor, Pos::new(4, 0));
        assert_eq!(h.app.doc.anchor, Some(Pos::new(4, 0)));
        assert!(h.frame().join("\n").contains("line 5"));
    }

    #[test]
    fn ctrl_c_in_find_goes_back_as_esc_does() {
        let mut h = Harness::new(&numbered(20), 40, 12);
        h.app.doc.cursor = Pos::new(2, 1);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("line 15");
        assert_eq!(h.app.doc.cursor, Pos::new(14, 0));
        press(&mut h, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(h.app.find.is_none());
        assert_eq!(h.app.doc.cursor, Pos::new(2, 1), "back where find opened");
        assert_eq!(h.app.find_shown, None, "no matches left highlighted");
    }

    #[test]
    fn page_keys_move_the_view_and_the_cursor_a_page_less_two_rows() {
        // 9 rows of text: a page is 7
        let mut h = Harness::new(&numbered(100), 40, 12);
        h.wheel(true, 10);
        h.app.doc.cursor = Pos::new(15, 0);
        h.frame();
        assert_eq!(h.app.top, (10, 0));
        press(&mut h, KeyCode::PageDown, KeyModifiers::NONE);
        assert_eq!((h.app.top, h.app.doc.cursor), ((17, 0), Pos::new(22, 0)), "down a page, the cursor on its row");
        press(&mut h, KeyCode::PageUp, KeyModifiers::NONE);
        assert_eq!((h.app.top, h.app.doc.cursor), ((10, 0), Pos::new(15, 0)), "and back up");
        press(&mut h, KeyCode::PageUp, KeyModifiers::NONE);
        assert_eq!((h.app.top, h.app.doc.cursor), ((3, 0), Pos::new(8, 0)));
        press(&mut h, KeyCode::PageUp, KeyModifiers::NONE);
        assert_eq!((h.app.top, h.app.doc.cursor), ((0, 0), Pos::new(1, 0)), "at the start the cursor moves the rest");
        press(&mut h, KeyCode::PageUp, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 0));
        // with the cursor out of view: the middle of the new view
        h.wheel(true, 50);
        press(&mut h, KeyCode::PageDown, KeyModifiers::NONE);
        assert_eq!((h.app.top, h.app.doc.cursor), ((57, 0), Pos::new(61, 0)));
    }

    #[test]
    fn a_narrower_block_where_a_scrolled_one_was_shows_its_text() {
        let text = format!("top\n```\n{}\n```\nafter", "a".repeat(100));
        let mut h = Harness::new(&text, 40, 12);
        h.app.set_hscroll(1, 60);
        assert!(h.frame()[4].contains("aaa"));
        h.app.doc.replace_text("top\n```\nshort code\n```\nafter");
        assert!(h.frame()[4].contains("short code"), "{:?}", h.frame()[4]);
        assert!(h.app.hscroll.contains_key(&1), "the block's scroll kept while it's there");
        h.app.doc.replace_text(&format!("top\n```\n{}x\n```\nafter", "b".repeat(50)));
        assert!(h.frame()[4].trim_end().ends_with("bbbx"), "scrolled no further than its end: {:?}", h.frame()[4]);
        h.app.doc.replace_text("top\nplain\n```\ncode\n```");
        h.frame();
        assert!(!h.app.hscroll.contains_key(&1), "a line no longer starting a block keeps no scroll");
    }

    #[test]
    fn find_and_f3_select_a_note_whole_or_not_at_all() {
        let mut h = Harness::new("ab ⟦xy⟧ cd ab ⟦xy⟧", 40, 8);
        let whole = (Pos::new(0, 1), Pos::new(0, "ab ⟦xy⟧".len()));
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("b ⟦x");
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(h.app.doc.selection(), Some(whole), "find: the note whole");
        press(&mut h, KeyCode::F(3), KeyModifiers::NONE);
        let second = "ab ⟦xy⟧ cd a".len();
        assert_eq!(h.app.doc.selection(), Some((Pos::new(0, second), Pos::new(0, h.app.doc.lines[0].len()))), "F3: the next, whole");
    }

    #[test]
    fn a_mascot_frame_past_due_redraws() {
        let mut h = Harness::new("x", 40, 8);
        assert!(!h.app.timed());
        h.app.mascot_next = Some(Instant::now() - Duration::from_millis(1));
        assert!(h.app.timed(), "else the deadline stays in the past and the loop spins");
        h.frame();
        assert_eq!(h.app.mascot_next, None, "a frame sets the next");
    }

    #[test]
    fn setting_up_the_extras_wakes_the_loop_rather_than_it_polling() {
        let mut h = Harness::new("x", 60, 16);
        h.app.extras = Some(Offer { items: vec![Extra::Mascot], ticked: vec![true], current: 0, closes: None });
        h.app.extras_work = Some(Arc::new(Mutex::new(Work { total: 3, ..Work::default() })));
        assert!(h.app.next_deadline() > Instant::now() + Duration::from_secs(1));
    }

    #[test]
    fn the_plugins_version_is_read_again_only_when_its_manifest_changes() {
        let root = std::env::temp_dir().join(format!("draft-editor-manifest-{}", std::process::id()));
        let skill = root.join("skills/draft-beside");
        fs::create_dir_all(&skill).unwrap();
        fs::create_dir_all(root.join(".claude-plugin")).unwrap();
        let manifest = root.join(".claude-plugin/plugin.json");
        fs::write(&manifest, r#"{"version": "9.9.9"}"#).unwrap();
        let mut h = Harness::new("x", 60, 16);
        h.app.check_version_in(&skill);
        assert!(matches!(&h.app.update, Some(Update::Ask { version, .. }) if version == "9.9.9"));
        h.app.update = None;
        let when = mtime(&manifest).unwrap();
        let set_time = |t: SystemTime| fs::File::options().write(true).open(&manifest).unwrap().set_modified(t).unwrap();
        fs::write(&manifest, r#"{"version": "9.9.8"}"#).unwrap();
        set_time(when);
        h.app.check_version_in(&skill);
        assert!(h.app.update.is_none(), "its time unchanged: not read");
        set_time(when + Duration::from_secs(10));
        h.app.check_version_in(&skill);
        assert!(matches!(&h.app.update, Some(Update::Ask { version, .. }) if version == "9.9.8"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn up_and_down_go_through_a_wrapped_line_row_by_row() {
        let long = "word ".repeat(12);
        let mut h = Harness::new(&format!("short\n{}\nend", long.trim_end()), 40, 10);
        h.app.doc.cursor = Pos::new(0, 2);
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(1, 2));
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        let second = h.app.doc.cursor;
        assert!(second.line == 1 && second.col > 30, "its second row: {second:?}");
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(2, 2));
        press(&mut h, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, second, "back up onto its last row");
        press(&mut h, KeyCode::Up, KeyModifiers::NONE);
        press(&mut h, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 2));
    }

    #[test]
    fn a_batch_of_keys_is_analysed_once_when_its_rows_are_needed() {
        let mut h = Harness::new("one\ntwo", 40, 8);
        let analysed = h.app.an_version;
        for c in "abc".chars() {
            key_only(&mut h, KeyCode::Char(c), KeyModifiers::NONE);
        }
        assert_eq!(h.app.an_version, analysed, "typing alone analyses nothing");
        h.frame();
        assert_eq!(h.app.an_version, h.app.doc.version);
    }

    #[test]
    fn the_hook_reads_the_draft_each_request_names() {
        let name = "slack #x (release notes)";
        let at = Some(("line 3:5-12".to_string(), "a \"quoted\" bit".to_string()));
        let diff = Some(("4".to_string(), format!(".{name}.diff")));
        for msg in [
            request_message(name, at.clone(), None, "shorter?"),
            request_message(name, at, diff.clone(), "shorter?"),
            request_message(name, None, None, "tone it \"down\""),
            request_message(name, None, diff, "ok?"),
        ] {
            assert_eq!(crate::hook::requested(&msg), Some(name), "{msg}");
        }
        let mut h = Harness::new("one\n", 40, 10);
        let name = h.app.name();
        h.typ("X");
        assert_eq!(crate::hook::requested(&h.app.saved_message()), Some(name.as_str()), "with changes");
        assert_eq!(crate::hook::requested(&h.app.saved_message()), Some(name.as_str()), "without");
        let _ = fs::remove_file(h.path.with_file_name(format!(".{name}.diff")));
    }

    #[test]
    fn the_find_box_follows_an_agent_edit_that_shortens_the_draft() {
        let mut h = Harness::new("one\ntwo\nthree three three\n", 40, 10);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("three");
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        fs::write(&h.path, "one\n").unwrap();
        h.app.poll_disk();
        assert_eq!(h.app.find.as_ref().map(|f| (f.current, f.count)), Some((None, (0, 0))), "its matches are gone");
        h.frame();
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(h.app.doc.selection(), None);
        h.typ("x");
        assert_eq!(h.app.doc.text(), "xone\n");

        let mut h = Harness::new("one\ntwo\nthree three three\n", 40, 10);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("three");
        press(&mut h, KeyCode::Down, KeyModifiers::NONE);
        fs::write(&h.path, "three three three\n").unwrap();
        h.app.poll_disk();
        let col = "three ".len();
        assert_eq!(h.app.find.as_ref().map(|f| (f.current, f.count)), Some((Some((Pos::new(0, col), Pos::new(0, col + 5))), (2, 3))), "the current match moved up with its line");
        press(&mut h, KeyCode::F(3), KeyModifiers::NONE);
        press(&mut h, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(h.app.doc.selected_text().as_deref(), Some("three"));
        assert_eq!(h.app.doc.selection().map(|s| s.0), Some(Pos::new(0, 2 * col)), "F3 went on from there");

        let mut h = Harness::new("one\ntwo\nthree\n", 40, 10);
        h.app.doc.cursor = Pos::new(2, 2);
        press(&mut h, KeyCode::Char('f'), KeyModifiers::CONTROL);
        h.typ("zzz");
        fs::write(&h.path, "three\n").unwrap();
        h.app.poll_disk();
        press(&mut h, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(h.app.doc.cursor, Pos::new(0, 2), "Esc goes back to where find opened, on its text");
    }

    #[test]
    fn a_blocks_sideways_scroll_moves_with_lines_the_agent_adds_above_it() {
        let text = format!("top\n```\n{}\n```\nafter\n", "a".repeat(100));
        let mut h = Harness::new(&text, 40, 12);
        h.app.set_hscroll(1, 60);
        fs::write(&h.path, format!("new\nlines\n{text}")).unwrap();
        h.app.poll_disk();
        h.frame();
        assert_eq!(h.app.hscroll, HashMap::from([(3, 60)]), "kept by the block's first line where it went");
        fs::write(&h.path, format!("lines\n{text}")).unwrap();
        h.app.poll_disk();
        h.frame();
        assert_eq!(h.app.hscroll, HashMap::from([(2, 60)]));
    }

}
