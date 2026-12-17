// The clipboard: the system's through whichever tool the platform has
// (pbcopy, clip.exe and PowerShell under WSL, wl-clipboard, xclip, xsel),
// else the terminal's through OSC 52; and always one kept in the editor, so
// a copy pastes back here with no system clipboard at all.
use base64::Engine;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::JoinHandle;

/// What the clipboard asks of the machine, so tests can stand in for it
pub trait Host: Clone + Send + 'static {
    fn var(&self, name: &str) -> Option<String>;
    fn file(&self, path: &str) -> Option<String>;
    fn is_file(&self, path: &Path) -> bool;
    fn macos(&self) -> bool;
    /// Runs the program with this on its stdin; whether it succeeded
    fn feed(&self, prog: &Path, args: &[&str], input: &[u8]) -> bool;
    /// Runs the program; its stdout, when it succeeded
    fn read(&self, prog: &Path, args: &[&str]) -> Option<Vec<u8>>;
}

/// The real machine
#[derive(Clone, Copy, Default)]
pub struct System;

impl Host for System {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn file(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn macos(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn feed(&self, prog: &Path, args: &[&str], input: &[u8]) -> bool {
        // stdout and stderr go nowhere: xclip, xsel and wl-copy stay behind
        // to serve the selection, and a pipe they inherit would never close
        let child = Command::new(prog).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let Ok(mut child) = child else { return false };
        let wrote = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(input).is_ok());
        child.wait().is_ok_and(|s| s.success()) && wrote
    }

    fn read(&self, prog: &Path, args: &[&str]) -> Option<Vec<u8>> {
        let out = Command::new(prog).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        out.status.success().then_some(out.stdout)
    }
}

/// A system clipboard tool, in the order they're tried
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    Mac,
    Wsl,
    Wayland,
    Xclip,
    Xsel,
}

const POWERSHELL_PASTE: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw";

impl Backend {
    /// The program that copies, where it may be, and its arguments. WSL's
    /// Windows programs are on PATH unless appendWindowsPath is off.
    fn copier(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Backend::Mac => (&["pbcopy"], &[]),
            Backend::Wsl => (&["clip.exe", "/mnt/c/Windows/System32/clip.exe"], &[]),
            Backend::Wayland => (&["wl-copy"], &[]),
            Backend::Xclip => (&["xclip"], &["-selection", "clipboard"]),
            Backend::Xsel => (&["xsel"], &["--clipboard", "--input"]),
        }
    }

    fn paster(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Backend::Mac => (&["pbpaste"], &[]),
            Backend::Wsl => (
                &["powershell.exe", "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"],
                &["-NoProfile", "-NonInteractive", "-Command", POWERSHELL_PASTE],
            ),
            Backend::Wayland => (&["wl-paste"], &["--no-newline"]),
            Backend::Xclip => (&["xclip"], &["-selection", "clipboard", "-o"]),
            Backend::Xsel => (&["xsel"], &["--clipboard", "--output"]),
        }
    }

    /// What the copier reads: clip.exe takes UTF-8 for the console's code
    /// page and garbles anything past ASCII, so it gets UTF-16LE with a BOM
    fn encode(self, text: &str) -> Vec<u8> {
        match self {
            Backend::Wsl => utf16le(text),
            _ => text.as_bytes().to_vec(),
        }
    }

    /// The paster's output as text
    fn decode(self, out: Vec<u8>) -> Option<String> {
        let text = String::from_utf8(out).ok()?;
        Some(match self {
            Backend::Wsl => from_powershell(&text),
            _ => text,
        })
    }
}

/// Whether this Linux runs under WSL
pub fn wsl(h: &impl Host) -> bool {
    h.var("WSL_DISTRO_NAME").is_some_and(|v| !v.is_empty())
        || h.var("WSL_INTEROP").is_some_and(|v| !v.is_empty())
        || h.file("/proc/sys/kernel/osrelease").is_some_and(|r| r.to_lowercase().contains("microsoft"))
}

