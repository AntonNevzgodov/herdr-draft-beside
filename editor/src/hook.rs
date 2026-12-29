// `draft-editor hook prompt|stop`: the plugin's hook (hooks/hooks.json),
// with the hook event's JSON on stdin. It shows the agent's chat reply to
// every [draft] request in the editor that sent it. UserPromptSubmit
// records the draft a request names; Stop writes the agent's last message
// to that draft's .<name>.reply, which its editor shows. When there's no
// message, or no running editor or more than one could have that draft,
// Stop sends the agent back once to write the reply file itself.
//
// Claude Code and Codex run it alike: both send these events with the same
// fields (Stop's last_assistant_message among them) and set
// CLAUDE_PLUGIN_DATA.
use crate::editors::{self, Entry};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Where the requests awaiting a reply are kept, one file per session.
/// hooks/draft-reply.sh looks in the same folder.
pub fn pending_dir() -> PathBuf {
    let var = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
    let base = var("CLAUDE_PLUGIN_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(var("TMPDIR").unwrap_or_else(|| "/tmp".into())).join("draft-beside"));
    base.join("pending")
}

/// The draft a request from the editor names: the first line of
/// `[draft] saved|ask|note "<name>"…`. A name never holds a `"`
/// (`draft-editor open` refuses such a file).
pub fn requested(prompt: &str) -> Option<&str> {
    let first = prompt.lines().next()?;
    let rest = first.strip_prefix("[draft] ")?;
    let rest = ["saved \"", "ask \"", "note \""].iter().find_map(|p| rest.strip_prefix(p))?;
    let name = &rest[..rest.find('"')?];
    (!name.is_empty()).then_some(name)
}

/// The draft a closing message from the editor names:
/// `[draft] killed|closed "<name>"…`. Its editor is gone, so a reply to an
/// earlier request has nowhere to show.
pub fn closed(prompt: &str) -> Option<&str> {
    let rest = prompt.lines().next()?.strip_prefix("[draft] ")?;
    let rest = ["killed \"", "closed \""].iter().find_map(|p| rest.strip_prefix(p))?;
    let name = &rest[..rest.find('"')?];
    (!name.is_empty()).then_some(name)
}

fn names(state: &Path) -> Vec<String> {
    fs::read_to_string(state).map(|s| s.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// The reply files of the running editors with this draft that are surely
/// this agent's: those beside its pane, else the only one. Otherwise Err with the reply files it could be, none when no editor
/// has the draft.
fn reply_files(editors: &[Entry], name: &str, agent_pane: Option<&str>) -> Result<Vec<PathBuf>, Vec<PathBuf>> {
    fn files<'a>(found: impl Iterator<Item = &'a Entry>) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = found.map(|e| crate::agent::reply_path(&e.draft)).collect();
        files.sort();
        files.dedup();
        files
    }
    let found: Vec<&Entry> = editors.iter().filter(|e| e.draft.file_stem().and_then(|s| s.to_str()) == Some(name)).collect();
    let all = files(found.iter().copied());
    // a pane matching none still takes the one editor there is: under
    // Codex's shared daemon the hook's pane can be another one's
    let mine = agent_pane.map(|p| files(found.iter().copied().filter(|e| e.agent == p))).unwrap_or_default();
    let mine = if mine.is_empty() && all.len() == 1 { all.clone() } else { mine };
    if mine.is_empty() {
        Err(all)
    } else {
        Ok(mine)
    }
}

/// Writes the reply whole, then renames it into place: the editor, which
/// acts on each change of the file, never sees it half written
fn write_reply(file: &Path, text: &str) -> std::io::Result<()> {
    let name = file.file_name().and_then(|s| s.to_str()).unwrap_or("reply");
    let tmp = file.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, file)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Handles one hook event; what to print, if anything. `data` is the
/// editor's data folder, holding the running editors; `agent_pane` the
/// pane the agent runs in, as far as its environment says.
pub fn handle(event: &str, input: &str, dir: &Path, data: &Path, agent_pane: Option<&str>) -> Option<String> {
    // the stop hook runs in every session; leave at once when nothing waits
    if event != "prompt" && fs::read_dir(dir).map_or(true, |mut d| d.next().is_none()) {
        return None;
    }
    let input: Value = serde_json::from_str(input).ok()?;
    let session = input["session_id"].as_str().filter(|s| !s.is_empty() && !s.contains('/'))?;
    let state = dir.join(session);
    match event {
        "prompt" => {
            let prompt = input["prompt"].as_str()?;
            if let Some(name) = closed(prompt) {
                let left: Vec<String> = names(&state).into_iter().filter(|n| n != name).collect();
                let _ = if left.is_empty() { fs::remove_file(&state) } else { fs::write(&state, left.join("\n") + "\n") };
                return None;
            }
            let name = requested(prompt)?;
            fs::create_dir_all(dir).ok()?;
            // sessions that ended mid-request leave their file behind
            for e in fs::read_dir(dir).ok()?.flatten() {
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
                if old.is_some_and(|d| d > Duration::from_secs(24 * 3600)) {
                    let _ = fs::remove_file(e.path());
                }
            }
            let mut all = names(&state);
            if !all.iter().any(|n| n == name) {
                all.push(name.to_string());
                fs::write(&state, all.join("\n") + "\n").ok()?;
            }
            None
        }
        "stop" => {
            let all = names(&state);
            if all.is_empty() {
                return None;
            }
            let _ = fs::remove_file(&state);
            if input["stop_hook_active"] == true {
                return None;
            }
            let message = input["last_assistant_message"].as_str().map(str::trim).filter(|m| !m.is_empty());
            // an editor killed with its pane leaves its entry behind
            let running: Vec<Entry> = editors::list(data).into_iter().filter(|e| editors::alive(e.pid)).collect();
            let mut missing = Vec::new();
            for name in &all {
                let shown = |f: &[PathBuf], sep: &str| f.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(sep);
                match reply_files(&running, name, agent_pane) {
                    Ok(files) => {
                        if !message.is_some_and(|m| files.iter().all(|f| write_reply(f, &format!("{m}\n")).is_ok())) {
                            missing.push(shown(&files, " and "));
                        }
                    }
                    Err(files) if files.is_empty() => missing.push(format!(".{name}.reply next to the draft \"{name}\"")),
                    Err(files) => missing.push(format!("whichever of {} sits next to the draft \"{name}\" you're working on", shown(&files, " or "))),
                }
            }
            if missing.is_empty() {
                return None;
            }
            let reason = format!(
                "The editor couldn't show your reply to its draft request. Write your one-to-three-line reply to {}, then finish.",
                missing.join(", and ")
            );
            Some(json!({"decision": "block", "reason": reason}).to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Session {
        dir: PathBuf,
        /// Processes standing in for the running editors
        editors: std::cell::RefCell<Vec<std::process::Child>>,
    }

    impl Session {
        fn new(name: &str) -> Session {
            let dir = std::env::temp_dir().join(format!("draft-editor-hook-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("drafts")).unwrap();
            Session { dir, editors: Default::default() }
        }
        fn pending(&self) -> PathBuf {
            self.dir.join("pending")
        }
        fn data(&self) -> PathBuf {
            self.dir.join("data")
        }
        /// A draft open in a running editor beside the agent's pane
        fn open(&self, name: &str, agent: &str) -> PathBuf {
            let child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
            let pid = child.id();
            self.editors.borrow_mut().push(child);
            self.record(name, pid, agent)
        }
        /// A draft recorded for an editor, running or not
        fn record(&self, name: &str, pid: u32, agent: &str) -> PathBuf {
            let folder = self.dir.join("drafts").join(pid.to_string());
            fs::create_dir_all(&folder).unwrap();
            let draft = folder.join(format!("{name}.md"));
            fs::write(&draft, "---\ndestination: text\n---\n").unwrap();
            editors::register(&self.data(), &Entry { pid, draft: draft.clone(), pane: format!("w1:e{pid}"), agent: agent.into() }).unwrap();
            draft
        }
        fn prompt(&self, p: &str) {
            assert_eq!(handle("prompt", &json!({"session_id": "s1", "prompt": p}).to_string(), &self.pending(), &self.data(), None), None);
        }
        fn stop_with(&self, input: Value, pane: Option<&str>) -> Option<Value> {
            handle("stop", &input.to_string(), &self.pending(), &self.data(), pane).map(|o| serde_json::from_str(&o).unwrap())
        }
        fn stop(&self, active: bool) -> Option<Value> {
            self.stop_with(json!({"session_id": "s1", "stop_hook_active": active}), None)
        }
        fn reply(&self, message: &str, pane: Option<&str>) -> Option<Value> {
            self.stop_with(json!({"session_id": "s1", "stop_hook_active": false, "last_assistant_message": message}), pane)
        }
        fn reason(&self) -> String {
            self.stop(false).map(|o| o["reason"].as_str().unwrap().to_string()).unwrap_or_default()
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            for c in self.editors.borrow_mut().iter_mut() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn the_agents_last_message_becomes_the_drafts_reply() {
        let s = Session::new("reply");
        let draft = s.open("release-notes", "w1:p1");
        s.prompt("[draft] saved \"release-notes\": lines 3 changed (diff in .release-notes.diff)");
        assert_eq!(s.reply("\n  Tightened the intro.\nCut the last line.  \n", None), None, "not sent back");
        assert_eq!(read(&crate::agent::reply_path(&draft)), "Tightened the intro.\nCut the last line.\n");
        fs::remove_file(crate::agent::reply_path(&draft)).unwrap();
        assert_eq!(s.reply("Again.", None), None, "the request was answered");
        assert!(!crate::agent::reply_path(&draft).exists());
    }

    #[test]
    fn every_draft_asked_about_gets_the_reply() {
        let s = Session::new("several");
        let a = s.open("text-a", "w1:p1");
        let b = s.open("text-b", "w1:p1");
        let c = s.open("text-c", "w1:p1");
        s.prompt("[draft] note \"text-a\": shorter");
        s.prompt("[draft] ask \"text-b\" line 1:1-3 («Hi»): warmer?");
        assert_eq!(s.reply("Done.", None), None);
        assert_eq!((read(&crate::agent::reply_path(&a)), read(&crate::agent::reply_path(&b))), ("Done.\n".into(), "Done.\n".into()));
        assert!(!crate::agent::reply_path(&c).exists(), "a draft not asked about");
    }

    #[test]
    fn a_draft_open_beside_two_agents_gets_the_reply_beside_this_one() {
        let s = Session::new("agents");
        let mine = s.open("notes", "w1:p1");
        let theirs = s.open("notes", "w2:p1");
        let (mine, theirs) = (crate::agent::reply_path(&mine), crate::agent::reply_path(&theirs));
        s.prompt("[draft] saved \"notes\"");
        assert_eq!(s.reply("Mine.", Some("w1:p1")), None);
        assert_eq!(read(&mine), "Mine.\n");
        assert!(!theirs.exists());
        let tmp: Vec<_> = fs::read_dir(mine.parent().unwrap()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(tmp.is_empty(), "written through a file renamed into place, none left over");
        // which one is this agent's isn't sure: an agent pane the
        // environment gets wrong (Codex's daemon) matches none, and without
        // a pane either could be
        fs::remove_file(&mine).unwrap();
        let (a, b) = if mine < theirs { (&mine, &theirs) } else { (&theirs, &mine) };
        for pane in [Some("w9:p9"), None] {
            s.prompt("[draft] saved \"notes\"");
            let out = s.reply("Which?", pane).unwrap();
            let reason = out["reason"].as_str().unwrap();
            assert!(reason.contains(&format!("whichever of {} or {} sits", a.display(), b.display())), "{pane:?}: {reason}");
            assert!(!mine.exists() && !theirs.exists());
        }
    }

    #[test]
    fn the_only_editor_with_the_draft_gets_the_reply_whatever_the_pane() {
        let s = Session::new("nopane");
        let draft = crate::agent::reply_path(&s.open("notes", "w1:p1"));
        s.open("other", "w1:p1");
        s.prompt("[draft] saved \"notes\"");
        assert_eq!(s.reply("Done.", None), None);
        assert_eq!(read(&draft), "Done.\n");
        // a pane beside none of them, as under Codex's shared daemon
        s.prompt("[draft] saved \"notes\"");
        assert_eq!(s.reply("Elsewhere.", Some("w2:p1")), None);
        assert_eq!(read(&draft), "Elsewhere.\n");
    }

    #[test]
    fn an_editor_that_ended_doesnt_count() {
        let s = Session::new("ended");
        let mine = crate::agent::reply_path(&s.open("notes", "w1:p1"));
        // a pid no process has
        let ended = crate::agent::reply_path(&s.record("notes", 999_999, "w1:p1"));
        s.prompt("[draft] saved \"notes\"");
        assert_eq!(s.reply("Hi.", None), None, "the one running is the only one");
        assert_eq!(read(&mine), "Hi.\n");
        assert!(!ended.exists());
    }

    #[test]
    fn without_a_message_the_agent_is_sent_back_once_to_the_reply_file() {
        let s = Session::new("empty");
        let draft = s.open("notes", "w1:p1");
        s.prompt("[draft] saved \"notes\"");
        let out = s.reply("  \n", None).unwrap();
        assert_eq!(out["decision"], "block");
        let reason = out["reason"].as_str().unwrap();
        assert!(reason.contains(&crate::agent::reply_path(&draft).display().to_string()), "names the file: {reason}");
        assert_eq!(s.stop(true), None, "once it was sent back");
        assert_eq!(s.stop(false), None, "and on the next stop");
    }

    #[test]
    fn without_a_running_editor_the_agent_is_sent_back_once() {
        let s = Session::new("stop");
        s.prompt("[draft] saved \"slack #general (release notes)\"");
        let out = s.reply("Looks good.", None).unwrap();
        assert_eq!(out["decision"], "block");
        assert!(out["reason"].as_str().unwrap().contains(".slack #general (release notes).reply next to the draft \"slack #general (release notes)\""));
        assert_eq!(s.stop(true), None, "once it was sent back");
        assert_eq!(s.stop(false), None, "and on the next stop");
    }

    #[test]
    fn an_editor_whose_draft_is_gone_doesnt_count() {
        let s = Session::new("gone");
        let draft = s.open("notes", "w1:p1");
        fs::remove_file(&draft).unwrap();
        s.prompt("[draft] saved \"notes\"");
        assert_eq!(s.reply("Hi.", None).unwrap()["decision"], "block");
        assert!(!crate::agent::reply_path(&draft).exists());
    }

    #[test]
    fn a_closed_draft_awaits_no_reply() {
        let s = Session::new("closed");
        s.prompt("[draft] saved \"a\"");
        s.prompt("[draft] saved \"b\"");
        s.prompt("[draft] killed \"a\": the user closed its editor and deleted the draft and the files beside it; no reply needed");
        let r = s.reason();
        assert!(r.contains("the draft \"b\"") && !r.contains("the draft \"a\""), "{r}");
        s.prompt("[draft] saved \"c\"");
        s.prompt("[draft] closed \"c\": the user closed its editor and kept the draft; no reply needed");
        assert_eq!(s.reply("Noted.", None), None, "nothing left to answer");
    }

    #[test]
    fn messages_naming_a_diff_are_requests_too() {
        let s = Session::new("diff");
        s.prompt("[draft] saved \"text (a)\": lines 3-4 changed (diff in .text (a).diff)");
        s.prompt("[draft] saved \"text (b)\": no changes since your last look");
        s.prompt("[draft] note \"text (c)\" [lines 2 changed, diff in .text (c).diff]: shorter");
        let r = s.reason();
        for n in ["text (a)", "text (b)", "text (c)"] {
            assert!(r.contains(&format!("the draft \"{n}\"")), "{r}");
        }
    }

    #[test]
    fn other_prompts_and_sessions_change_nothing() {
        let s = Session::new("other");
        let draft = s.open("notes", "w1:p1");
        s.prompt("please look at the draft");
        assert_eq!(s.reply("Sure.", None), None, "without a request");
        assert!(!crate::agent::reply_path(&draft).exists());
        s.prompt("[draft] saved \"notes\"");
        let other = json!({"session_id": "s2", "stop_hook_active": false, "last_assistant_message": "Other."});
        assert_eq!(s.stop_with(other, None), None, "another session's stop");
        assert!(!crate::agent::reply_path(&draft).exists());
    }
}
