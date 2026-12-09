// The agent on the other side of the draft (Claude Code, Codex, any agent
// herdr recognises): who it is, what it's doing, and sending it requests.
// All of it goes through the skill's scripts/bridge.sh, as the Neovim client
// does: `watch` streams the agent's status, `send` delivers a request.
use ratatui::style::Color;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub border: Color,
    pub text: Color,
    pub glyph: String,
    pub working: String,
    /// The first kitty image id of its mascot's sheets; none: no mascot
    pub mascot_image_id: Option<u32>,
}

fn hex(s: Option<&str>, fallback: Color) -> Color {
    let Some(s) = s.and_then(|s| s.strip_prefix('#')) else { return fallback };
    match u32::from_str_radix(s, 16) {
        Ok(v) if s.len() == 6 => Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => fallback,
    }
}

fn profile(profiles: &Value, kind: &str) -> Profile {
    let p = profiles.get(kind).or_else(|| profiles.get("default")).cloned().unwrap_or(Value::Null);
    let s = |k: &str| p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let name = s("name").map(str::to_string).unwrap_or_else(|| {
        let mut c = kind.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => "Agent".to_string(),
        }
    });
    Profile {
        name,
        border: hex(s("border"), Color::Rgb(0x9a, 0xa3, 0xb5)),
        text: hex(s("text"), Color::Rgb(0xc8, 0xcc, 0xd4)),
        glyph: s("glyph").unwrap_or("•").to_string(),
        working: s("working").unwrap_or("Working").to_string(),
        // a kind without a profile of its own has no mascot
        mascot_image_id: profiles.get(kind).and_then(|p| p.get("mascot_image_id")).and_then(Value::as_u64).map(|v| v as u32),
    }
}

/// Wakes the editor's loop when news arrives from a background thread
pub type Waker = Arc<dyn Fn() + Send + Sync>;
type WakerSlot = Arc<Mutex<Option<Waker>>>;

fn wake(slot: &WakerSlot) {
    let w = slot.lock().unwrap().clone();
    if let Some(w) = w {
        w();
    }
}

enum Msg {
    Line(String),
    Sent { code: i32, err: String },
}

/// Something the editor should tell the user, in the agent's box
pub struct Notice {
    pub text: String,
    pub secs: u64,
}

pub struct Agent {
    pub pane: String,
    root: PathBuf,
    profiles: Value,
    pub kind: String,
    pub profile: Profile,
    pub status: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    watcher: Arc<Mutex<Option<Child>>>,
    waker: WakerSlot,
    pending: VecDeque<String>,
    sending: bool,
    retries: u32,
    retry_at: Option<Instant>,
    /// Following the agent from this draft's request until it finishes, so
    /// work on requests from elsewhere doesn't show here
    awaiting: bool,
    seen_busy: bool,
    awaiting_since: Instant,
    pub work_start: Instant,
    pub notices: Vec<Notice>,
}

