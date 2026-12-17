// Keeping the editor in step with the plugin: the plugin's version (its
// .claude-plugin/plugin.json, two folders up from the skill's) names the
// editor release it goes with. When this editor is another version, it
// offers to install that release in the data folder (bin/<version>/
// draft-editor) and to reopen the draft in it. The skill's scripts/install.sh
// does the installing, as it does for a draft's first editor; the editor
// follows its download for the progress bar.
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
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

/// The plugin's manifest, which names its version
pub fn manifest(skill: &Path) -> PathBuf {
    plugin_root(skill).join(".claude-plugin/plugin.json")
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

/// Where a version is installed in the data folder
pub fn installed(data: &Path, version: &str) -> PathBuf {
    data.join("bin").join(version).join("draft-editor")
}

/// How far a download is: bytes in, and of how many when known
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

/// The skill's scripts/install.sh, which installs the plugin's version in
/// the data folder and prints the installed editor
pub fn install_command(skill: &Path) -> Command {
    Command::new(skill.join("scripts/install.sh"))
}

/// A fresh folder for one download's files, of this process alone
fn work_dir() -> std::io::Result<PathBuf> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("draft-editor-download-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Runs `install` (install_command), telling `progress` how far its
/// download is and calling `wake` whenever that moves on; the installed
/// editor, or install.sh's own word on what went wrong
pub fn download(mut install: Command, progress: Arc<Mutex<Progress>>, wake: &dyn Fn()) -> Result<PathBuf, String> {
    let work = work_dir().map_err(|e| format!("can't make a folder for the download: {e}"))?;
    let archive = work.join("editor.tar.gz");
    let result = (|| {
        let mut child = install
            .env("DRAFT_DOWNLOAD", &archive)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't run install.sh: {e}"))?;
        let size = archive.with_extension("gz.size");
        let mut shown = Progress::default();
        let status = loop {
            let finished = child.try_wait().map_err(|e| e.to_string())?;
            let now = Progress {
                done: fs::metadata(&archive).map(|m| m.len()).unwrap_or(0),
                total: fs::read_to_string(&size).ok().and_then(|s| s.trim().parse().ok()),
            };
            if now != shown {
                shown = now;
                *progress.lock().unwrap() = now;
                wake();
            }
            if let Some(s) = finished {
                break s;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        // what it prints is a line or two, well within the pipes' buffers
        let (mut out, mut err) = (String::new(), String::new());
        if let Some(mut o) = child.stdout.take() {
            let _ = o.read_to_string(&mut out);
        }
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let last = |s: &str| s.lines().map(str::trim).rev().find(|l| !l.is_empty()).unwrap_or("").to_string();
        let (out, err) = (last(&out), last(&err));
        if status.success() && !out.is_empty() {
            Ok(PathBuf::from(out))
        } else if err.is_empty() {
            Err(format!("install.sh failed ({status})"))
        } else {
            Err(err)
        }
    })();
    let _ = fs::remove_dir_all(&work);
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

    /// A copy of the plugin at version 1.2.3 with the skill's install.sh,
    /// and a release of it in its releases/ whose editor prints "editor
    /// v1.2.3"; the plugin and the release's archive
    fn release(name: &str) -> (PathBuf, PathBuf) {
        let root = plugin(name, "1.2.3");
        // install.sh reads the version from its own line, as the manifest has it
        fs::write(root.join(".claude-plugin/plugin.json"), "{\n  \"name\": \"draft-beside\",\n  \"version\": \"1.2.3\"\n}\n").unwrap();
        let scripts = root.join("skills/draft-beside/scripts");
        fs::create_dir_all(&scripts).unwrap();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        fs::copy(repo.join("skills/draft-beside/scripts/install.sh"), scripts.join("install.sh")).unwrap();
        let build = root.join("build");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("draft-editor"), "#!/bin/sh\necho editor v1.2.3\n").unwrap();
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "aarch64-apple-darwin",
            ("macos", _) => "x86_64-apple-darwin",
            (_, "x86_64") => "x86_64-unknown-linux-musl",
            _ => "aarch64-unknown-linux-musl",
        };
        let dir = root.join("releases/v1.2.3");
        fs::create_dir_all(&dir).unwrap();
        let asset = dir.join(format!("draft-editor-{target}.tar.gz"));
        assert!(Command::new("tar").arg("-czf").arg(&asset).arg("-C").arg(&build).arg("draft-editor").status().unwrap().success());
        let sum = Command::new("sh").arg("-c").arg("shasum -a 256 \"$0\" 2>/dev/null || sha256sum \"$0\"").arg(&asset).output().unwrap();
        let sum = String::from_utf8_lossy(&sum.stdout).split_whitespace().next().unwrap().to_string();
        fs::write(dir.join(format!("draft-editor-{target}.tar.gz.sha256")), format!("{sum}  draft-editor-{target}.tar.gz\n")).unwrap();
        (root, asset)
    }

    /// install.sh run as the editor runs it, with the plugin's data folder
    /// and releases
    fn install(root: &Path) -> Command {
        let mut c = install_command(&root.join("skills/draft-beside"));
        c.env("XDG_DATA_HOME", root.join("data")).env("DRAFT_RELEASES", format!("file://{}", root.join("releases").display()));
        c
    }

    fn names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect()
    }

    #[test]
    fn a_download_installs_the_plugins_release_and_shows_how_far_it_is() {
        let (root, asset) = release("download");
        let progress = Arc::new(Mutex::new(Progress::default()));
        let wakes = AtomicUsize::new(0);
        let got = download(install(&root), progress.clone(), &|| {
            wakes.fetch_add(1, Ordering::SeqCst);
        });
        let bin = installed(&root.join("data/draft-beside"), "1.2.3");
        assert_eq!(got, Ok(bin.clone()));
        assert_eq!(String::from_utf8_lossy(&Command::new(&bin).output().unwrap().stdout), "editor v1.2.3\n");
        let size = fs::metadata(&asset).unwrap().len();
        assert_eq!(*progress.lock().unwrap(), Progress { done: size, total: Some(size) });
        assert!(wakes.load(Ordering::SeqCst) > 0, "the loop is woken");
        assert_eq!(names(bin.parent().unwrap()), vec!["draft-editor"], "nothing else left behind");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_download_not_matching_its_checksum_or_missing_is_refused() {
        let (root, asset) = release("refused");
        let sum = PathBuf::from(format!("{}.sha256", asset.display()));
        fs::write(&sum, format!("{:064}  x\n", 0)).unwrap();
        let bin = installed(&root.join("data/draft-beside"), "1.2.3");
        let err = download(install(&root), Arc::default(), &|| {}).unwrap_err();
        assert_eq!(err, "the download doesn't match its checksum; not installed");
        assert!(!bin.exists(), "not installed");
        assert_eq!(names(bin.parent().unwrap()), Vec::<String>::new(), "nothing left behind");
        fs::remove_dir_all(root.join("releases")).unwrap();
        let err = download(install(&root), Arc::default(), &|| {}).unwrap_err();
        assert!(err.starts_with("couldn't download file://"), "{err}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn two_drafts_updating_at_once_both_get_the_editor() {
        let (root, _) = release("together");
        let results: Vec<_> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..2).map(|_| s.spawn(|| download(install(&root), Arc::default(), &|| {}))).collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        let bin = installed(&root.join("data/draft-beside"), "1.2.3");
        assert_eq!(results, vec![Ok(bin.clone()), Ok(bin.clone())]);
        assert_eq!(String::from_utf8_lossy(&Command::new(&bin).output().unwrap().stdout), "editor v1.2.3\n");
        assert_eq!(names(bin.parent().unwrap()), vec!["draft-editor"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_bar_fills_with_the_download() {
        assert_eq!(bar(Progress { done: 1_300_000, total: Some(2_600_000) }, 20), (10, " 50%  1.3 / 2.6 MB".to_string()));
        assert_eq!(bar(Progress { done: 2_600_000, total: Some(2_600_000) }, 20).0, 20);
        assert_eq!(bar(Progress { done: 500_000, total: None }, 20), (0, "0.5 MB".to_string()));
    }
}
