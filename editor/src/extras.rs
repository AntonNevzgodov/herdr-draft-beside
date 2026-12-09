// The optional extras a draft offers once, as a checklist over the draft: the
// agent's mascot and the services' own icons. They're downloaded by the
// skill's fetch scripts (scripts/fetch-mascot.sh, scripts/fetch-icons.sh)
// into the data folder, outside the plugin, so plugin updates keep them.
//
// Each is offered once: the marker file in the data folder lists the ones
// offered, "icons" and "mascot:<kind>" per agent. An empty marker stands for
// Claude's mascot and the icons.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extra {
    Mascot,
    Icons,
}

impl Extra {
    fn key(self, kind: &str) -> String {
        match self {
            Extra::Mascot => format!("mascot:{kind}"),
            Extra::Icons => "icons".into(),
        }
    }

    pub fn label(self, agent: &str) -> String {
        match self {
            Extra::Mascot => format!("{agent}'s mascot on its box"),
            Extra::Icons => "The services' own icons".into(),
        }
    }
}

/// The extras not set up yet. The mascot is the agent's, for agents that
/// have one; the icons need macOS (fetch-icons.sh converts them with sips).
pub fn missing(data: &Path, kind: &str, has_mascot: bool) -> Vec<Extra> {
    let mut m = Vec::new();
    if has_mascot && !data.join("mascot").join(kind).join("sheets.json").is_file() {
        m.push(Extra::Mascot);
    }
    let icons = fs::read_dir(data.join("icons"))
        .map(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "png")))
        .unwrap_or(false);
    if !icons && Path::new("/usr/bin/sips").is_file() {
        m.push(Extra::Icons);
    }
    m
}

fn offered_keys(data: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(data.join("extras-offered")).ok()?;
    if text.trim().is_empty() {
        return Some(vec!["mascot:claude".into(), "icons".into()]);
    }
    Some(text.lines().map(str::to_string).collect())
}

/// The extras to offer: missing, and not offered before
pub fn to_offer(data: &Path, kind: &str, has_mascot: bool) -> Vec<Extra> {
    let offered = offered_keys(data).unwrap_or_default();
    missing(data, kind, has_mascot).into_iter().filter(|e| !offered.contains(&e.key(kind))).collect()
}

/// Notes them as offered. A data folder that can't be written to only means
/// they're offered again.
pub fn remember(data: &Path, kind: &str, extras: &[Extra]) {
    let mut keys = offered_keys(data).unwrap_or_default();
    for e in extras {
        let k = e.key(kind);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    if fs::create_dir_all(data).is_ok() {
        let _ = fs::write(data.join("extras-offered"), keys.join("\n") + "\n");
    }
}

/// The skill's scripts folder: DRAFT_SKILL's (the skill's folder, which
/// `draft-editor open` passes on), else the skill's in the plugin's
/// repository the editor was built in
pub fn scripts_dir() -> Option<PathBuf> {
    if let Some(skill) = std::env::var_os("DRAFT_SKILL").filter(|s| !s.is_empty()) {
        let s = PathBuf::from(skill).join("scripts");
        if s.join("fetch-mascot.sh").is_file() {
            return Some(s);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let real = fs::canonicalize(&exe).unwrap_or_else(|_| exe.clone());
    [exe, real].iter().flat_map(|p| p.ancestors()).map(|dir| dir.join("skills/draft-beside/scripts")).find(|s| s.join("fetch-mascot.sh").is_file())
}

/// Downloads the extra; on failure, why, from the script's last words
pub fn fetch(scripts: &Path, extra: Extra, kind: &str) -> Result<(), String> {
    let mut c = Command::new("bash");
    match extra {
        Extra::Mascot => c.arg(scripts.join("fetch-mascot.sh")).arg(kind),
        Extra::Icons => c.arg(scripts.join("fetch-icons.sh")),
    };
    let out = c.stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it failed").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("draft-editor-extras-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn icons_offered() -> bool {
        Path::new("/usr/bin/sips").is_file()
    }

    #[test]
    fn missing_extras_are_offered_once_per_agent() {
        let d = data("once");
        let mut want = vec![Extra::Mascot];
        if icons_offered() {
            want.push(Extra::Icons);
        }
        assert_eq!(to_offer(&d, "claude", true), want);
        remember(&d, "claude", &want);
        assert_eq!(to_offer(&d, "claude", true), vec![]);
        assert_eq!(to_offer(&d, "codex", true), vec![Extra::Mascot], "another agent's mascot is offered too");
        assert_eq!(to_offer(&d, "newbot", false), vec![], "an agent without a mascot");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn an_empty_marker_stands_for_claudes_mascot_and_the_icons() {
        let d = data("empty");
        fs::write(d.join("extras-offered"), "").unwrap();
        assert_eq!(to_offer(&d, "claude", true), vec![]);
        assert_eq!(to_offer(&d, "codex", true), vec![Extra::Mascot]);
        remember(&d, "codex", &[Extra::Mascot]);
        assert_eq!(fs::read_to_string(d.join("extras-offered")).unwrap(), "mascot:claude\nicons\nmascot:codex\n");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn extras_already_there_are_not_offered() {
        let d = data("there");
        fs::create_dir_all(d.join("mascot/claude")).unwrap();
        fs::write(d.join("mascot/claude/sheets.json"), "{}").unwrap();
        fs::create_dir_all(d.join("icons")).unwrap();
        fs::write(d.join("icons/slack.png"), "").unwrap();
        assert_eq!(missing(&d, "claude", true), vec![]);
        let _ = fs::remove_dir_all(d);
    }
}
