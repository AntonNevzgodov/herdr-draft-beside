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
// else a Codex pane at work in this directory, as the caller is in the
// middle of its turn: of several, the focused one, where the user just asked,
// else the one that started working last. DRAFT_AGENT_PANE names the pane
// outright.
use crate::herdr::Herdr;
use crate::meta::Meta;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;


/// Why opening failed, and the exit status saying so: 2 for a draft
/// whose front matter doesn't name a known destination or whose name holds
/// a ", 3 when the agent's pane can't be found, 1 for anything else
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
    /// The data folder (paths.rs)
    pub data: PathBuf,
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
            data: crate::paths::data_dir(),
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
    let panes: Vec<String> = codex.iter().map(|a| id(a)).filter(|p| resumes(h, p, thread)).collect();
    if let [only] = &panes[..] {
        return Ok(only.clone());
    }
    let cwd = c.cwd.to_string_lossy();
    let mut at_work: Vec<&&Value> = codex
        .iter()
        .filter(|a| matches!(a["agent_status"].as_str(), Some("working" | "blocked")))
        .filter(|a| a.get("foreground_cwd").filter(|v| !v.is_null()).unwrap_or(&a["cwd"]).as_str() == Some(&cwd))
        .collect();
    at_work.sort_by_key(|a| (a["focused"] == true, a["state_change_seq"].as_u64().unwrap_or(0)));
    at_work.last().map(|a| id(a)).ok_or_else(|| {
        format!("can't find this Codex session's pane: no Codex pane at work in {}", c.cwd.display())
    })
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
/// draft pane already in its tab, of the panes the running editors recorded
/// (`drafts`)
pub fn place(h: &Herdr, agent_pane: &str, drafts: &[String]) -> (String, &'static str) {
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
        .filter(|p| p["tab_id"] == tab)
        .filter_map(|p| p["pane_id"].as_str())
        .filter(|id| drafts.iter().any(|d| d == id))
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
fn zdotdir(data: &Path) -> std::io::Result<PathBuf> {
    let dir = data.join("zdotdir");
    std::fs::create_dir_all(&dir)?;
    let env = "# A draft pane's shell (draft-editor open points ZDOTDIR here): becomes\n\
               # the editor before any prompt or startup file of the user's runs\n\
               if [[ -n \"$DRAFT_ZDOTDIR\" ]]; then export ZDOTDIR=\"$DRAFT_ZDOTDIR\"; else unset ZDOTDIR; fi\n\
               exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\"\n";
    std::fs::write(dir.join(".zshenv"), env)?;
    Ok(dir)
}

/// Outside herdr no pane opens beside the agent: what it tells the user
fn outside_herdr(c: &Caller, file: &Path, editor: &Path) -> String {
    let cmd = c.skill.as_ref().map_or_else(|| editor.display().to_string(), |s| format!("{s}/scripts/draft-editor"));
    format!(
        "not inside herdr. Tell the user: we aren't in herdr, so the editor can't open beside this session; \
         they can open the draft themselves with \"{cmd}\" '{}', and since its requests won't reach you, \
         they say \"edited\" in chat when they want you to look.",
        file.display()
    )
}

/// Whether the pane waits at its shell's prompt: its foreground is the shell
/// itself, nothing else
fn at_prompt(h: &Herdr, pane: &str) -> Result<bool, String> {
    let info = h.run(&["pane", "process-info", "--pane", pane]).map_err(|e| e.message)?;
    let info = info.pointer("/result/process_info").cloned().unwrap_or_default();
    let shell = info["shell_pid"].as_u64();
    let shells = ["sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "nu", "elvish", "xonsh"];
    let fg = info["foreground_processes"].as_array().cloned().unwrap_or_default();
    Ok(!fg.is_empty()
        && fg.iter().all(|p| {
            let name = p["name"].as_str().unwrap_or("").trim_start_matches('-');
            p["pid"].as_u64() == shell && shells.contains(&name)
        }))
}

/// A value quoted for the shell the editor's command is typed into: POSIX
/// shells and fish read a single-quoted word alike when it holds no quote,
/// backslash or line break
fn quoted(v: &str) -> Option<String> {
    (!v.contains(['\'', '\\', '\n'])).then(|| format!("'{v}'"))
}

/// Opens the draft and waits for its editor to start; the editor's pane ID.
/// The draft goes beside the agent's pane, stacked below the drafts already
/// there, or, with `into`, into that pane: one the agent made for a layout
/// of its own, waiting at its shell's prompt.
pub fn open(h: &Herdr, c: &Caller, file: &Path, editor: &Path, into: Option<&str>, wait: Duration) -> Result<String, Failure> {
    let file = std::path::absolute(c.cwd.join(file)).map_err(|e| fail(1, e.to_string()))?;
    // a Codex command's environment is its daemon's, which may have started
    // outside herdr: there, reaching herdr is the test
    if !c.in_herdr && c.draft_pane.is_none() && (c.codex_thread.is_none() || h.run(&["agent", "list"]).is_err()) {
        return Err(fail(3, outside_herdr(c, &file, editor)));
    }
    // the editor's requests quote the name, which the hook reads up to the
    // next "
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("draft").to_string();
    if name.contains('"') {
        return Err(fail(2, "the draft's file name can't contain a double quote (\")"));
    }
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
    if let Some(pane) = into {
        if pane == agent_pane {
            return Err(fail(1, format!("pane {pane} is your own; give a pane made for the draft")));
        }
        match at_prompt(h, pane) {
            Err(e) => return Err(fail(1, format!("can't open the draft in pane {pane}: {e}"))),
            Ok(false) => return Err(fail(1, format!("pane {pane} is running something; give a pane waiting at its shell's prompt"))),
            Ok(true) => {}
        }
        // the shell is already running, so the editor's settings go on its
        // command line
        let mut words: Vec<String> = vec!["exec".into(), "env".into()];
        for w in env.iter().map(String::as_str).chain([s(editor).as_str(), s(&file).as_str()]) {
            words.push(quoted(w).ok_or_else(|| fail(1, format!("can't type a path with a quote, backslash or line break into a pane: {w}")))?);
        }
        h.run(&["pane", "run", pane, &words.join(" ")])
            .map_err(|e| fail(1, format!("can't start the editor in pane {pane}: {}", e.message)))?;
        return started(h, pane, wait);
    }
    let recorded: Vec<String> = crate::editors::list(&c.data).into_iter().map(|e| e.pane).filter(|p| !p.is_empty()).collect();
    let (target, direction) = place(h, &agent_pane, &recorded);
    if let Some(own) = &c.zsh {
        let dir = zdotdir(&c.data).map_err(|e| fail(1, format!("can't write the draft pane's zsh setup: {e}")))?;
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
    if c.zsh.is_none() {
        // other shells get the command typed in; it reads the file and the
        // editor from the environment, so nothing needs quoting
        h.run(&["pane", "run", &pane, "exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\""])
            .map_err(|e| fail(1, format!("can't start the editor in pane {pane}: {}", e.message)))?;
    }
    started(h, &pane, wait)
}

/// Waits for the editor to run in the pane; the pane's ID
fn started(h: &Herdr, pane: &str, wait: Duration) -> Result<String, Failure> {
    let since = std::time::Instant::now();
    loop {
        if foreground(h, pane).iter().any(|p| p["name"] == "draft-editor") {
            return Ok(pane.to_string());
        }
        if since.elapsed() >= wait {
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
            data: PathBuf::from("/nonexistent/draft-beside"),
        }
    }

    /// herdr's agent list: (pane, kind, status, cwd)
    fn agents(dir: &Path, list: &[(&str, &str, &str, &str)]) {
        let agents: Vec<Value> = list
            .iter()
            .map(|(p, k, s, c)| json!({"agent": k, "agent_status": s, "cwd": c, "foreground_cwd": c, "pane_id": format!("w1:{p}")}))
            .collect();
        write_agents(dir, agents);
    }

    fn write_agents(dir: &Path, agents: Vec<Value>) {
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
    fn codex_without_a_resume_is_the_one_at_work_here() {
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
        agents(&dir, &[("p1", "codex", "idle", "/repo")]);
        let err = caller_pane(&h, &c).unwrap_err();
        assert!(err.contains("no Codex pane at work in /repo"), "{err}");
    }

    #[test]
    fn of_several_codex_panes_at_work_here_the_focused_one_else_the_last_to_start_is_it() {
        let (h, dir) = fake();
        for p in ["p1", "p2", "p3"] {
            process(&dir, p, ELSEWHERE, &["codex"]);
        }
        let pane = |p: &str, status: &str, seq: u64, focused: bool| {
            json!({"agent": "codex", "agent_status": status, "cwd": "/repo", "foreground_cwd": "/repo",
                   "pane_id": format!("w1:{p}"), "state_change_seq": seq, "focused": focused})
        };
        let c = Caller { codex_thread: Some("t9".into()), ..caller("/repo") };
        write_agents(&dir, vec![pane("p1", "working", 50, false), pane("p2", "blocked", 90, false), pane("p3", "working", 70, false)]);
        assert_eq!(caller_pane(&h, &c), Ok("w1:p2".into()), "the last to start");
        write_agents(&dir, vec![pane("p1", "working", 50, true), pane("p2", "blocked", 90, false), pane("p3", "working", 70, false)]);
        assert_eq!(caller_pane(&h, &c), Ok("w1:p1".into()), "the focused one");
    }

    /// herdr's view of tab w1:t1: the agent's pane p1, and the draft panes
    /// with their heights
    fn tab(dir: &Path, drafts: &[(&str, u64)]) {
        let pane = |id: &str| json!({"pane_id": id, "tab_id": "w1:t1", "workspace_id": "w1"});
        fs::write(dir.join("pane-get"), json!({"result": {"pane": pane("w1:p1")}}).to_string()).unwrap();
        let mut panes = vec![pane("w1:p1"), pane("w1:p8"), json!({"pane_id": "w1:p9", "tab_id": "w1:t2"})];
        let mut rects = vec![json!({"pane_id": "w1:p1", "rect": {"height": 60}}), json!({"pane_id": "w1:p8", "rect": {"height": 90}})];
        for (id, height) in drafts {
            panes.push(pane(id));
            rects.push(json!({"pane_id": id, "rect": {"height": height}}));
        }
        fs::write(dir.join("pane-list"), json!({"result": {"panes": panes}}).to_string()).unwrap();
        fs::write(dir.join("pane-layout"), json!({"result": {"layout": {"panes": rects}}}).to_string()).unwrap();
    }

    #[test]
    fn the_first_draft_goes_right_of_the_agent_and_the_next_below_the_tallest() {
        let (h, dir) = fake();
        tab(&dir, &[]);
        let recorded = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(place(&h, "w1:p1", &recorded(&["w1:p9"])), ("w1:p1".to_string(), "right"), "a draft in another tab");
        tab(&dir, &[("w1:p2", 20), ("w1:p3", 40)]);
        // w1:p8, the tallest, is no draft's
        assert_eq!(place(&h, "w1:p1", &recorded(&["w1:p2", "w1:p3", "w1:p9"])), ("w1:p3".to_string(), "down"));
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
        let pane = open(&h, &caller(drafts.to_str().unwrap()), Path::new("hi.md"), Path::new("/bin/draft-editor"), None, Duration::ZERO);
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
        assert!(!calls.contains("pane rename"), "{calls}");
        assert!(calls.contains("pane run w1:p2 exec \"$DRAFT_EDITOR\" \"$DRAFT_FILE\""), "{calls}");
        let _ = fs::remove_dir_all(drafts);
    }

    /// herdr's process info for a pane whose foreground is its shell
    /// itself, or the editor it became
    fn at(dir: &Path, sub: &str, pane: &str, name: &str) {
        fs::create_dir_all(dir.join(sub)).unwrap();
        let info = json!({"id": "cli:pane:process-info", "result": {"type": "process_info", "process_info": {
            "pane_id": pane, "shell_pid": 500, "foreground_process_group_id": 500,
            "foreground_processes": [{"pid": 500, "argv": [name], "name": name}]}}});
        fs::write(dir.join(sub).join(pane), info.to_string()).unwrap();
    }

    #[test]
    fn a_pane_of_the_agents_making_gets_the_editor_typed_in_at_its_prompt() {
        let (h, dir) = fake();
        fs::write(dir.join("agent"), "claude idle\n").unwrap();
        let drafts = draft_dir("into");
        fs::write(drafts.join("hi.md"), "---\ndestination: text\n---\n").unwrap();
        let c = Caller { zsh: Some(String::new()), ..caller(drafts.to_str().unwrap()) };
        at(&dir, "process-info", "w3:p4", "-zsh");
        at(&dir, "after-run", "w3:p4", "draft-editor");
        let open_in = |pane: &str| open(&h, &c, Path::new("hi.md"), Path::new("/bin/draft-editor"), Some(pane), Duration::ZERO);
        assert_eq!(open_in("w3:p4"), Ok("w3:p4".into()));
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(!calls.contains("pane split"), "{calls}");
        assert!(!calls.contains("pane rename"), "{calls}");
        let file = drafts.join("hi.md");
        let run = format!(
            "pane run w3:p4 exec env 'DRAFT_FILE={f}' 'DRAFT_AGENT_PANE=w1:p1' 'DRAFT_AGENT_KIND=claude' 'DRAFT_EDITOR=/bin/draft-editor' \
             'DRAFT_SKILL=/plugin/skills/draft-beside' '/bin/draft-editor' '{f}'",
            f = file.display()
        );
        assert!(calls.contains(&run), "{run} in {calls}");

        // now running the editor, not at its prompt
        let err = open_in("w3:p4").unwrap_err();
        assert!(err.message.contains("is running something"), "{}", err.message);
        let err = open_in("w1:p1").unwrap_err();
        assert!(err.message.contains("is your own"), "{}", err.message);
        let err = open_in("w9:p9").unwrap_err();
        assert!(err.message.contains("can't open the draft in pane w9:p9"), "{}", err.message);
        assert_eq!(quoted("it's"), None);
        assert_eq!(quoted("a\\b"), None);
        let _ = fs::remove_dir_all(drafts);
    }

    #[test]
    fn a_zsh_pane_starts_the_editor_from_its_zshenv_then_restores_zdotdir() {
        let (h, dir) = fake();
        tab(&dir, &[]);
        fs::write(dir.join("agent"), "claude idle\n").unwrap();
        process(&dir, "w1:p2", ELSEWHERE, &["draft-editor"]);
        let drafts = draft_dir("zsh");
        fs::write(drafts.join("hi.md"), "---\ndestination: text\n---\n").unwrap();
        let data = drafts.join("data");
        let c = Caller { zsh: Some("/home/me/.zsh".into()), data: data.clone(), ..caller(drafts.to_str().unwrap()) };
        assert_eq!(open(&h, &c, Path::new("hi.md"), Path::new("/bin/draft-editor"), None, Duration::ZERO), Ok("w1:p2".into()));
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        let split = calls.lines().find(|l| l.starts_with("pane split")).unwrap();
        let zdotdir = data.join("zdotdir");
        for part in [format!("--env ZDOTDIR={}", zdotdir.display()), "--env DRAFT_ZDOTDIR=/home/me/.zsh".to_string()] {
            assert!(split.contains(&part), "{part} in {split}");
        }
        assert!(!calls.contains("pane run"), "nothing typed into the pane: {calls}");

        // the pane's zsh reads the .zshenv before anything else and becomes
        // the editor, given the user's own ZDOTDIR back
        if std::process::Command::new("zsh").arg("-fc").arg("true").status().is_ok_and(|s| s.success()) {
            let editor = drafts.join("editor.sh");
            fs::write(&editor, "echo \"editor $1 ZDOTDIR=${ZDOTDIR-unset}\"\n").unwrap();
            let run = |own: &str| {
                let out = std::process::Command::new("zsh")
                    .args(["-c", "echo the user's shell"])
                    .env("ZDOTDIR", &zdotdir)
                    .env("DRAFT_ZDOTDIR", own)
                    .env("DRAFT_EDITOR", "/bin/sh")
                    .env("DRAFT_FILE", &editor)
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            };
            assert_eq!(run("/home/me/.zsh"), "editor  ZDOTDIR=/home/me/.zsh");
            assert_eq!(run(""), "editor  ZDOTDIR=unset", "no ZDOTDIR of the user's");
        }
        let _ = fs::remove_dir_all(drafts);
    }

    #[test]
    fn opening_refuses_a_draft_without_a_known_destination_or_outside_herdr() {
        let (h, _) = fake();
        let drafts = draft_dir("refuse");
        let c = caller(drafts.to_str().unwrap());
        for text in ["notes", "---\ndestination: fax\n---\n"] {
            fs::write(drafts.join("x.md"), text).unwrap();
            let err = open(&h, &c, Path::new("x.md"), Path::new("/e"), None, Duration::ZERO).unwrap_err();
            assert_eq!(err.code, 2, "{text}");
            assert!(err.message.contains("front matter naming its destination, one of: "), "{}", err.message);
        }
        assert_eq!(open(&h, &c, Path::new("none.md"), Path::new("/e"), None, Duration::ZERO).unwrap_err().code, 1, "no file");
        fs::write(drafts.join("say \"hi\".md"), "---\ndestination: text\n---\n").unwrap();
        let err = open(&h, &c, Path::new("say \"hi\".md"), Path::new("/e"), None, Duration::ZERO).unwrap_err();
        assert_eq!((err.code, err.message.contains("double quote")), (2, true), "the requests quote the name");
        let outside = Caller { in_herdr: false, ..caller(drafts.to_str().unwrap()) };
        let err = open(&h, &outside, Path::new("x.md"), Path::new("/e"), None, Duration::ZERO).unwrap_err();
        assert_eq!(err.code, 3);
        let x = drafts.join("x.md");
        assert!(err.message.contains(&format!("\"/plugin/skills/draft-beside/scripts/draft-editor\" '{}'", x.display())), "{}", err.message);
        assert!(err.message.contains("we aren't in herdr") && err.message.contains("say \"edited\" in chat"), "{}", err.message);
        let _ = fs::remove_dir_all(drafts);
    }
}