/// The skill's folder: DRAFT_ROOT, else found up from this program's own
/// path (editor/target/<profile>/ inside the plugin's repository)
pub fn skill_root() -> Option<PathBuf> {
    if let Ok(r) = std::env::var("DRAFT_ROOT") {
        if !r.is_empty() {
            return Some(PathBuf::from(r));
        }
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find_map(|dir| {
        let skill = dir.join("skills/draft-beside");
        skill.join("scripts/bridge.sh").is_file().then_some(skill)
    })
}

impl Agent {
    pub fn new(pane: String, kind: String, root: PathBuf) -> Self {
        let profiles = std::fs::read_to_string(root.join("assets/agents.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null);
        let (tx, rx) = channel();
        let profile = profile(&profiles, &kind);
        Agent {
            pane,
            root,
            profiles,
            kind,
            profile,
            status: String::new(),
            tx,
            rx,
            watcher: Arc::new(Mutex::new(None)),
            waker: Arc::new(Mutex::new(None)),
            pending: VecDeque::new(),
            sending: false,
            retries: 0,
            retry_at: None,
            awaiting: false,
            seen_busy: false,
            awaiting_since: Instant::now(),
            work_start: Instant::now(),
            notices: Vec::new(),
        }
    }

    pub fn set_waker(&self, w: Waker) {
        *self.waker.lock().unwrap() = Some(w);
    }

    /// When the agent's state next needs a look without news: a send's
    /// retry, or a request it hasn't picked up yet
    pub fn next_deadline(&self) -> Option<Instant> {
        let mut d = self.retry_at;
        if self.awaiting && !self.seen_busy && !self.sending {
            let at = self.awaiting_since + Duration::from_secs(10);
            let at = if at > Instant::now() { at } else { Instant::now() + Duration::from_secs(10) };
            d = Some(d.map_or(at, |d| d.min(at)));
        }
        d
    }

    pub fn linked(&self) -> bool {
        !self.pane.is_empty()
    }

    fn bridge(&self) -> PathBuf {
        self.root.join("scripts/bridge.sh")
    }

    /// Streams the agent's status from `bridge.sh watch`, restarting it if
    /// it stops
    pub fn watch(&self) {
        if !self.linked() {
            return;
        }
        let (bridge, pane, tx, slot) = (self.bridge(), self.pane.clone(), self.tx.clone(), self.watcher.clone());
        let waker = self.waker.clone();
        thread::spawn(move || loop {
            let child = Command::new("bash")
                .arg(&bridge)
                .args(["watch", &pane])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = child else { return };
            let out = child.stdout.take();
            *slot.lock().unwrap() = Some(child);
            if let Some(out) = out {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(Msg::Line(line.trim().to_string())).is_err() {
                        return;
                    }
                    wake(&waker);
                }
            }
            if slot.lock().unwrap().is_none() {
                return;
            }
            thread::sleep(Duration::from_secs(2));
        });
    }

    /// Stops the watcher (bridge.sh's TERM trap stops its herdr child)
    pub fn stop(&self) {
        if let Some(mut c) = self.watcher.lock().unwrap().take() {
            let _ = Command::new("kill").arg(c.id().to_string()).status();
            let _ = c.wait();
        }
    }

    pub fn send(&mut self, msg: String) {
        if !self.linked() {
            self.notice("Not linked to an agent pane", 4);
            return;
        }
        self.pending.push_back(msg);
        if self.pending.len() == 1 && !self.sending {
            self.retries = 0;
            self.flush();
        }
    }

    fn flush(&mut self) {
        let Some(msg) = self.pending.front().cloned() else { return };
        self.sending = true;
        self.retry_at = None;
        // followed from before the prompt goes out: the watcher can report
        // "working" before the send returns
        self.awaiting = true;
        self.seen_busy = false;
        self.awaiting_since = Instant::now();
        self.work_start = Instant::now();
        let (bridge, pane, tx, waker) = (self.bridge(), self.pane.clone(), self.tx.clone(), self.waker.clone());
        thread::spawn(move || {
            let out = Command::new("bash").arg(&bridge).args(["send", &pane, &msg]).output();
            let msg = match out {
                Ok(o) => Msg::Sent { code: o.status.code().unwrap_or(1), err: String::from_utf8_lossy(&o.stderr).into() },
                Err(e) => Msg::Sent { code: 1, err: e.to_string() },
            };
            let _ = tx.send(msg);
            wake(&waker);
        });
    }

    fn notice(&mut self, text: &str, secs: u64) {
        self.notices.push(Notice { text: text.to_string(), secs });
    }

    fn set_kind(&mut self, kind: &str) {
        let valid = kind.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && kind.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if valid && kind != self.kind {
            self.kind = kind.to_string();
            self.profile = profile(&self.profiles, kind);
        }
    }

    fn on_line(&mut self, line: &str) {
        if let Some(kind) = line.strip_prefix("agent ") {
            self.set_kind(kind.trim());
            return;
        }
        if line.is_empty() {
            return;
        }
        if self.awaiting && (line == "working" || line == "blocked") {
            self.seen_busy = true;
        } else if self.awaiting && self.seen_busy {
            self.awaiting = false;
        }
        self.status = line.to_string();
    }

    fn on_sent(&mut self, code: i32, err: &str) {
        self.sending = false;
        if code == 0 {
            self.pending.pop_front();
            self.flush();
            return;
        }
        self.awaiting = false;
        // 3: waiting on a prompt in its pane, 4: still starting; retried
        // every 3 s for 5 minutes
        if (code == 3 || code == 4) && self.retries < 100 {
            self.retries += 1;
            if self.retries == 1 {
                let why = if code == 3 { "is waiting on a prompt in its pane" } else { "is still starting" };
                let text = format!("{} {why}; will resend", self.profile.name);
                self.notice(&text, 5);
            }
            self.retry_at = Some(Instant::now() + Duration::from_secs(3));
            return;
        }
        self.pending.clear();
        let msg: String = err.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(61).collect();
        self.notice(&format!("✗ Not sent: {msg}"), 8);
    }

    /// Takes in the watcher's lines and the sends' results; true when
    /// anything changed
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Line(l) => self.on_line(&l),
                Msg::Sent { code, err } => self.on_sent(code, &err),
            }
        }
        if !self.sending && self.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.flush();
            changed = true;
        }
        // a request the agent never picks up stops being followed after
        // 10 s idle; while it's busy with something else it waits its turn
        if self.awaiting
            && !self.seen_busy
            && !self.sending
            && self.awaiting_since.elapsed() > Duration::from_secs(10)
            && self.status != "working"
            && self.status != "blocked"
        {
            self.awaiting = false;
            changed = true;
        }
        changed
    }

    /// Whether the agent is working on this draft's request
    pub fn working(&self) -> bool {
        self.awaiting && self.status == "working"
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The file the agent writes its reply to: .<draft name>.reply next to it
pub fn reply_path(draft: &Path) -> PathBuf {
    let name = draft.file_stem().and_then(|s| s.to_str()).unwrap_or("draft");
    draft.with_file_name(format!(".{name}.reply"))
}

/// The reply's lines, blank ones left out, at most 12
pub fn reply_lines(draft: &Path) -> Vec<String> {
    std::fs::read_to_string(reply_path(draft))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(12)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> Agent {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../skills/draft-beside");
        Agent::new("w1:p1".into(), "claude".into(), root)
    }

    #[test]
    fn the_profile_comes_from_the_skills_agents_json() {
        let a = agent();
        assert_eq!(a.profile.name, "Claude");
        assert_eq!(a.profile.glyph, "✻");
        assert_eq!(a.profile.border, Color::Rgb(0xd7, 0x77, 0x57));
        let mut a = a;
        a.on_line("agent codex");
        assert_eq!(a.profile.name, "Codex", "another agent taking over the pane");
        a.on_line("agent newbot");
        assert_eq!(a.profile.name, "Newbot", "an unknown kind: its own name, the default look");
    }

    #[test]
    fn a_request_is_followed_until_the_agent_finishes_it() {
        let mut a = agent();
        a.awaiting = true;
        a.on_line("idle");
        assert!(!a.working());
        a.on_line("working");
        assert!(a.working());
        a.on_line("idle");
        assert!(!a.working() && !a.awaiting, "done once it was busy and stopped");
    }

    #[test]
    fn a_busy_agent_is_retried_and_a_failure_is_told() {
        let mut a = agent();
        a.pending.push_back("x".into());
        a.sending = true;
        a.on_sent(3, "");
        assert_eq!(a.pending.len(), 1, "kept for a retry");
        assert!(a.retry_at.is_some());
        assert!(a.notices[0].text.contains("waiting on a prompt"));
        a.sending = true;
        a.on_sent(5, "agent_not_found: no agent in pane w1:p1\n");
        assert!(a.pending.is_empty());
        assert!(a.notices.last().unwrap().text.starts_with("✗ Not sent: agent_not_found"));
    }

    #[test]
    fn the_reply_file_sits_next_to_the_draft() {
        assert_eq!(reply_path(Path::new("/d/slack #x (gist).md")), PathBuf::from("/d/.slack #x (gist).reply"));
    }
}