/// The tools this machine's environment points to, in the order to try
pub fn backends(h: &impl Host) -> Vec<Backend> {
    if h.macos() {
        return vec![Backend::Mac];
    }
    let set = |name| h.var(name).is_some_and(|v| !v.is_empty());
    let mut out = Vec::new();
    if wsl(h) {
        out.push(Backend::Wsl);
    }
    if set("WAYLAND_DISPLAY") {
        out.push(Backend::Wayland);
    }
    if set("DISPLAY") {
        out.extend([Backend::Xclip, Backend::Xsel]);
    }
    out
}

/// The first of these programs found: a path as it is, a name on PATH
fn find(h: &impl Host, progs: &[&str]) -> Option<PathBuf> {
    let path = h.var("PATH").unwrap_or_default();
    progs.iter().find_map(|p| {
        if p.contains('/') {
            Some(PathBuf::from(p)).filter(|p| h.is_file(p))
        } else {
            path.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(p)).find(|p| h.is_file(p))
        }
    })
}

/// The tools there are to copy with, each with its program found
fn copiers(h: &impl Host) -> Vec<(Backend, PathBuf)> {
    backends(h).into_iter().filter_map(|b| find(h, b.copier().0).map(|p| (b, p))).collect()
}

/// Copies with the system's tools, trying each in turn; the one that took it
fn copy_with(h: &impl Host, tools: &[(Backend, PathBuf)], text: &str) -> Option<Backend> {
    tools.iter().find(|(b, prog)| h.feed(prog, b.copier().1, &b.encode(text))).map(|(b, _)| *b)
}

/// The system clipboard's text, from the first tool that gives it
pub fn system_paste(h: &impl Host) -> Option<String> {
    backends(h).into_iter().find_map(|b| {
        let (progs, args) = b.paster();
        let prog = find(h, progs)?;
        b.decode(h.read(&prog, args)?)
    })
}

/// UTF-16LE with a BOM, line breaks as CRLF as Windows has them
pub fn utf16le(text: &str) -> Vec<u8> {
    let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut out = vec![0xff, 0xfe];
    out.extend(crlf.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

/// PowerShell's clipboard text as the editor keeps text: LF line breaks,
/// without the line break PowerShell ends its output with, or a BOM
pub fn from_powershell(out: &str) -> String {
    let text = out.strip_prefix('\u{feff}').unwrap_or(out).replace("\r\n", "\n");
    text.strip_suffix('\n').map(str::to_string).unwrap_or(text)
}

/// OSC 52: the terminal puts this on its clipboard
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64::engine::general_purpose::STANDARD.encode(text))
}

/// The editor's clipboard
pub struct Clipboard<H: Host> {
    host: H,
    internal: Option<String>,
    /// Set once the system's tools all failed a copy: later copies go to
    /// the terminal
    broken: Arc<AtomicBool>,
    copying: Option<JoinHandle<()>>,
}

impl<H: Host> Clipboard<H> {
    pub fn new(host: H) -> Self {
        Clipboard { host, internal: None, broken: Arc::new(AtomicBool::new(false)), copying: None }
    }

    /// Keeps the text and puts it on the system clipboard: with its tools
    /// on a thread, as clip.exe and PowerShell take a while; with none, by
    /// OSC 52 to the terminal
    pub fn copy(&mut self, text: &str, terminal: &mut impl Write) {
        self.internal = Some(text.to_string());
        let tools = copiers(&self.host);
        if tools.is_empty() || self.broken.load(Ordering::Relaxed) {
            let _ = terminal.write_all(osc52(text).as_bytes());
            let _ = terminal.flush();
            return;
        }
        self.wait();
        let (host, broken, text) = (self.host.clone(), self.broken.clone(), text.to_string());
        self.copying = Some(std::thread::spawn(move || {
            if copy_with(&host, &tools, &text).is_none() {
                broken.store(true, Ordering::Relaxed);
            }
        }));
    }

    /// The system clipboard's text, else what was last copied here
    pub fn paste(&mut self) -> Option<String> {
        // a copy still under way would be pasted over by the one before it
        self.wait();
        system_paste(&self.host).or_else(|| self.internal.clone())
    }

