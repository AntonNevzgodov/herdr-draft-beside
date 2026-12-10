// `draft-editor open <file>`: what the agent runs to open a draft. It opens a
// herdr pane beside the agent's own, starts the editor in it on the file, and
// prints the new pane's ID.
//
// Layout: the first draft splits the agent's pane to the right, so the agent
// keeps full height; every further draft splits the tallest draft pane in the
// same tab down, stacking drafts in the right-hand column.
//
// The agent's pane: Claude Code runs commands inside its own pane, which
// herdr's HERDR_PANE_ID names. Codex marks its commands with the session's
// CODEX_THREAD_ID and, by default, runs them in a background daemon shared by
// all its sessions (herdr issues #4649, #4814). The daemon keeps the
// environment of whichever terminal started it, so HERDR_PANE_ID can name
// another pane or one that no longer exists, and herdr's own Codex hook
// records sessions on that pane too. A Codex command's HERDR_PANE_ID is
// therefore trusted only when that pane's shell is one of the command's
// ancestors, as it is when Codex runs without the daemon. Under the daemon,
// the agent's pane is the Codex pane running `codex resume <this thread>`,
// else the one Codex pane at work in this directory, as the caller is in the
// middle of its turn. DRAFT_AGENT_PANE names the pane outright.
use crate::herdr::Herdr;
use crate::meta::Meta;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LABEL: &str = "✎ draft";

/// Why opening failed, and the exit status saying so: 2 for a draft
/// whose front matter doesn't name a known destination, 3 when the agent's pane can't be found, 1 for
/// anything else
#[derive(Debug, PartialEq)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

fn fail(code: i32, message: impl Into<String>) -> Failure {
    Failure { code, message: message.into() }
}

/// What the calling command knows about itself
pub struct Caller {
    pub in_herdr: bool,
    pub draft_pane: Option<String>,
    pub herdr_pane: Option<String>,
    pub codex_thread: Option<String>,
    pub cwd: PathBuf,
    pub pid: u32,
    /// The user's shell is zsh, with this ZDOTDIR (empty: none)
    pub zsh: Option<String>,
    /// The skill's folder (DRAFT_SKILL, from scripts/draft-editor), passed
    /// on to the editor for its scripts
    pub skill: Option<String>,
}

impl Caller {
    pub fn from_env() -> Caller {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        // $PWD keeps the directory as the agent named it, as herdr reports it
        let cwd = var("PWD").map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let zsh = var("SHELL")
            .filter(|s| Path::new(s).file_name().is_some_and(|n| n == "zsh"))
            .map(|_| var("ZDOTDIR").unwrap_or_default());
        Caller {
            in_herdr: var("HERDR_ENV").as_deref() == Some("1"),
            draft_pane: var("DRAFT_AGENT_PANE"),
            herdr_pane: var("HERDR_PANE_ID"),
            codex_thread: var("CODEX_THREAD_ID"),
            cwd,
            pid: std::process::id(),
            zsh,
            skill: var("DRAFT_SKILL"),
        }
    }
}

/// The agent's pane, or why it can't be told
pub fn caller_pane(h: &Herdr, c: &Caller) -> Result<String, String> {
    if let Some(p) = &c.draft_pane {
        return Ok(p.clone());
    }
    let Some(thread) = &c.codex_thread else {
        return c.herdr_pane.clone().ok_or_else(|| "HERDR_PANE_ID is not set".to_string());
    };
    if let Some(p) = &c.herdr_pane {
        if is_ancestor(h, p, c.pid) {
            return Ok(p.clone());
        }
    }
    let list = h.run(&["agent", "list"]).map_err(|e| e.message)?;
    let codex: Vec<&Value> = list
        .pointer("/result/agents")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|a| a["agent"] == "codex").collect())
        .unwrap_or_default();
    let id = |a: &Value| a["pane_id"].as_str().unwrap_or("").to_string();
    let mut panes: Vec<String> = codex.iter().map(|a| id(a)).filter(|p| resumes(h, p, thread)).collect();
    if panes.is_empty() {
        let cwd = c.cwd.to_string_lossy();
        panes = codex
            .iter()
            .filter(|a| matches!(a["agent_status"].as_str(), Some("working" | "blocked")))
            .filter(|a| a.get("foreground_cwd").filter(|v| !v.is_null()).unwrap_or(&a["cwd"]).as_str() == Some(&cwd))
            .map(|a| id(a))
            .collect();
    }
    match panes.len() {
        1 => Ok(panes.remove(0)),
        0 => Err(format!(
            "can't find this Codex session's pane: no Codex pane at work in {}; set DRAFT_AGENT_PANE to its pane ID",
            c.cwd.display()
        )),
        _ => Err(format!("can't tell which pane this Codex session runs in ({}); set DRAFT_AGENT_PANE to its pane ID", panes.join(" "))),
    }
}

