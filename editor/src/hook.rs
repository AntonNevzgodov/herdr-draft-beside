// `draft-editor hook prompt|tool|stop`: the plugin's hook (hooks/hooks.json),
// with the hook event's JSON on stdin. It makes sure every [draft] request
// from the editor gets a reply file before the agent stops. UserPromptSubmit
// records the draft a request names, PostToolUse clears it once a tool call
// writes that draft's .<name>.reply, and Stop sends the agent back once to
// write any reply still missing.
//
// Claude Code and Codex run it alike: both send these events with the same
// fields and set CLAUDE_PLUGIN_DATA. A tool call's input is matched as text,
// so a Write's file_path, a Codex apply_patch's patch and a shell command all
// count when they name the reply file.
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Where the requests awaiting a reply are kept, one file per session
pub fn pending_dir() -> PathBuf {
    let base = std::env::var("CLAUDE_PLUGIN_DATA")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("draft-beside"));
    base.join("pending")
}

/// The draft a request from the editor names: the first line of
/// `[draft] saved|ask|note "<name>"…`
fn requested(prompt: &str) -> Option<&str> {
    let first = prompt.lines().next()?;
    let rest = first.strip_prefix("[draft] ")?;
    let rest = ["saved \"", "ask \"", "note \""].iter().find_map(|p| rest.strip_prefix(p))?;
    let name = &rest[..rest.find('"')?];
    (!name.is_empty()).then_some(name)
}

fn names(state: &Path) -> Vec<String> {
    fs::read_to_string(state).map(|s| s.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// Handles one hook event; what to print, if anything
pub fn handle(event: &str, input: &str, dir: &Path) -> Option<String> {
    // tool and stop hooks run in every session; leave at once when nothing
    // waits
    if event != "prompt" && fs::read_dir(dir).map_or(true, |mut d| d.next().is_none()) {
        return None;
    }
    let input: Value = serde_json::from_str(input).ok()?;
    let session = input["session_id"].as_str().filter(|s| !s.is_empty() && !s.contains('/'))?;
    let state = dir.join(session);
    match event {
        "prompt" => {
            let name = requested(input["prompt"].as_str()?)?;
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
        "tool" => {
            let all = names(&state);
            if all.is_empty() {
                return None;
            }
            // backslashes dropped so shell-escaped paths in commands still match
            let written = input.get("tool_input").map(Value::to_string).unwrap_or_default().replace('\\', "");
            let keep: Vec<String> = all.into_iter().filter(|n| !written.contains(&format!(".{n}.reply"))).collect();
            if keep.is_empty() {
                let _ = fs::remove_file(&state);
            } else {
                let _ = fs::write(&state, keep.join("\n") + "\n");
            }
            None
        }
        "stop" => {
            let all = names(&state);
            if all.is_empty() {
                return None;
            }
            if input["stop_hook_active"] == true {
                let _ = fs::remove_file(&state);
                return None;
            }
            let names: Vec<String> = all.iter().map(|n| format!("\"{n}\"")).collect();
            let reason = format!(
                "No reply written yet for the draft request from the editor about {}. Write the one-to-three-line reply to .<name>.reply next to each draft, as the draft-beside skill describes, then finish.",
                names.join(", ")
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
    }

    impl Session {
        fn new(name: &str) -> Session {
            let dir = std::env::temp_dir().join(format!("draft-editor-hook-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Session { dir }
        }
        fn prompt(&self, p: &str) {
            assert_eq!(handle("prompt", &json!({"session_id": "s1", "prompt": p}).to_string(), &self.dir), None);
        }
        fn tool(&self, name: &str, input: Value) {
            handle("tool", &json!({"session_id": "s1", "tool_name": name, "tool_input": input}).to_string(), &self.dir);
        }
        fn stop(&self, active: bool) -> Option<Value> {
            handle("stop", &json!({"session_id": "s1", "stop_hook_active": active}).to_string(), &self.dir)
                .map(|o| serde_json::from_str(&o).unwrap())
        }
        fn reason(&self) -> String {
            self.stop(false).map(|o| o["reason"].as_str().unwrap().to_string()).unwrap_or_default()
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn stop_sends_the_agent_back_for_a_missing_reply_once() {
        let s = Session::new("stop");
        s.prompt("[draft] saved \"slack #general (release notes)\"");
        let out = s.stop(false).unwrap();
        assert_eq!(out["decision"], "block");
        assert!(out["reason"].as_str().unwrap().contains("\"slack #general (release notes)\""));
        assert_eq!(s.stop(true), None, "once it was sent back");
        assert_eq!(s.stop(false), None, "and on the next stop");
    }

    #[test]
    fn messages_naming_a_diff_are_requests_too() {
        let s = Session::new("diff");
        s.prompt("[draft] saved \"text (a)\": lines 3-4 changed (diff in .text (a).diff)");
        s.prompt("[draft] saved \"text (b)\": no changes since your last look");
        s.prompt("[draft] note \"text (c)\" [lines 2 changed, diff in .text (c).diff]: shorter");
        assert!(s.reason().contains("\"text (a)\", \"text (b)\", \"text (c)\""), "{}", s.reason());
    }

    #[test]
    fn a_write_of_the_reply_clears_it_whatever_the_tool() {
        let s = Session::new("tools");
        s.prompt("[draft] ask \"email @ann (hi)\" line 1:1-3 («Hi»): warmer?");
        s.tool("Write", json!({"file_path": "/tmp/s/.email @ann (hi).reply", "content": "Warmer now."}));
        s.prompt("[draft] saved \"github owner.repo#42 (fix)\"");
        s.tool("apply_patch", json!({"command": "*** Begin Patch\n*** Add File: /tmp/d/.github owner.repo#42 (fix).reply\n+Looks good.\n*** End Patch\n"}));
        s.prompt("[draft] saved \"commit (hook)\"");
        s.tool("Bash", json!({"command": "printf %s\\\\n Done > /tmp/d/.commit\\ \\(hook\\).reply"}));
        assert_eq!(s.stop(false), None);
    }

    #[test]
    fn only_the_draft_written_is_cleared() {
        let s = Session::new("only");
        s.prompt("[draft] saved \"text (a)\"");
        s.prompt("[draft] saved \"text (b)\"");
        s.tool("Write", json!({"file_path": "/tmp/s/.text (a).reply"}));
        let r = s.reason();
        assert!(r.contains("\"text (b)\"") && !r.contains("\"text (a)\""), "{r}");
    }

    #[test]
    fn other_prompts_tools_and_sessions_change_nothing() {
        let s = Session::new("other");
        s.prompt("please look at the draft");
        assert_eq!(s.stop(false), None, "without a request");
        s.prompt("[draft] saved \"text (a)\"");
        s.tool("Write", json!({"file_path": "/tmp/s/text (a).md"}));
        assert_eq!(s.stop(false).unwrap()["decision"], "block", "the draft itself isn't the reply");
        assert_eq!(handle("stop", r#"{"session_id": "s2", "stop_hook_active": false}"#, &s.dir), None, "another session's stop");
    }
}
