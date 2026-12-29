// The agent on the other side of the draft (Claude Code, Codex, any agent
// herdr recognises): who it is, what it's doing, and sending it requests,
// all through herdr (herdr.rs).
use crate::herdr::{AgentInfo, Herdr};
use ratatui::style::Color;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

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

/// How long the watcher waits before asking again while herdr or the agent
/// is unavailable
const WATCH_RETRY: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(2) };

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
    Sent { code: i32, err: String, at: SystemTime },
}

/// What became of a message `send` queued, by the id it gave it
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sent {
    /// It reached the agent; when the send returned
    Delivered(u64, SystemTime),
    /// It was given up on
    Dropped(u64),
}

/// Something the editor should tell the user, in the agent's box
pub struct Notice {
    pub text: String,
    pub secs: u64,
}

pub struct Agent {
    pub pane: String,
    herdr: Herdr,
    profiles: Value,
    pub kind: String,
    pub profile: Profile,
    pub status: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// The process id of the watcher's running `herdr agent wait`
    watcher: Arc<Mutex<Option<u32>>>,
    stopped: Arc<AtomicBool>,
    waker: WakerSlot,
    /// The messages yet to go out, by id, the one being sent first
    pending: VecDeque<(u64, String)>,
    next_id: u64,
    sending: bool,
    retries: u32,
    retry_at: Option<Instant>,
    /// Messages dropped since the last one that went out
    failed: usize,
    /// Following the agent from this draft's request until it finishes, so
    /// work on requests from elsewhere doesn't show here
    awaiting: bool,
    seen_busy: bool,
    awaiting_since: Instant,
    pub work_start: Instant,
    pub notices: Vec<Notice>,
    /// What became of the messages sent, in order, for the editor to take
    pub sent: Vec<Sent>,
}

impl Agent {
    pub fn new(pane: String, kind: String) -> Self {
        Agent::with(pane, kind, Herdr::default())
    }

