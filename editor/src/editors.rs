// The editors running on this machine, one file each in
// <data>/editors/<pid>: the draft it edits, its own pane and the agent's.
// The plugin's Stop hook finds a request's editor here to hand it the
// agent's reply, and `draft-editor close` the panes it closes.
//
// An editor removes its file when it ends, but one killed with its pane
// (`herdr pane close`) leaves it behind: readers skip a file whose draft is
// gone, and opening or closing a draft drops those whose editor has ended.
use crate::herdr::Herdr;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub pid: u32,
    /// The draft's absolute path
    pub draft: PathBuf,
    /// The editor's herdr pane, empty when it wasn't started by
    /// `draft-editor open`
    pub pane: String,
    /// The agent's herdr pane, empty when there's none
    pub agent: String,
}

fn dir(data: &Path) -> PathBuf {
    data.join("editors")
}

/// Records a running editor
pub fn register(data: &Path, e: &Entry) -> std::io::Result<()> {
    let d = dir(data);
    fs::create_dir_all(&d)?;
    let body = json!({"draft": e.draft, "pane": e.pane, "agent": e.agent}).to_string();
    // written whole, then renamed: a reader never sees half of it
    let tmp = d.join(format!(".{}.tmp", e.pid));
    fs::write(&tmp, body)?;
    fs::rename(tmp, d.join(e.pid.to_string()))
}

/// Forgets an editor
pub fn unregister(data: &Path, pid: u32) {
    let _ = fs::remove_file(dir(data).join(pid.to_string()));
}

/// Every recorded editor, its draft gone or not
fn all(data: &Path) -> Vec<Entry> {
    let Ok(rd) = fs::read_dir(dir(data)) else { return Vec::new() };
    rd.flatten()
        .filter_map(|f| {
            let pid: u32 = f.file_name().to_str()?.parse().ok()?;
            let v: Value = serde_json::from_str(&fs::read_to_string(f.path()).ok()?).ok()?;
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            Some(Entry { pid, draft: PathBuf::from(s("draft")), pane: s("pane"), agent: s("agent") })
        })
        .collect()
}

/// The recorded editors whose draft is still there
pub fn list(data: &Path) -> Vec<Entry> {
    all(data).into_iter().filter(|e| e.draft.is_file()).collect()
}

/// Whether a process is running: signal 0 reaches it, or it's there but
/// someone else's
pub fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only checks that the process exists
    (unsafe { libc::kill(pid, 0) } == 0) || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Drops the files of editors that have ended
pub fn prune(data: &Path) {
    for e in all(data) {
        if !alive(e.pid) {
            unregister(data, e.pid);
        }
    }
}

/// A path as the file system resolves it, for comparing two
fn resolved(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}