fn foreground(h: &Herdr, pane: &str) -> Vec<Value> {
    h.run(&["pane", "process-info", "--pane", pane])
        .ok()
        .and_then(|r| r.pointer("/result/process_info/foreground_processes").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

/// Whether the pane runs `codex resume <thread>`
fn resumes(h: &Herdr, pane: &str, thread: &str) -> bool {
    foreground(h, pane).iter().any(|p| {
        let argv: Vec<&str> = p["argv"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        argv.iter().position(|a| *a == "resume").is_some_and(|r| argv.get(r + 1) == Some(&thread))
    })
}

/// Whether the pane's shell is this process or one of its ancestors, that
/// is, whether this command runs inside that pane
fn is_ancestor(h: &Herdr, pane: &str, pid: u32) -> bool {
    let Some(shell) = h
        .run(&["pane", "process-info", "--pane", pane])
        .ok()
        .and_then(|r| r.pointer("/result/process_info/shell_pid").and_then(Value::as_u64))
    else {
        return false;
    };
    let mut pid = pid as u64;
    while pid > 1 {
        if pid == shell {
            return true;
        }
        let out = std::process::Command::new("ps").args(["-o", "ppid=", "-p", &pid.to_string()]).output();
        match out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()) {
            Some(p) => pid = p,
            None => return false,
        }
    }
    false
}

/// Where the new pane goes: beside the agent's pane, or below the tallest
/// draft pane already in its tab
pub fn place(h: &Herdr, agent_pane: &str) -> (String, &'static str) {
    let beside = (agent_pane.to_string(), "right");
    // the pane's tab comes from herdr: the environment's can be stale, and
    // under Codex's daemon another pane's
    let Ok(pane) = h.run(&["pane", "get", agent_pane]) else { return beside };
    let (Some(ws), Some(tab)) = (pane.pointer("/result/pane/workspace_id").and_then(Value::as_str), pane.pointer("/result/pane/tab_id").and_then(Value::as_str)) else {
        return beside;
    };
    let Ok(list) = h.run(&["pane", "list", "--workspace", ws]) else { return beside };
    let drafts: Vec<&str> = list
        .pointer("/result/panes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p["tab_id"] == tab && p["label"].as_str().is_some_and(|l| l.starts_with(LABEL)))
        .filter_map(|p| p["pane_id"].as_str())
        .collect();
    if drafts.is_empty() {
        return beside;
    }
    let Ok(layout) = h.run(&["pane", "layout", "--pane", agent_pane]) else { return beside };
    let tallest = layout
        .pointer("/result/layout/panes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p["pane_id"].as_str().is_some_and(|id| drafts.contains(&id)))
        .max_by_key(|p| p.pointer("/rect/height").and_then(Value::as_u64).unwrap_or(0))
        .and_then(|p| p["pane_id"].as_str());
    match tallest {
        Some(t) => (t.to_string(), "down"),
        None => beside,
    }
}

/// The first pane ID anywhere in a reply
fn pane_id(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => m.get("pane_id").and_then(Value::as_str).map(str::to_string).or_else(|| m.values().find_map(pane_id)),
        Value::Array(a) => a.iter().find_map(pane_id),
        _ => None,
    }
}

/// The destinations a draft's front matter can name
pub fn destinations() -> Vec<String> {
    let d: Value = serde_json::from_str(crate::assets::DESTINATIONS).unwrap_or(Value::Null);
    d.as_object().map(|m| m.iter().filter(|(_, v)| v.is_object()).map(|(k, _)| k.clone()).collect()).unwrap_or_default()
}

/// A zsh pane's shell reads this folder's .zshenv first, which hands over to
/// the editor before any prompt or startup file of the user's runs
fn zdotdir() -> std::io::Result<PathBuf> {
    let dir = crate::mascot::data_dir().join("zdotdir");
    std::fs::create_dir_all(&dir)?;
    let env = "# A draft pane's shell (draft-editor open points ZDOTDIR here): becomes\n\
               # the editor before any prompt or startup file of the user's runs\n\
               if [[ -n \"$DRAFT_ZDOTDIR\" ]]; then export ZDOTDIR=\"$DRAFT_ZDOTDIR\"; else unset ZDOTDIR; fi\n\
               exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\"\n";
    std::fs::write(dir.join(".zshenv"), env)?;
    Ok(dir)
}

/// Opens the draft beside the agent's pane and waits for its editor to
/// start; the new pane's ID
pub fn open(h: &Herdr, c: &Caller, file: &Path, editor: &Path, wait: Duration) -> Result<String, Failure> {
    // a Codex command's environment is its daemon's, which may have started
    // outside herdr: there, finding the agent's pane is the test
    if !c.in_herdr && c.codex_thread.is_none() && c.draft_pane.is_none() {
        return Err(fail(3, "not running inside a herdr pane"));
    }
    let file = std::path::absolute(c.cwd.join(file)).map_err(|e| fail(1, e.to_string()))?;
    let text = std::fs::read_to_string(&file).map_err(|e| fail(1, format!("{}: {e}", file.display())))?;
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let dest = Meta::parse(&lines).and_then(|m| m.destination().map(str::to_string)).unwrap_or_default();
    let dests = destinations();
    if !dests.contains(&dest) {
        return Err(fail(
            2,
            format!("the draft must start with front matter naming its destination, one of: {}", dests.join(", ")),
        ));
    }
    let agent_pane = caller_pane(h, c).map_err(|m| fail(3, m))?;
    // empty when herdr doesn't recognise an agent there yet; the editor then
    // learns it from herdr once there is one
    let kind = h.agent_get(&agent_pane).ok().and_then(|a| a.kind).unwrap_or_default();

    let (target, direction) = place(h, &agent_pane);
    let s = |p: &Path| p.to_string_lossy().to_string();
    let mut env = vec![
        format!("DRAFT_FILE={}", s(&file)),
        format!("DRAFT_AGENT_PANE={agent_pane}"),
        format!("DRAFT_AGENT_KIND={kind}"),
        format!("DRAFT_EDITOR={}", s(editor)),
    ];
    if let Some(skill) = &c.skill {
        env.push(format!("DRAFT_SKILL={skill}"));
    }
    if let Some(own) = &c.zsh {
        let dir = zdotdir().map_err(|e| fail(1, format!("can't write the draft pane's zsh setup: {e}")))?;
        env.push(format!("ZDOTDIR={}", s(&dir)));
        env.push(format!("DRAFT_ZDOTDIR={own}"));
    }
    let cwd = s(&c.cwd);
    let mut args = vec!["pane", "split", "--pane", &target, "--direction", direction, "--cwd", &cwd, "--no-focus"];
    for e in &env {
        args.push("--env");
        args.push(e);
    }
    let split = h.run(&args).map_err(|e| fail(1, format!("can't split pane {target}: {}", e.message)))?;
    let pane = pane_id(&split).ok_or_else(|| fail(1, "herdr didn't name the new pane"))?;
    let _ = h.run(&["pane", "rename", &pane, LABEL]);
    if c.zsh.is_none() {
        // other shells get the command typed in; it reads the file and the
        // editor from the environment, so nothing needs quoting
        h.run(&["pane", "run", &pane, "exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\""])
            .map_err(|e| fail(1, format!("can't start the editor in pane {pane}: {}", e.message)))?;
    }
    let started = std::time::Instant::now();
    loop {
        if foreground(h, &pane).iter().any(|p| p["name"] == "draft-editor") {
            return Ok(pane);
        }
        if started.elapsed() >= wait {
            return Err(fail(1, format!("the editor did not start in pane {pane}")));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::herdr::tests::fake;
    use serde_json::json;
    use std::fs;

    /// A pid that isn't one of the test's ancestors: the shell of a pane the
    /// command doesn't run in, like that of the pane a Codex daemon started
    /// from elsewhere
    const ELSEWHERE: u32 = 999_999;

    fn caller(cwd: &str) -> Caller {
        Caller {
            in_herdr: true,
            draft_pane: None,
            herdr_pane: Some("w1:p1".into()),
            codex_thread: None,
            cwd: PathBuf::from(cwd),
            pid: std::process::id(),
            zsh: None,
            skill: Some("/plugin/skills/draft-beside".into()),
        }
    }

    /// herdr's agent list: (pane, kind, status, cwd)
    fn agents(dir: &Path, list: &[(&str, &str, &str, &str)]) {
        let agents: Vec<Value> = list
            .iter()
            .map(|(p, k, s, c)| json!({"agent": k, "agent_status": s, "cwd": c, "foreground_cwd": c, "pane_id": format!("w1:{p}")}))
            .collect();
        fs::write(dir.join("agents"), json!({"id": "cli:agent:list", "result": {"agents": agents}}).to_string()).unwrap();
    }

    /// herdr's process info for a pane: its shell's pid, its foreground
    /// process running argv
    fn process(dir: &Path, pane: &str, shell: u32, argv: &[&str]) {
        let pane = if pane.contains(':') { pane.to_string() } else { format!("w1:{pane}") };
        fs::create_dir_all(dir.join("process-info")).unwrap();
        let info = json!({"id": "cli:pane:process-info", "result": {"type": "process_info", "process_info": {
            "pane_id": pane, "shell_pid": shell, "foreground_processes": [
                {"pid": 70000, "argv": argv, "name": argv[0], "cmdline": argv.join(" ")}]}}});
        fs::write(dir.join("process-info").join(&pane), info.to_string()).unwrap();
    }

    #[test]
    fn claude_code_is_in_its_own_pane_and_draft_agent_pane_names_it_outright() {
        let (h, _) = fake();
        assert_eq!(caller_pane(&h, &caller("/r")), Ok("w1:p1".into()));
        let c = Caller { draft_pane: Some("w1:p7".into()), codex_thread: Some("t1".into()), ..caller("/r") };
        assert_eq!(caller_pane(&h, &c), Ok("w1:p7".into()));
    }

    #[test]
    fn codex_without_the_daemon_is_in_the_pane_whose_shell_runs_it() {
        let (h, dir) = fake();
        agents(&dir, &[("p1", "codex", "working", "/elsewhere"), ("p2", "codex", "working", "/elsewhere")]);
        process(&dir, "p1", std::process::id(), &["codex"]);
        process(&dir, "p2", ELSEWHERE, &["codex"]);
        let c = Caller { codex_thread: Some("t1".into()), ..caller("/r") };
        assert_eq!(caller_pane(&h, &c), Ok("w1:p1".into()));
    }

    #[test]
    fn codex_under_the_daemon_ignores_the_daemons_pane() {
        let (h, dir) = fake();
        agents(&dir, &[("p1", "codex", "idle", "/repo"), ("p2", "codex", "working", "/repo")]);
        process(&dir, "p1", ELSEWHERE, &["codex"]);
        process(&dir, "p2", ELSEWHERE, &["codex"]);
        let c = Caller { codex_thread: Some("t1".into()), ..caller("/repo") };
        assert_eq!(caller_pane(&h, &c), Ok("w1:p2".into()));
    }

    #[test]
    fn codex_resuming_this_thread_is_found_by_its_command_line() {
        let (h, dir) = fake();
        agents(&dir, &[("p1", "codex", "working", "/repo"), ("p2", "codex", "working", "/repo"), ("p3", "codex", "working", "/repo")]);
        process(&dir, "p1", ELSEWHERE, &["codex", "resume", "t0"]);
        process(&dir, "p2", ELSEWHERE, &["codex", "resume", "t1"]);
        process(&dir, "p3", ELSEWHERE, &["codex"]);
        let c = Caller { herdr_pane: Some("w1:gone".into()), codex_thread: Some("t1".into()), ..caller("/repo") };
        assert_eq!(caller_pane(&h, &c), Ok("w1:p2".into()));
    }

    #[test]
    fn codex_without_a_resume_is_the_one_at_work_here_and_never_guessed() {
        let (h, dir) = fake();
        agents(&dir, &[
            ("p1", "codex", "idle", "/repo"),
            ("p2", "codex", "working", "/repo"),
            ("p3", "codex", "working", "/elsewhere"),
            ("p4", "claude", "working", "/repo"),
        ]);
        for p in ["p1", "p2", "p3"] {
            process(&dir, p, ELSEWHERE, &["codex"]);
        }
        let c = Caller { codex_thread: Some("t9".into()), ..caller("/repo") };
        assert_eq!(caller_pane(&h, &c), Ok("w1:p2".into()));
        agents(&dir, &[("p1", "codex", "working", "/repo"), ("p2", "codex", "blocked", "/repo")]);
        let err = caller_pane(&h, &c).unwrap_err();
        assert!(err.contains("(w1:p1 w1:p2); set DRAFT_AGENT_PANE"), "{err}");
        agents(&dir, &[("p1", "codex", "idle", "/repo")]);
        let err = caller_pane(&h, &c).unwrap_err();
        assert!(err.contains("no Codex pane at work in /repo"), "{err}");
    }

    /// herdr's view of tab w1:t1: the agent's pane p1, and the draft panes
    /// with their heights
    fn tab(dir: &Path, drafts: &[(&str, u64)]) {
        let pane = |id: &str, label: Option<&str>| json!({"pane_id": id, "tab_id": "w1:t1", "workspace_id": "w1", "label": label});
        fs::write(dir.join("pane-get"), json!({"result": {"pane": pane("w1:p1", None)}}).to_string()).unwrap();
        let mut panes = vec![pane("w1:p1", None), json!({"pane_id": "w1:p9", "tab_id": "w1:t2", "label": LABEL})];
        let mut rects = vec![json!({"pane_id": "w1:p1", "rect": {"height": 60}})];
        for (id, height) in drafts {
            panes.push(pane(id, Some(LABEL)));
            rects.push(json!({"pane_id": id, "rect": {"height": height}}));
        }
        fs::write(dir.join("pane-list"), json!({"result": {"panes": panes}}).to_string()).unwrap();
        fs::write(dir.join("pane-layout"), json!({"result": {"layout": {"panes": rects}}}).to_string()).unwrap();
    }

    #[test]
    fn the_first_draft_goes_right_of_the_agent_and_the_next_below_the_tallest() {
        let (h, dir) = fake();
        tab(&dir, &[]);
        assert_eq!(place(&h, "w1:p1"), ("w1:p1".to_string(), "right"));
        tab(&dir, &[("w1:p2", 20), ("w1:p3", 40)]);
        assert_eq!(place(&h, "w1:p1"), ("w1:p3".to_string(), "down"));
    }

    fn draft_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("draft-editor-open-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn opening_splits_names_and_starts_the_editor_in_the_new_pane() {
        let (h, dir) = fake();
        tab(&dir, &[]);
        fs::write(dir.join("agent"), "claude idle\n").unwrap();
        process(&dir, "w1:p2", ELSEWHERE, &["draft-editor"]);
        let drafts = draft_dir("split");
        fs::write(drafts.join("hi.md"), "---\ndestination: text\n---\n").unwrap();
        let pane = open(&h, &caller(drafts.to_str().unwrap()), Path::new("hi.md"), Path::new("/bin/draft-editor"), Duration::ZERO);
        assert_eq!(pane, Ok("w1:p2".into()));
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        let split = calls.lines().find(|l| l.starts_with("pane split")).unwrap();
        for part in [
            "--pane w1:p1 --direction right",
            "--no-focus",
            &format!("--env DRAFT_FILE={}", drafts.join("hi.md").display()),
            "--env DRAFT_AGENT_PANE=w1:p1",
            "--env DRAFT_AGENT_KIND=claude",
            "--env DRAFT_EDITOR=/bin/draft-editor",
            "--env DRAFT_SKILL=/plugin/skills/draft-beside",
        ] {
            assert!(split.contains(part), "{part} in {split}");
        }
        assert!(calls.contains(&format!("pane rename w1:p2 {LABEL}")), "{calls}");
        assert!(calls.contains("pane run w1:p2 exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\""), "{calls}");
        let _ = fs::remove_dir_all(drafts);
    }

    #[test]
    fn opening_refuses_a_draft_without_a_known_destination_or_outside_herdr() {
        let (h, _) = fake();
        let drafts = draft_dir("refuse");
        let c = caller(drafts.to_str().unwrap());
        for text in ["notes", "---\ndestination: fax\n---\n"] {
            fs::write(drafts.join("x.md"), text).unwrap();
            let err = open(&h, &c, Path::new("x.md"), Path::new("/e"), Duration::ZERO).unwrap_err();
            assert_eq!(err.code, 2, "{text}");
            assert!(err.message.contains("front matter naming its destination, one of: "), "{}", err.message);
        }
        assert_eq!(open(&h, &c, Path::new("none.md"), Path::new("/e"), Duration::ZERO).unwrap_err().code, 1, "no file");
        let outside = Caller { in_herdr: false, ..caller("/r") };
        assert_eq!(open(&h, &outside, Path::new("x.md"), Path::new("/e"), Duration::ZERO).unwrap_err().code, 3);
        let _ = fs::remove_dir_all(drafts);
    }
}