    pub fn with(pane: String, kind: String, herdr: Herdr) -> Self {
        let profiles = serde_json::from_str(crate::assets::AGENTS).unwrap_or(Value::Null);
        let (tx, rx) = channel();
        let profile = profile(&profiles, &kind);
        Agent {
            pane,
            herdr,
            profiles,
            kind,
            profile,
            status: String::new(),
            tx,
            rx,
            watcher: Arc::new(Mutex::new(None)),
            stopped: Arc::new(AtomicBool::new(false)),
            waker: Arc::new(Mutex::new(None)),
            pending: VecDeque::new(),
            next_id: 0,
            sending: false,
            retries: 0,
            retry_at: None,
            failed: 0,
            awaiting: false,
            seen_busy: false,
            awaiting_since: Instant::now(),
            work_start: Instant::now(),
            notices: Vec::new(),
            sent: Vec::new(),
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

    /// Streams the agent's status, one line now and one per change (idle,
    /// working, blocked, done, unknown); before the first, and whenever
    /// another kind of agent takes over the pane, a line "agent <kind>".
    /// Each `herdr agent wait` returns as soon as the status is any other
    /// than the last one sent, at once the first time. Keeps retrying while
    /// the agent or herdr is unavailable.
    pub fn watch(&self) {
        if !self.linked() {
            return;
        }
        let (herdr, pane, tx, waker) = (self.herdr.clone(), self.pane.clone(), self.tx.clone(), self.waker.clone());
        let (slot, stopped) = (self.watcher.clone(), self.stopped.clone());
        thread::spawn(move || {
            let (mut last, mut last_kind) = (String::new(), String::new());
            while !stopped.load(Ordering::SeqCst) {
                let until: Vec<&str> = ["idle", "working", "blocked", "done", "unknown"].into_iter().filter(|s| *s != last).collect();
                let child = herdr.agent_wait_command(&pane, &until).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
                let Ok(child) = child else {
                    thread::sleep(WATCH_RETRY);
                    continue;
                };
                *slot.lock().unwrap() = Some(child.id());
                let out = child.wait_with_output();
                *slot.lock().unwrap() = None;
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let info = out.ok().and_then(|o| crate::herdr::reply(o.status.success(), &o.stdout, &o.stderr).ok());
                let Some(info) = info.as_ref().and_then(AgentInfo::from_reply).filter(|i| !i.status.is_empty()) else {
                    thread::sleep(WATCH_RETRY);
                    continue;
                };
                let mut lines = Vec::new();
                if let Some(kind) = info.kind.filter(|k| *k != last_kind) {
                    lines.push(format!("agent {kind}"));
                    last_kind = kind;
                }
                if info.status != last {
                    lines.push(info.status.clone());
                    last = info.status;
                } else {
                    thread::sleep(Duration::from_millis(200));
                }
                for l in lines {
                    if tx.send(Msg::Line(l)).is_err() {
                        return;
                    }
                    wake(&waker);
                }
            }
        });
    }

    /// Stops the watcher and its `herdr agent wait`
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(pid) = self.watcher.lock().unwrap().take() {
            if let Ok(pid) = libc::pid_t::try_from(pid) {
                // SAFETY: ends the watcher's own child process
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
        }
    }

    /// Queues a message; its id, which `sent` later reports on. None when
    /// no agent is linked, so it never goes out.
    pub fn send(&mut self, msg: String) -> Option<u64> {
        if !self.linked() {
            self.notice("Not linked to an agent pane", 4);
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pending.push_back((id, msg));
        if self.pending.len() == 1 && !self.sending {
            self.retries = 0;
            self.failed = 0;
            self.flush();
        }
        Some(id)
    }

    /// Sends a message at once, waiting for it, past any queued: the last
    /// one, as the editor ends. One that can't go now is dropped.
    pub fn send_now(&self, msg: &str) -> bool {
        self.herdr.send(&self.pane, &self.profile.name, msg).is_ok()
    }

    fn flush(&mut self) {
        let Some((_, msg)) = self.pending.front().cloned() else { return };
        self.sending = true;
        self.retry_at = None;
        // followed from before the prompt goes out: the watcher can report
        // "working" before the send returns
        self.awaiting = true;
        self.seen_busy = false;
        self.awaiting_since = Instant::now();
        self.work_start = Instant::now();
        let (herdr, pane, tx, waker) = (self.herdr.clone(), self.pane.clone(), self.tx.clone(), self.waker.clone());
        let name = self.profile.name.clone();
        thread::spawn(move || {
            let msg = match herdr.send(&pane, &name, &msg) {
                Ok(()) => Msg::Sent { code: 0, err: String::new(), at: SystemTime::now() },
                Err((code, err)) => Msg::Sent { code, err, at: SystemTime::now() },
            };
            let _ = tx.send(msg);
            wake(&waker);
        });
    }

    fn notice(&mut self, text: &str, secs: u64) {
        self.notices.push(Notice { text: text.to_string(), secs });
    }

    fn set_kind(&mut self, kind: &str) {
        if crate::herdr::valid_kind(kind) && kind != self.kind {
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

    fn on_sent(&mut self, code: i32, err: &str, at: SystemTime) {
        self.sending = false;
        if code == 0 {
            if let Some((id, _)) = self.pending.pop_front() {
                self.sent.push(Sent::Delivered(id, at));
            }
            self.retries = 0;
            self.failed = 0;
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
        // only this message is dropped: the next ones are tried in turn
        if let Some((id, _)) = self.pending.pop_front() {
            self.sent.push(Sent::Dropped(id));
        }
        self.retries = 0;
        self.failed += 1;
        let msg: String = err.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(61).collect();
        let what = if self.failed == 1 { "Not sent".to_string() } else { format!("{} not sent", self.failed) };
        self.notice(&format!("✗ {what}: {msg}"), 8);
        self.flush();
    }

    /// Takes in the watcher's lines and the sends' results; true when
    /// anything changed
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Line(l) => self.on_line(&l),
                Msg::Sent { code, err, at } => self.on_sent(code, &err, at),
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
        Agent::with("w1:p1".into(), "claude".into(), crate::herdr::tests::fake().0)
    }

    /// Messages queued as if `send` had, the first one on its way
    fn queue(a: &mut Agent, msgs: &[&str]) {
        for m in msgs {
            a.pending.push_back((a.next_id, m.to_string()));
            a.next_id += 1;
        }
        a.sending = true;
    }

    fn queued(a: &Agent) -> Vec<&str> {
        a.pending.iter().map(|(_, m)| m.as_str()).collect()
    }

    const NOW: SystemTime = SystemTime::UNIX_EPOCH;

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
        queue(&mut a, &["x"]);
        a.on_sent(3, "", NOW);
        assert_eq!(a.pending.len(), 1, "kept for a retry");
        assert!(a.retry_at.is_some());
        assert!(a.notices[0].text.contains("waiting on a prompt"));
        a.sending = true;
        a.on_sent(5, "agent_not_found: no agent in pane w1:p1\n", NOW);
        assert!(a.pending.is_empty());
        assert!(a.notices.last().unwrap().text.starts_with("✗ Not sent: agent_not_found"));
    }

    /// Takes in the watcher's lines until the agent is as wanted, for at
    /// most two seconds
    fn until(a: &mut Agent, what: &str, done: impl Fn(&Agent) -> bool) {
        let start = Instant::now();
        while !done(a) {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}: still {} {}", a.kind, a.status);
            a.poll();
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_watcher_follows_the_agent_and_retries_while_herdr_or_it_is_away() {
        let (_, dir) = crate::herdr::tests::fake();
        // herdr's program isn't there at first
        let bin = dir.join("herdr");
        let herdr = Herdr::with(bin.to_string_lossy(), vec![("FAKE_HERDR_DIR".into(), dir.to_string_lossy().into())]);
        let mut a = Agent::with("w1:p1".into(), String::new(), herdr);
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = wakes.clone();
        a.set_waker(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
        a.watch();
        thread::sleep(WATCH_RETRY * 3);
        assert!(!a.poll() && a.status.is_empty());
        let calls = || std::fs::read_to_string(dir.join("calls")).unwrap_or_default().lines().filter(|l| l.starts_with("agent wait w1:p1")).count();
        assert_eq!(calls(), 0);

        // herdr, but no agent in the pane yet: asked again and again
        std::os::unix::fs::symlink(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fake-herdr/herdr"), &bin).unwrap();
        let start = Instant::now();
        while calls() < 2 {
            assert!(start.elapsed() < Duration::from_secs(10), "retried");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!a.poll() && a.status.is_empty());

        std::fs::write(dir.join("agent"), "claude idle\n").unwrap();
        until(&mut a, "an agent turns up", |a| a.kind == "claude" && a.status == "idle");
        assert_eq!(a.profile.name, "Claude");
        assert!(wakes.load(Ordering::SeqCst) >= 2, "woken for its kind and its status");
        let wait = std::fs::read_to_string(dir.join("calls")).unwrap().lines().rev().find(|l| l.starts_with("agent wait")).unwrap().to_string();
        assert!(!wait.contains("--until idle"), "waits for a change from idle: {wait}");

        std::fs::write(dir.join("agent"), "claude working\n").unwrap();
        until(&mut a, "its status changes", |a| a.status == "working");
        std::fs::write(dir.join("agent"), "codex idle\n").unwrap();
        until(&mut a, "another kind takes over", |a| a.kind == "codex" && a.status == "idle");
        assert_eq!(a.profile.name, "Codex");
        a.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_send_drops_only_its_message_and_counts_the_ones_dropped() {
        let mut a = agent();
        queue(&mut a, &["a", "b", "c"]);
        a.on_sent(5, "agent_not_found: no agent in pane w1:p1", NOW);
        assert_eq!(queued(&a), ["b", "c"], "the rest still go out");
        assert!(a.sending, "the next one is on its way");
        assert_eq!(a.notices.last().unwrap().text, "✗ Not sent: agent_not_found: no agent in pane w1:p1");
        a.on_sent(5, "agent_not_found: no agent in pane w1:p1", NOW);
        assert_eq!(queued(&a), ["c"]);
        assert!(a.notices.last().unwrap().text.starts_with("✗ 2 not sent: "));
        a.on_sent(0, "", NOW);
        assert!(a.pending.is_empty());
        assert_eq!(a.failed, 0);
        assert_eq!(a.sent, [Sent::Dropped(0), Sent::Dropped(1), Sent::Delivered(2, NOW)], "each one's fate, by its id");
    }

    #[test]
    fn a_message_that_went_out_gives_the_next_one_its_full_retries() {
        let mut a = agent();
        queue(&mut a, &["a", "b"]);
        a.on_sent(4, "", NOW);
        assert_eq!(a.retries, 1);
        a.sending = true;
        a.on_sent(0, "", NOW);
        assert_eq!((a.retries, a.pending.len()), (0, 1), "the retries start over for the next");
        a.on_sent(3, "", NOW);
        let resend: Vec<_> = a.notices.iter().filter(|n| n.text.ends_with("will resend")).collect();
        assert_eq!(resend.len(), 2, "the next one's wait is told too");
    }

    #[test]
    fn each_message_sent_gets_its_own_id_and_none_goes_out_unlinked() {
        let mut a = Agent::with(String::new(), "claude".into(), crate::herdr::tests::fake().0);
        assert_eq!(a.send("x".into()), None);
        let mut a = agent();
        a.sending = true;
        assert_eq!((a.send("a".into()), a.send("b".into())), (Some(0), Some(1)));
        assert_eq!(queued(&a), ["a", "b"]);
    }

    #[test]
    fn the_reply_file_sits_next_to_the_draft() {
        assert_eq!(reply_path(Path::new("/d/slack #x (gist).md")), PathBuf::from("/d/.slack #x (gist).reply"));
    }
}