    /// Until the copy under way is done
    pub fn wait(&mut self) {
        if let Some(t) = self.copying.take() {
            let _ = t.join();
        }
    }
}

/// The machine the editor's clipboard talks to; in tests, one with no
/// clipboard tools, so they never reach the real clipboard
#[cfg(not(test))]
type Machine = System;
#[cfg(test)]
type Machine = tests::Bare;

static CLIPBOARD: LazyLock<Mutex<Clipboard<Machine>>> = LazyLock::new(|| Mutex::new(Clipboard::new(Machine::default())));

/// Copies to the editor's clipboard and the system's. Called between
/// frames, so OSC 52 lands where it can't break one.
pub fn copy(text: &str) {
    let mut c = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    if cfg!(test) {
        c.copy(text, &mut io::sink());
    } else {
        c.copy(text, &mut io::stdout());
    }
}

pub fn paste() -> Option<String> {
    CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner()).paste()
}

/// `draft-editor copy`: stdin onto the system clipboard; the exit code
pub fn command() -> i32 {
    let mut text = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut text) {
        eprintln!("draft-editor copy: can't read stdin: {e}");
        return 1;
    }
    match copy_command(&System, &text) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("draft-editor copy: {why}");
            1
        }
    }
}

/// Copies with the system's tools, or why it couldn't
fn copy_command(h: &impl Host, text: &str) -> Result<(), String> {
    // `draft-editor body` prints nothing for an unfinished draft, and that
    // mustn't wipe what's on the clipboard
    if text.trim().is_empty() {
        return Err("nothing to copy".into());
    }
    let tools = copiers(h);
    if tools.is_empty() {
        return Err("no clipboard tool found (pbcopy, clip.exe, wl-copy, xclip or xsel)".into());
    }
    match copy_with(h, &tools, text) {
        Some(_) => Ok(()),
        None => {
            let names: Vec<String> = tools.iter().map(|(_, p)| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            Err(format!("{} failed", names.join(", ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A machine with no clipboard tools
    #[derive(Clone, Default)]
    pub struct Bare;

    impl Host for Bare {
        fn var(&self, _: &str) -> Option<String> {
            None
        }
        fn file(&self, _: &str) -> Option<String> {
            None
        }
        fn is_file(&self, _: &Path) -> bool {
            false
        }
        fn macos(&self) -> bool {
            false
        }
        fn feed(&self, _: &Path, _: &[&str], _: &[u8]) -> bool {
            false
        }
        fn read(&self, _: &Path, _: &[&str]) -> Option<Vec<u8>> {
            None
        }
    }

    /// A made-up machine: its environment, files, programs on disk, which
    /// of them work, and what they were run with
    #[derive(Clone, Default)]
    struct Fake {
        vars: HashMap<String, String>,
        files: HashMap<String, String>,
        progs: Vec<String>,
        mac: bool,
        working: Vec<String>,
        pastes: HashMap<String, Vec<u8>>,
        fed: Arc<Mutex<Vec<(String, Vec<String>, Vec<u8>)>>>,
    }

    impl Fake {
        fn with(vars: &[(&str, &str)], progs: &[&str]) -> Self {
            let mut f = Fake::default();
            f.vars.insert("PATH".into(), "/usr/bin:/bin".into());
            for (k, v) in vars {
                f.vars.insert(k.to_string(), v.to_string());
            }
            f.progs = progs.iter().map(|p| if p.contains('/') { p.to_string() } else { format!("/usr/bin/{p}") }).collect();
            f.working = f.progs.clone();
            f
        }

        fn fed(&self) -> Vec<(String, Vec<String>, Vec<u8>)> {
            self.fed.lock().unwrap().clone()
        }
    }

    impl Host for Fake {
        fn var(&self, name: &str) -> Option<String> {
            self.vars.get(name).cloned()
        }
        fn file(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn is_file(&self, path: &Path) -> bool {
            self.progs.iter().any(|p| Path::new(p) == path)
        }
        fn macos(&self) -> bool {
            self.mac
        }
        fn feed(&self, prog: &Path, args: &[&str], input: &[u8]) -> bool {
            let prog = prog.to_string_lossy().into_owned();
            self.fed.lock().unwrap().push((prog.clone(), args.iter().map(|a| a.to_string()).collect(), input.to_vec()));
            self.working.contains(&prog)
        }
        fn read(&self, prog: &Path, _: &[&str]) -> Option<Vec<u8>> {
            let prog = prog.to_string_lossy().into_owned();
            if !self.working.contains(&prog) {
                return None;
            }
            self.pastes.get(&prog).cloned()
        }
    }

    #[test]
    fn the_environment_picks_the_tools_to_try() {
        use Backend::*;
        let mac = Fake { mac: true, ..Fake::with(&[("DISPLAY", ":0")], &[]) };
        assert_eq!(backends(&mac), vec![Mac]);
        assert_eq!(backends(&Fake::with(&[("WSL_DISTRO_NAME", "Ubuntu")], &[])), vec![Wsl]);
        assert_eq!(backends(&Fake::with(&[("WSL_INTEROP", "/run/WSL/1_interop")], &[])), vec![Wsl]);
        let mut by_kernel = Fake::with(&[], &[]);
        by_kernel.files.insert("/proc/sys/kernel/osrelease".into(), "5.15.167.4-Microsoft-standard-WSL2\n".into());
        assert_eq!(backends(&by_kernel), vec![Wsl], "the kernel's name, in any case");
        assert_eq!(
            backends(&Fake::with(&[("WSL_DISTRO_NAME", "Ubuntu"), ("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")], &[])),
            vec![Wsl, Wayland, Xclip, Xsel],
            "WSLg: Windows' clipboard first"
        );
        assert_eq!(backends(&Fake::with(&[("WAYLAND_DISPLAY", "wayland-0")], &[])), vec![Wayland]);
        assert_eq!(backends(&Fake::with(&[("DISPLAY", ":0")], &[])), vec![Xclip, Xsel]);
        assert_eq!(backends(&Fake::with(&[("DISPLAY", "")], &[])), vec![], "set but empty is unset");
        assert_eq!(backends(&Fake::with(&[], &[])), vec![], "over SSH or on a bare box: none");
    }

    #[test]
    fn a_copy_goes_to_the_first_tool_found_that_works() {
        let x11 = Fake::with(&[("DISPLAY", ":0")], &["xsel"]);
        let tools = copiers(&x11);
        assert_eq!(tools, vec![(Backend::Xsel, PathBuf::from("/usr/bin/xsel"))], "xclip isn't installed");
        assert_eq!(copy_with(&x11, &tools, "hi"), Some(Backend::Xsel));
        assert_eq!(x11.fed(), vec![("/usr/bin/xsel".into(), vec!["--clipboard".into(), "--input".into()], b"hi".to_vec())]);

        let mut broken = Fake::with(&[("DISPLAY", ":0")], &["xclip", "xsel"]);
        broken.working = vec!["/usr/bin/xsel".into()];
        assert_eq!(copy_with(&broken, &copiers(&broken), "hi"), Some(Backend::Xsel), "xclip failing: on to xsel");

        let wsl = Fake::with(&[("WSL_DISTRO_NAME", "Ubuntu"), ("PATH", "/usr/bin")], &["/mnt/c/Windows/System32/clip.exe"]);
        assert_eq!(copy_with(&wsl, &copiers(&wsl), "é"), Some(Backend::Wsl), "clip.exe off PATH, at its usual place");
        assert_eq!(wsl.fed()[0].2, vec![0xff, 0xfe, 0xe9, 0x00]);
    }

    #[test]
    fn clip_exe_gets_utf16le_with_a_bom_and_crlf() {
        assert_eq!(utf16le("a\nb"), vec![0xff, 0xfe, b'a', 0, b'\r', 0, b'\n', 0, b'b', 0]);
        assert_eq!(utf16le("x\r\ny"), utf16le("x\ny"), "a CRLF stays one");
        assert_eq!(utf16le("😀"), vec![0xff, 0xfe, 0x3d, 0xd8, 0x00, 0xde], "past the BMP: a surrogate pair");
    }

    #[test]
    fn powershells_paste_reads_as_lf_without_its_last_line_break() {
        assert_eq!(from_powershell("one\r\ntwo\r\n"), "one\ntwo");
        assert_eq!(from_powershell("ends in a break\r\n\r\n"), "ends in a break\n", "only PowerShell's own break goes");
        assert_eq!(from_powershell("\u{feff}é\r\n"), "é");
        assert_eq!(from_powershell(""), "");

        let mut wsl = Fake::with(&[("WSL_DISTRO_NAME", "Ubuntu")], &["powershell.exe"]);
        wsl.pastes.insert("/usr/bin/powershell.exe".into(), "a\r\nb\r\n".as_bytes().to_vec());
        assert_eq!(system_paste(&wsl).as_deref(), Some("a\nb"));
    }

    #[test]
    fn osc52_carries_the_text_in_base64() {
        assert_eq!(osc52("hi é"), "\x1b]52;c;aGkgw6k=\x07");
    }

    #[test]
    fn with_no_tools_a_copy_goes_to_the_terminal_and_pastes_back_from_the_editor() {
        let mut c = Clipboard::new(Fake::with(&[], &[]));
        let mut terminal = Vec::new();
        c.copy("draft", &mut terminal);
        assert_eq!(terminal, osc52("draft").into_bytes());
        assert_eq!(c.paste().as_deref(), Some("draft"));
    }

    #[test]
    fn a_working_tool_takes_the_copy_and_the_terminal_gets_nothing() {
        let mut mac = Fake { mac: true, ..Fake::with(&[], &["pbcopy", "pbpaste"]) };
        mac.pastes.insert("/usr/bin/pbpaste".into(), b"from elsewhere".to_vec());
        let mut c = Clipboard::new(mac.clone());
        let mut terminal = Vec::new();
        c.copy("draft", &mut terminal);
        c.wait();
        assert!(terminal.is_empty(), "no OSC 52 when a tool took it");
        assert_eq!(mac.fed()[0].2, b"draft");
        assert_eq!(c.paste().as_deref(), Some("from elsewhere"), "the system's clipboard first");
    }

    #[test]
    fn when_the_tools_fail_paste_uses_the_editors_copy_and_later_copies_the_terminal() {
        let mut x11 = Fake::with(&[("DISPLAY", ":1")], &["xclip"]);
        x11.working.clear();
        let mut c = Clipboard::new(x11);
        let mut terminal = Vec::new();
        c.copy("first", &mut terminal);
        c.wait();
        assert!(terminal.is_empty());
        assert_eq!(c.paste().as_deref(), Some("first"));
        c.copy("second", &mut terminal);
        assert_eq!(terminal, osc52("second").into_bytes());
    }

    #[test]
    fn the_copy_command_says_why_it_failed() {
        assert!(copy_command(&Fake::with(&[], &[]), "x").unwrap_err().starts_with("no clipboard tool found"));
        let mut x11 = Fake::with(&[("DISPLAY", ":0")], &["xclip", "xsel"]);
        x11.working.clear();
        assert_eq!(copy_command(&x11, "x"), Err("xclip, xsel failed".into()));
        assert_eq!(copy_command(&Fake::with(&[("WAYLAND_DISPLAY", "w")], &["wl-copy"]), "x"), Ok(()));
    }

    #[test]
    fn the_copy_command_leaves_the_clipboard_alone_with_nothing_to_copy() {
        let wayland = Fake::with(&[("WAYLAND_DISPLAY", "w")], &["wl-copy"]);
        assert_eq!(copy_command(&wayland, ""), Err("nothing to copy".into()));
        assert_eq!(copy_command(&wayland, " \n\t\n"), Err("nothing to copy".into()));
        assert!(wayland.fed().is_empty(), "no tool ran");
    }
}
