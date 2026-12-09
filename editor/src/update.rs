// Keeping the editor in step with the plugin: the plugin's version (its
// .claude-plugin/plugin.json, two folders up from the skill's) names the
// editor release it goes with. When this editor is another version, it
// offers to download that release into the data folder, where
// scripts/install.sh keeps it (bin/<version>/draft-editor), and to reopen the
// draft in it.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The skill's folder: DRAFT_SKILL (scripts/draft-editor passes it on),
/// else the skill's in the plugin's repository the editor was built in
pub fn skill_dir() -> Option<PathBuf> {
    if let Some(s) = std::env::var_os("DRAFT_SKILL").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(s));
    }
    let exe = std::env::current_exe().ok()?;
    let real = fs::canonicalize(&exe).unwrap_or_else(|_| exe.clone());
    [exe, real]
        .iter()
        .flat_map(|p| p.ancestors())
        .map(|d| d.join("skills/draft-beside"))
        .find(|s| s.join("scripts/install.sh").is_file())
}

fn plugin_root(skill: &Path) -> PathBuf {
    skill.join("../..")
}

/// The plugin's version, from its manifest
pub fn plugin_version(skill: &Path) -> Option<String> {
    let text = fs::read_to_string(plugin_root(skill).join(".claude-plugin/plugin.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str().map(str::to_string)
}

/// A build of the plugin's checkout, which the plugin runs instead of a
/// release; such an editor is brought up to date by building it again
pub fn local_build(skill: &Path) -> Option<PathBuf> {
    let b = plugin_root(skill).join("editor/target/release/draft-editor");
    b.is_file().then_some(b)
}

/// What the plugin wants that this editor isn't: its version
pub fn wanted(skill: &Path) -> Option<String> {
    plugin_version(skill).filter(|v| v != VERSION)
}

/// The release build for this system, as Rust names it
fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-musl"),
        _ => None,
    }
}

/// Where a version is installed
pub fn installed(version: &str) -> PathBuf {
    crate::mascot::data_dir().join("bin").join(version).join("draft-editor")
}

/// How far a download is: bytes in, and of how many when known
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

fn releases() -> String {
    // DRAFT_RELEASES stands in for the releases' download address (tests)
    std::env::var("DRAFT_RELEASES")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://github.com/AntonNevzgodov/herdr-draft-beside/releases/download".into())
}

fn curl(args: &[&str]) -> Option<String> {
    let out = Command::new("curl").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn sha256(file: &Path) -> Option<String> {
    let f = file.to_string_lossy();
    let out = Command::new("shasum")
        .args(["-a", "256", &f])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .or_else(|| Command::new("sha256sum").arg(&*f).output().ok().filter(|o| o.status.success()))?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().map(str::to_string)
}

/// Downloads the version's release build, checks it against its checksum
/// and installs it, telling `progress` how far it is; the installed editor
pub fn download(version: &str, progress: Arc<Mutex<Progress>>) -> Result<PathBuf, String> {
    let target = target().ok_or_else(|| format!("there's no release build for {} {}", std::env::consts::OS, std::env::consts::ARCH))?;
    let url = format!("{}/v{version}/draft-editor-{target}.tar.gz", releases());
    let bin = installed(version);
    let dir = bin.parent().unwrap().to_path_buf();
    let tmp = dir.join(".download");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
    let result = (|| {
        // the size from the response's headers, the last one after redirects
        let total = curl(&["-fsSIL", "--max-time", "20", &url]).and_then(|h| {
            h.lines().filter_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string())).last()?.parse().ok()
        });
        progress.lock().unwrap().total = total;
        let part = tmp.join("editor.tar.gz");
        let mut child = Command::new("curl")
            .args(["-fsSL", "--max-time", "300", &url, "-o"])
            .arg(&part)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("can't run curl: {e}"))?;
        let status = loop {
            progress.lock().unwrap().done = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
                break s;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        progress.lock().unwrap().done = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if !status.success() {
            return Err(format!("no release build of version {version} was found"));
        }
        let want = curl(&["-fsSL", "--max-time", "30", &format!("{url}.sha256")])
            .and_then(|s| s.split_whitespace().next().map(str::to_string))
            .ok_or_else(|| "couldn't download its checksum".to_string())?;
        if sha256(&part).as_deref() != Some(want.as_str()) {
            return Err("the download doesn't match its checksum".into());
        }
        let ok = Command::new("tar").arg("-xzf").arg(&part).arg("-C").arg(&tmp).arg("draft-editor").status().is_ok_and(|s| s.success());
        if !ok {
            return Err("couldn't unpack the download".into());
        }
        fs::rename(tmp.join("draft-editor"), &bin).map_err(|e| format!("can't install it: {e}"))?;
        Ok(bin.clone())
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// A progress bar `width` cells wide: the filled cells and the rest
pub fn bar(p: Progress, width: usize) -> (usize, String) {
    let mb = |b: u64| b as f64 / 1_000_000.0;
    match p.total.filter(|t| *t > 0) {
        Some(t) => {
            let done = p.done.min(t);
            let filled = (done as u128 * width as u128 / t as u128) as usize;
            (filled, format!("{:>3}%  {:.1} / {:.1} MB", done * 100 / t, mb(done), mb(t)))
        }
        None => (0, format!("{:.1} MB", mb(p.done))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, version: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("draft-editor-update-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".claude-plugin")).unwrap();
        fs::create_dir_all(root.join("skills/draft-beside")).unwrap();
        fs::write(root.join(".claude-plugin/plugin.json"), format!("{{\"name\": \"draft-beside\", \"version\": \"{version}\"}}")).unwrap();
        root
    }

    #[test]
    fn the_plugin_wants_its_own_version_of_the_editor() {
        let root = plugin("wants", "9.9.9");
        let skill = root.join("skills/draft-beside");
        assert_eq!(wanted(&skill), Some("9.9.9".into()));
        assert_eq!(local_build(&skill), None);
        fs::write(root.join(".claude-plugin/plugin.json"), format!("{{\"version\": \"{VERSION}\"}}")).unwrap();
        assert_eq!(wanted(&skill), None, "the same version");
        fs::create_dir_all(root.join("editor/target/release")).unwrap();
        fs::write(root.join("editor/target/release/draft-editor"), "").unwrap();
        assert!(local_build(&skill).is_some(), "a checkout's own build");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_bar_fills_with_the_download() {
        assert_eq!(bar(Progress { done: 1_300_000, total: Some(2_600_000) }, 20), (10, " 50%  1.3 / 2.6 MB".to_string()));
        assert_eq!(bar(Progress { done: 2_600_000, total: Some(2_600_000) }, 20).0, 20);
        assert_eq!(bar(Progress { done: 500_000, total: None }, 20), (0, "0.5 MB".to_string()));
    }
}
