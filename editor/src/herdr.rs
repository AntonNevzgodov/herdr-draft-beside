// herdr, the terminal multiplexer the draft and the agent run in: its CLI
// and its JSON replies (one line each). Errors come as {"error": {"code",
// "message"}} on stderr.
use serde_json::Value;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq)]
pub struct HerdrError {
    pub code: String,
    pub message: String,
}

impl HerdrError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        HerdrError { code: code.to_string(), message: message.into() }
    }
}

/// The agent herdr recognises in a pane: its kind ("claude", "codex"), its
/// status (idle, working, blocked, done, unknown), and whether it's still
/// starting up
#[derive(Debug, Clone, PartialEq)]
pub struct AgentInfo {
    pub kind: Option<String>,
    pub status: String,
    pub starting: bool,
}

impl AgentInfo {
    pub fn from_reply(reply: &Value) -> Option<AgentInfo> {
        let a = reply.pointer("/result/agent")?;
        let kind = a.get("agent").and_then(Value::as_str).filter(|k| valid_kind(k)).map(str::to_string);
        let status = a.get("agent_status").and_then(Value::as_str).unwrap_or("").to_string();
        // present, and neither null nor false, only while the agent starts
        let starting = a.get("launch_pending").is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
        Some(AgentInfo { kind, status, starting })
    }
}

pub fn valid_kind(k: &str) -> bool {
    k.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

#[derive(Clone)]
pub struct Herdr {
    bin: String,
    env: Vec<(String, String)>,
}

impl Default for Herdr {
    fn default() -> Self {
        let bin = std::env::var("HERDR_BIN_PATH").ok().filter(|b| !b.is_empty()).unwrap_or_else(|| "herdr".into());
        Herdr { bin, env: Vec::new() }
    }
}

impl Herdr {
    /// A stand-in herdr (tests): its program and its environment
    #[cfg(test)]
    pub fn with(bin: impl Into<String>, env: Vec<(String, String)>) -> Self {
        Herdr { bin: bin.into(), env }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.bin);
        c.args(args);
        for (k, v) in &self.env {
            c.env(k, v);
        }
        c
    }

    /// Runs a command and reads its reply
    pub fn run(&self, args: &[&str]) -> Result<Value, HerdrError> {
        let out = self
            .command(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| HerdrError::new("herdr_missing", format!("can't run herdr: {e}")))?;
        reply(out.status.success(), &out.stdout, &out.stderr)
    }

    pub fn agent_get(&self, pane: &str) -> Result<AgentInfo, HerdrError> {
        let r = self.run(&["agent", "get", pane])?;
        AgentInfo::from_reply(&r).ok_or_else(|| HerdrError::new("agent_not_found", format!("no agent in pane {pane}")))
    }

    /// Waits until the pane's agent is in one of these states
    pub fn agent_wait_command(&self, pane: &str, until: &[&str]) -> Command {
        let mut args = vec!["agent", "wait", pane];
        for s in until {
            args.push("--until");
            args.push(s);
        }
        self.command(&args)
    }

    /// Sends the agent a prompt: never into a dialog the
    /// agent waits on, nor before it has started. The error's code says
    /// what to do: 3 (waiting on a prompt in its pane) and 4 (starting) are
    /// worth retrying, 5 (no agent there) and 1 (anything else) aren't.
    pub fn send(&self, pane: &str, name: &str, message: &str) -> Result<(), (i32, String)> {
        let fail = |e: HerdrError| (code_of(&e.code), format!("{}: {}", e.code, e.message));
        let info = self.agent_get(pane).map_err(fail)?;
        if info.status == "blocked" {
            return Err(fail(HerdrError::new("agent_blocked", format!("{name} is waiting on a prompt in its pane"))));
        }
        if info.starting {
            return Err(fail(HerdrError::new("agent_not_ready", format!("{name} is still starting"))));
        }
        self.run(&["agent", "prompt", pane, message]).map(|_| ()).map_err(fail)
    }
}

/// How to take a failed send, by herdr's error code
fn code_of(code: &str) -> i32 {
    match code {
        "agent_blocked" => 3,
        "agent_not_ready" | "agent_pane_busy" => 4,
        "agent_not_found" | "pane_not_found" => 5,
        _ => 1,
    }
}

/// A command's reply: its JSON, or the error it reports
pub fn reply(ok: bool, stdout: &[u8], stderr: &[u8]) -> Result<Value, HerdrError> {
    let parse = |b: &[u8]| -> Option<Value> {
        String::from_utf8_lossy(b).lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
    };
    if let Some(e) = parse(stderr).or_else(|| parse(stdout)).and_then(|v| v.get("error").cloned()) {
        let code = e.get("code").and_then(Value::as_str).unwrap_or("error");
        let message = e.get("message").and_then(Value::as_str).unwrap_or("");
        return Err(HerdrError::new(code, message));
    }
    if !ok {
        let text = String::from_utf8_lossy(stderr).trim().to_string();
        return Err(HerdrError::new("error", if text.is_empty() { "herdr failed".to_string() } else { text }));
    }
    parse(stdout).ok_or_else(|| HerdrError::new("error", "herdr gave no reply"))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The tests' stand-in herdr (tests/fake-herdr), answering from files in
    /// a fresh folder
    pub fn fake() -> (Herdr, PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("draft-editor-herdr-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fake-herdr/herdr");
        (Herdr::with(bin.to_string_lossy(), vec![("FAKE_HERDR_DIR".into(), dir.to_string_lossy().into())]), dir)
    }

    #[test]
    fn the_agent_in_a_pane_its_kind_and_status() {
        let (h, dir) = fake();
        std::fs::write(dir.join("agent"), "claude working\n").unwrap();
        assert_eq!(h.agent_get("w1:p1").unwrap(), AgentInfo { kind: Some("claude".into()), status: "working".into(), starting: false });
        std::fs::write(dir.join("agent"), "codex idle starting\n").unwrap();
        assert!(h.agent_get("w1:p1").unwrap().starting);
        std::fs::write(dir.join("agent"), "none\n").unwrap();
        assert_eq!(h.agent_get("w1:p1").unwrap_err().code, "agent_not_found");
    }

    #[test]
    fn a_prompt_goes_out_only_to_an_agent_ready_for_it() {
        let (h, dir) = fake();
        std::fs::write(dir.join("agent"), "claude idle\n").unwrap();
        assert_eq!(h.send("w1:p1", "Claude", "[draft] saved \"x\""), Ok(()));
        assert_eq!(std::fs::read_to_string(dir.join("prompts")).unwrap().trim(), "[draft] saved \"x\"");
        std::fs::write(dir.join("agent"), "claude blocked\n").unwrap();
        let (code, msg) = h.send("w1:p1", "Claude", "again").unwrap_err();
        assert_eq!((code, msg.as_str()), (3, "agent_blocked: Claude is waiting on a prompt in its pane"));
        std::fs::write(dir.join("agent"), "claude idle starting\n").unwrap();
        assert_eq!(h.send("w1:p1", "Claude", "again").unwrap_err().0, 4);
        std::fs::write(dir.join("agent"), "none\n").unwrap();
        assert_eq!(h.send("w1:p1", "Claude", "again").unwrap_err().0, 5);
        assert_eq!(std::fs::read_to_string(dir.join("prompts")).unwrap().lines().count(), 1, "nothing else sent");
    }
}