/// `draft-editor close`: closes the panes of the editors recorded for the
/// draft and forgets them, then deletes the files beside the draft
/// (.<name>.reply, .<name>.diff) and, with `delete`, the draft itself. Only
/// recorded panes are closed; one that's already gone is skipped.
pub fn close(h: &Herdr, data: &Path, draft: &Path, delete: bool, wait: Duration) -> Result<(), String> {
    let draft = std::path::absolute(draft).map_err(|e| e.to_string())?;
    let want = resolved(&draft);
    prune(data);
    let mine: Vec<Entry> = all(data).into_iter().filter(|e| resolved(&e.draft) == want).collect();
    for e in &mine {
        if !e.pane.is_empty() {
            let _ = h.run(&["pane", "close", &e.pane]);
        }
        unregister(data, e.pid);
    }
    // an editor saves as it ends: the files go once it has
    let started = Instant::now();
    while mine.iter().any(|e| alive(e.pid)) && started.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(50));
    }
    let name = draft.file_stem().and_then(|s| s.to_str()).unwrap_or("draft");
    for f in [format!(".{name}.reply"), format!(".{name}.diff")] {
        let _ = fs::remove_file(draft.with_file_name(f));
    }
    if delete {
        match fs::remove_file(&draft) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", draft.display())),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::herdr::tests::fake;

    /// A pid no process has
    const ENDED: u32 = 999_999;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("draft-editor-editors-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn entry(pid: u32, draft: &Path, pane: &str) -> Entry {
        Entry { pid, draft: draft.to_path_buf(), pane: pane.into(), agent: "w1:p1".into() }
    }

    #[test]
    fn editors_are_listed_while_their_draft_is_there() {
        let d = folder("list");
        let a = d.join("a.md");
        fs::write(&a, "").unwrap();
        register(&d, &entry(1, &a, "w1:p2")).unwrap();
        register(&d, &entry(2, &d.join("gone.md"), "w1:p3")).unwrap();
        assert_eq!(list(&d), vec![entry(1, &a, "w1:p2")]);
        unregister(&d, 1);
        assert_eq!(list(&d), vec![]);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn pruning_drops_only_editors_that_ended() {
        let d = folder("prune");
        let a = d.join("a.md");
        fs::write(&a, "").unwrap();
        register(&d, &entry(std::process::id(), &a, "w1:p2")).unwrap();
        register(&d, &entry(ENDED, &a, "w1:p3")).unwrap();
        prune(&d);
        assert_eq!(list(&d), vec![entry(std::process::id(), &a, "w1:p2")]);
        let _ = fs::remove_dir_all(d);
    }


    /// A process standing in for a running editor, for `secs` seconds; it
    /// ends with the test
    struct Editor(u32);

    impl Editor {
        fn run(secs: &str) -> Editor {
            let mut child = std::process::Command::new("sleep").arg(secs).spawn().unwrap();
            let pid = child.id();
            // reaped as it ends, so it counts as ended at once
            std::thread::spawn(move || child.wait());
            Editor(pid)
        }
    }

    impl Drop for Editor {
        fn drop(&mut self) {
            let _ = std::process::Command::new("kill").arg(self.0.to_string()).status();
        }
    }

    #[test]
    fn closing_a_draft_closes_its_recorded_panes_and_its_files() {
        let (h, herdr) = fake();
        let d = folder("close");
        let data = d.join("data");
        let draft = d.join("release-notes.md");
        let other = d.join("other.md");
        for f in [&draft, &other, &d.join(".release-notes.reply"), &d.join(".release-notes.diff"), &d.join(".other.reply")] {
            fs::write(f, "x").unwrap();
        }
        let (a, b, by_hand) = (Editor::run("30"), Editor::run("30"), Editor::run("30"));
        register(&data, &entry(a.0, &draft, "w1:p2")).unwrap();
        register(&data, &entry(b.0, &other, "w1:p3")).unwrap();
        // an editor started by hand has no pane of its own to close
        register(&data, &entry(by_hand.0, &draft, "")).unwrap();
        // one that ended took its pane with it
        register(&data, &entry(ENDED, &draft, "w1:p4")).unwrap();
        assert_eq!(close(&h, &data, &draft, false, Duration::ZERO), Ok(()));
        let calls = fs::read_to_string(herdr.join("calls")).unwrap();
        assert_eq!(calls.lines().collect::<Vec<_>>(), vec!["pane close w1:p2"], "only the draft's recorded pane");
        assert!(draft.exists() && !d.join(".release-notes.reply").exists() && !d.join(".release-notes.diff").exists());
        assert!(d.join(".other.reply").exists(), "another draft's files stay");
        assert_eq!(list(&data), vec![entry(b.0, &other, "w1:p3")]);
        assert_eq!(close(&h, &data, &draft, true, Duration::ZERO), Ok(()), "with no pane left");
        assert!(!draft.exists() && other.exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn the_draft_is_deleted_once_its_editor_has_ended() {
        let (h, _) = fake();
        let d = folder("ended");
        let data = d.join("data");
        let draft = d.join("a.md");
        fs::write(&draft, "x").unwrap();
        let e = Editor::run("0.3");
        register(&data, &entry(e.0, &draft, "w1:p2")).unwrap();
        let started = Instant::now();
        assert_eq!(close(&h, &data, &draft, true, Duration::from_secs(5)), Ok(()));
        assert!(started.elapsed() >= Duration::from_millis(200) && started.elapsed() < Duration::from_secs(4));
        assert!(!draft.exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_pane_already_gone_is_skipped() {
        let (h, herdr) = fake();
        fs::write(herdr.join("close"), "gone\n").unwrap();
        let d = folder("gone");
        let data = d.join("data");
        let draft = d.join("a.md");
        fs::write(&draft, "x").unwrap();
        let e = Editor::run("30");
        register(&data, &entry(e.0, &draft, "w1:p2")).unwrap();
        assert_eq!(close(&h, &data, &draft, true, Duration::ZERO), Ok(()));
        assert!(fs::read_to_string(herdr.join("calls")).unwrap().contains("pane close w1:p2"));
        assert!(!draft.exists() && all(&data).is_empty());
        let _ = fs::remove_dir_all(d);
    }
}
