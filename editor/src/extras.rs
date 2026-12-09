// The optional extras: the agent's mascot and the services' own icons, both
// downloaded onto this machine only, into the data folder, outside the
// plugin, so plugin updates keep them. The plugin ships no such artwork.
//
// The mascot: an agent's emoji from slackmojis.com, one per state, kept in
// mascot/<agent>/src/ (or your own images there, a still PNG or an animated
// GIF each), built into a sprite sheet per state in mascot/<agent>/sheets/,
// listed in sheets.json, which the editor shows (mascot.rs).
//
// The icons: the services' site icons in icons/, which the editor prefers
// over the generic ones it carries.
//
// A draft offers each extra once, as a checklist: the marker file in the
// data folder lists the ones offered, "icons" and "mascot:<kind>" per agent.
// An empty marker stands for Claude's mascot and the icons.
use crate::imaging::{self, Image};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

    /// How many steps setting it up takes, for its progress
    pub fn steps(self, kind: &str) -> usize {
        match self {
            Extra::Mascot => mascot_sources(kind).count() + 1,
            Extra::Icons => ICONS.len(),
        }
    }
}

/// agent, state, slackmojis emoji (downloaded from
/// slackmojis.com/emojis/<emoji>/download)
const MASCOT: &[(&str, &str, &str)] = &[
    ("claude", "idle", "136563-claude-code"),
    ("claude", "working", "140615-claude-code"),
    ("claude", "done", "141357-claude-dancing"),
    ("claude", "fail", "138461-claude-fail"),
    ("codex", "idle", "136701-codex-cloud"),
    ("codex", "working", "136704-codex-loop"),
    ("codex", "done", "145254-codex-approved"),
    ("codex", "fail", "145251-codex-requested-changes"),
];
pub const MASCOT_AGENTS: &[&str] = &["claude", "codex"];
const STATES: [&str; 4] = ["idle", "working", "done", "fail"];

/// icon file, and the site whose icon it is or the image's own address:
/// mail.google.com's site icon is Google's G, and github.com's dark Octocat
/// vanishes on a dark terminal
const ICONS: &[(&str, &str)] = &[
    ("slack.png", "slack.com"),
    ("linear.png", "linear.app"),
    ("gmail.png", "https://ssl.gstatic.com/ui/v1/icons/mail/rfr/gmail.ico"),
    ("github.png", "https://github.githubassets.com/favicons/favicon-dark.png"),
    ("notion.png", "notion.so"),
];
const ICON_SIZE: usize = 64;

/// A mascot's slot is COLS x 1 cells; 16x31 px is a cell measured in Ghostty
const COLS: usize = 3;
const CELL: (usize, usize) = (16, 31);
/// How far from the agent's body colour a shade is snapped to it (0 to 1)
const BODY_FUZZ: f64 = 0.04;
/// Frames closer than this (imaging::difference) to the frame shown before
/// them look the same in the slot; slow shading changes, such as a gradient
/// drifting across an animation, differ by more and are kept
const ALIKE: f64 = 0.002;
/// The most frames a state keeps: the most the editor can address
const MAX_FRAMES: usize = 64;
/// The shortest a frame is shown for (ms); GIFs often leave it unset
const MIN_DELAY: u32 = 20;

pub fn data() -> PathBuf {
    crate::mascot::data_dir()
}

fn mascot_sources(kind: &str) -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> + '_ {
    MASCOT.iter().filter(move |(a, _, _)| *a == kind)
}

/// The extras not set up yet. The mascot is the agent's, for agents that
/// have one.
pub fn missing(data: &Path, kind: &str, has_mascot: bool) -> Vec<Extra> {
    let mut m = Vec::new();
    if has_mascot && mascot_sources(kind).next().is_some() && !data.join("mascot").join(kind).join("sheets.json").is_file() {
        m.push(Extra::Mascot);
    }
    let icons = fs::read_dir(data.join("icons"))
        .map(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "png")))
        .unwrap_or(false);
    if !icons {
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

/// Downloads a file's bytes
pub fn download(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "20", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

/// Sets up an extra: downloads it, and builds the mascot. `step` hears what
/// each step is about to do; what came of it, for the user.
pub fn set_up(data: &Path, extra: Extra, kind: &str, get: &dyn Fn(&str) -> Option<Vec<u8>>, step: &mut dyn FnMut(String)) -> Result<String, String> {
    match extra {
        Extra::Mascot => fetch_mascot(data, kind, false, get, step),
        Extra::Icons => fetch_icons(data, false, get, step),
    }
}

// ── the mascot ──────────────────────────────────────────────────────────────

fn mascot_dir(data: &Path, kind: &str) -> PathBuf {
    data.join("mascot").join(kind)
}

fn source(dir: &Path, state: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir.join("src"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_stem().is_some_and(|s| s == state))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Downloads the agent's emoji that aren't there yet (all of them with
/// force), then builds its sheets
pub fn fetch_mascot(data: &Path, kind: &str, force: bool, get: &dyn Fn(&str) -> Option<Vec<u8>>, step: &mut dyn FnMut(String)) -> Result<String, String> {
    let dir = mascot_dir(data, kind);
    fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    let mut failed = Vec::new();
    for (_, state, emoji) in mascot_sources(kind) {
        step(format!("{state} ({emoji})"));
        if !force && source(&dir, state).is_some() {
            continue;
        }
        // the format decides the extension; anything but a PNG or GIF is
        // refused
        let got = get(&format!("https://slackmojis.com/emojis/{emoji}/download")).and_then(|b| imaging::kind(&b).map(|k| (b, k)));
        match got {
            Some((bytes, ext)) => {
                while let Some(old) = source(&dir, state) {
                    if fs::remove_file(old).is_err() {
                        break;
                    }
                }
                fs::write(dir.join("src").join(format!("{state}.{ext}")), bytes).map_err(|e| e.to_string())?;
            }
            None => failed.push(format!("{state} ({emoji})")),
        }
    }
    step("building its sprite sheets".into());
    let built = build_mascot(data, kind)?;
    let mut said = format!("{} states", built.len());
    if !failed.is_empty() {
        said += &format!("; couldn't download {}", failed.join(", "));
    }
    Ok(said)
}

/// The agent's body colour, which near shades in its mascot snap to, so all
/// its mascots get the same colour whatever their source
fn body(kind: &str) -> Option<[u8; 3]> {
    let profiles: Value = serde_json::from_str(crate::assets::AGENTS).ok()?;
    let hex = profiles[kind]["mascot_body"].as_str()?.strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The frames cropped to the box around all their content (so animations
/// don't jiggle), padded to the slot's shape, centred, and scaled to its
/// exact pixel size, so the terminal shows them 1:1
fn fit(frames: &[Image], body: Option<[u8; 3]>) -> Vec<Image> {
    let (x0, y0, x1, y1) = imaging::bbox(frames);
    let (w, h) = (x1 - x0, y1 - y0);
    let ratio = (COLS * CELL.0) as f64 / CELL.1 as f64;
    let (ew, eh) = if w as f64 / h as f64 > ratio {
        (w, (w as f64 / ratio).round() as usize)
    } else {
        ((h as f64 * ratio).round() as usize, h)
    };
    frames
        .iter()
        .map(|f| {
            let mut img = imaging::crop(f, x0, y0, x1, y1);
            if let Some(rgb) = body {
                imaging::snap(&mut img, rgb, BODY_FUZZ);
            }
            imaging::scale(&imaging::pad(&img, ew.max(w), eh.max(h)), COLS * CELL.0, CELL.1)
        })
        .collect()
}

/// The frames without those that look like the one shown before them, and
/// the delays with theirs added to that one's
fn merge_alike(frames: Vec<Image>, delays: Vec<u32>) -> (Vec<Image>, Vec<u32>) {
    let mut kept: Vec<Image> = Vec::new();
    let mut kept_delays: Vec<u32> = Vec::new();
    for (frame, delay) in frames.into_iter().zip(delays) {
        if kept.last().is_some_and(|k| imaging::difference(k, &frame) < ALIKE) {
            *kept_delays.last_mut().unwrap() += delay;
        } else {
            kept.push(frame);
            kept_delays.push(delay);
        }
    }
    (kept, kept_delays)
}

/// At most MAX_FRAMES frames, evenly picked, each shown for the delays of
/// those it stands for
fn thin(frames: Vec<Image>, delays: Vec<u32>) -> (Vec<Image>, Vec<u32>) {
    let step = frames.len().div_ceil(MAX_FRAMES);
    let delays = delays.chunks(step).map(|c| c.iter().sum()).collect();
    (frames.into_iter().step_by(step).collect(), delays)
}

/// A state's sheet: its frames stacked, a slot-high row each, and their
/// delays
fn build_state(src: &Path, body: Option<[u8; 3]>) -> Result<(Image, Vec<u32>), String> {
    let (frames, delays) = imaging::load(src)?;
    let delays = delays.into_iter().map(|d| d.unwrap_or(0).max(MIN_DELAY)).collect();
    let (frames, delays) = merge_alike(fit(&frames, body), delays);
    let (frames, delays) = thin(frames, delays);
    Ok((imaging::stack(&frames), delays))
}

/// Builds the agent's sheets from the images in its src/: the states built,
/// with their frame counts and delays
pub fn build_mascot(data: &Path, kind: &str) -> Result<Vec<(String, usize, Vec<u32>)>, String> {
    let dir = mascot_dir(data, kind);
    let body = body(kind);
    let work = dir.join(".sheets");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut manifest = serde_json::Map::new();
        let mut built = Vec::new();
        for state in STATES {
            let Some(src) = source(&dir, state) else { continue };
            let (sheet, delays) = build_state(&src, body)?;
            imaging::save_png(&sheet, &work.join(format!("{state}.png")))?;
            let frames = delays.len();
            manifest.insert(state.into(), json!({"sheet": format!("sheets/{state}.png"), "frames": frames, "delays": delays, "cols": COLS}));
            built.push((state.to_string(), frames, delays));
        }
        if built.is_empty() {
            return Err(format!("no images in {}", dir.join("src").display()));
        }
        let _ = fs::remove_dir_all(dir.join("sheets"));
        fs::rename(&work, dir.join("sheets")).map_err(|e| e.to_string())?;
        fs::write(dir.join("sheets.json"), serde_json::to_string_pretty(&Value::Object(manifest)).unwrap()).map_err(|e| e.to_string())?;
        Ok(built)
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

/// Deletes the agent's mascot: its downloaded emoji and its sheets
pub fn remove_mascot(data: &Path, kind: &str) {
    let dir = mascot_dir(data, kind);
    for state in STATES {
        while let Some(src) = source(&dir, state) {
            if fs::remove_file(src).is_err() {
                break;
            }
        }
    }
    let _ = fs::remove_dir_all(dir.join("sheets"));
    let _ = fs::remove_file(dir.join("sheets.json"));
    let _ = fs::remove_dir(dir.join("src"));
    let _ = fs::remove_dir(&dir);
}

/// Brings older mascots up to date: one at the top of mascot/ is Claude's,
/// and its sources move into mascot/claude/ unless that holds one already;
/// one built as an image per frame (frames/, frames.json) is built again as
/// sprite sheets
pub fn migrate(data: &Path) {
    let base = data.join("mascot");
    if base.join("src").is_dir() && !base.join("claude").exists() && fs::create_dir_all(base.join("claude")).is_ok() {
        let _ = fs::rename(base.join("src"), base.join("claude/src"));
        let _ = fs::remove_dir_all(base.join("frames"));
        let _ = fs::remove_file(base.join("frames.json"));
    }
    for dir in fs::read_dir(&base).into_iter().flatten().flatten().map(|e| e.path()) {
        if !dir.join("src").is_dir() || dir.join("sheets.json").exists() || dir == base {
            continue;
        }
        let _ = fs::remove_dir_all(dir.join("frames"));
        let _ = fs::remove_file(dir.join("frames.json"));
        if let Some(kind) = dir.file_name().map(|n| n.to_string_lossy().to_string()) {
            let _ = build_mascot(data, &kind);
        }
    }
}

// ── the icons ───────────────────────────────────────────────────────────────

/// Downloads the services' icons that aren't there yet (all of them with
/// force), each a 64x64 PNG; one that can't be had keeps the generic icon
pub fn fetch_icons(data: &Path, force: bool, get: &dyn Fn(&str) -> Option<Vec<u8>>, step: &mut dyn FnMut(String)) -> Result<String, String> {
    let dir = data.join("icons");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut failed = Vec::new();
    for (file, source) in ICONS {
        let site = source.trim_start_matches("https://").split('/').next().unwrap_or(source);
        step(site.to_string());
        if !force && dir.join(file).is_file() {
            continue;
        }
        let url = if source.starts_with("http") {
            source.to_string()
        } else {
            // a service that gives any site's icon as a PNG of the size asked
            format!("https://www.google.com/s2/favicons?domain={source}&sz=128")
        };
        let icon = get(&url).and_then(|b| imaging::decode(&b).ok()).map(|(f, _)| imaging::scale(&f[0], ICON_SIZE, ICON_SIZE));
        match icon {
            Some(img) if imaging::save_png(&img, &dir.join(file)).is_ok() => {}
            _ => failed.push(site.to_string()),
        }
    }
    if failed.len() == ICONS.len() {
        let _ = fs::remove_dir(&dir);
        return Err("couldn't download any of them".into());
    }
    Ok(if failed.is_empty() { format!("{} icons", ICONS.len()) } else { format!("couldn't download {}", failed.join(", ")) })
}

/// Deletes the downloaded icons; the generic ones come back
pub fn remove_icons(data: &Path) {
    let dir = data.join("icons");
    for (file, _) in ICONS {
        let _ = fs::remove_file(dir.join(file));
    }
    let _ = fs::remove_dir(dir);
}

// ── the command line ────────────────────────────────────────────────────────

pub const USAGE: &str = "usage:
  draft-editor extras mascot [claude|codex]… [--force|--build|--remove]
      download the agents' emoji from slackmojis.com and build the mascot (every agent's when none is named);
      --force downloads them again, --build only builds from the images in mascot/<agent>/src/ (your own),
      --remove deletes the mascot
  draft-editor extras icons [--force|--remove]
      download the services' own icons; --force downloads them again, --remove brings back the generic ones";

/// `draft-editor extras …`; the exit status
pub fn command(args: &[&str]) -> i32 {
    let data = data();
    let usage = || {
        eprintln!("{USAGE}");
        2
    };
    let modes: Vec<&str> = args.iter().skip(1).filter(|a| a.starts_with("--")).copied().collect();
    let names: Vec<&str> = args.iter().skip(1).filter(|a| !a.starts_with("--")).copied().collect();
    if modes.len() > 1 {
        return usage();
    }
    let mode = modes.first().copied();
    let mut say = |s: String| println!("  {s}");
    match args.first() {
        Some(&"mascot") => {
            if names.iter().any(|n| !MASCOT_AGENTS.contains(n)) || !matches!(mode, None | Some("--force" | "--build" | "--remove")) {
                return usage();
            }
            let agents = if names.is_empty() { MASCOT_AGENTS.to_vec() } else { names };
            migrate(&data);
            let mut status = 0;
            for kind in agents {
                let done = match mode {
                    Some("--remove") => {
                        remove_mascot(&data, kind);
                        Ok("removed".to_string())
                    }
                    Some("--build") => build_mascot(&data, kind)
                        .map(|b| b.iter().map(|(s, n, _)| format!("{s} {n} frames")).collect::<Vec<_>>().join(", ")),
                    _ => {
                        println!("{kind}'s mascot:");
                        fetch_mascot(&data, kind, mode == Some("--force"), &download, &mut say)
                    }
                };
                match done {
                    Ok(s) => println!("{kind}'s mascot: {s}"),
                    Err(e) => {
                        eprintln!("{kind}'s mascot: {e}");
                        status = 1;
                    }
                }
            }
            status
        }
        Some(&"icons") if names.is_empty() => match mode {
            Some("--remove") => {
                remove_icons(&data);
                println!("Removed the downloaded icons; the generic ones are back.");
                0
            }
            None | Some("--force") => {
                println!("the services' icons:");
                match fetch_icons(&data, mode == Some("--force"), &download, &mut say) {
                    Ok(s) => {
                        println!("the services' icons: {s}");
                        0
                    }
                    Err(e) => {
                        eprintln!("the services' icons: {e}");
                        1
                    }
                }
            }
            _ => usage(),
        },
        _ => usage(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::tests::disc;
    use std::collections::HashMap;

    fn data(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("draft-editor-extras-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn encode(img: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        image::write_buffer_with_format(&mut std::io::Cursor::new(&mut out), &img.px, img.w as u32, img.h as u32, image::ExtendedColorType::Rgba8, image::ImageFormat::Png).unwrap();
        out
    }

    fn gif(frames: &[Image], delay_ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut out);
            for f in frames {
                let buf = image::RgbaImage::from_raw(f.w as u32, f.h as u32, f.px.clone()).unwrap();
                enc.encode_frame(image::Frame::from_parts(buf, 0, 0, image::Delay::from_numer_denom_ms(delay_ms, 1))).unwrap();
            }
        }
        out
    }

    fn recolour(img: &Image, rgb: [u8; 3]) -> Image {
        let mut out = img.clone();
        for p in out.px.chunks_exact_mut(4).filter(|p| p[3] == 255) {
            p[..3].copy_from_slice(&rgb);
        }
        out
    }

    fn sheets(d: &Path, kind: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(d.join("mascot").join(kind).join("sheets.json")).unwrap()).unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut n: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        n.sort();
        n
    }

    #[test]
    fn missing_extras_are_offered_once_per_agent() {
        let d = data("once");
        assert_eq!(to_offer(&d, "claude", true), vec![Extra::Mascot, Extra::Icons]);
        remember(&d, "claude", &[Extra::Mascot, Extra::Icons]);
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
    fn fetching_keeps_pngs_and_gifs_by_their_bytes_and_refuses_the_rest() {
        let d = data("fetch");
        let blue = disc([0x2e, 0x33, 0xff], 64);
        // slackmojis' downloads, by emoji: two images and a web page
        let files: HashMap<&str, Vec<u8>> = HashMap::from([
            ("136701-codex-cloud", encode(&blue)),
            ("136704-codex-loop", gif(&[blue.clone(), recolour(&blue, [0xff, 0x88, 0x00])], 100)),
            ("145254-codex-approved", b"<html>not found</html>".to_vec()),
        ]);
        let get = |url: &str| files.iter().find(|(e, _)| url.contains(*e)).map(|(_, b)| b.clone());
        let mut steps = Vec::new();
        let said = fetch_mascot(&d, "codex", false, &get, &mut |s| steps.push(s)).unwrap();
        assert_eq!(names(&d.join("mascot/codex/src")), vec!["idle.png", "working.gif"]);
        assert!(said.contains("couldn't download done (145254-codex-approved), fail (145251-codex-requested-changes)"), "{said}");
        assert_eq!(steps.len(), Extra::Mascot.steps("codex"), "{steps:?}");
        let s = sheets(&d, "codex");
        assert_eq!((s["idle"]["frames"].as_u64(), s["working"]["frames"].as_u64()), (Some(1), Some(2)));
        assert_eq!(s["working"]["delays"], json!([100, 100]));
        assert_eq!(s["idle"]["cols"], 3);
        let (sheet, _) = imaging::load(&d.join("mascot/codex/sheets/working.png")).unwrap();
        assert_eq!((sheet[0].w, sheet[0].h), (COLS * CELL.0, 2 * CELL.1), "a slot-sized row per frame");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn building_merges_frames_that_look_alike_and_keeps_at_most_64() {
        let d = data("build");
        let src = d.join("mascot/codex/src");
        fs::create_dir_all(&src).unwrap();
        let a = disc([0x2e, 0x33, 0xff], 64);
        // the same frame twice, then another
        fs::write(src.join("working.gif"), gif(&[a.clone(), a.clone(), recolour(&a, [0xff, 0x88, 0x00])], 200)).unwrap();
        build_mascot(&d, "codex").unwrap();
        assert_eq!(sheets(&d, "codex")["working"]["delays"], json!([400, 200]));
        // 100 frames, each different: at most 64 kept, every frame's time kept
        let frames: Vec<Image> = (0..100)
            .map(|k| {
                let mut f = Image::new(64, 64);
                for y in 0..64 {
                    let i = (y * 64 + k % 64) * 4;
                    f.px[i..i + 4].copy_from_slice(&[255, (k * 2) as u8, 0, 255]);
                }
                f.px[..4].copy_from_slice(&[0, 0, 0, 255]);
                f.px[(64 * 64 - 1) * 4..].copy_from_slice(&[0, 0, 0, 255]);
                f
            })
            .collect();
        fs::write(src.join("working.gif"), gif(&frames, 20)).unwrap();
        build_mascot(&d, "codex").unwrap();
        let s = sheets(&d, "codex");
        assert!(s["working"]["frames"].as_u64().unwrap() <= 64);
        let total: u64 = s["working"]["delays"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).sum();
        assert_eq!(total, 100 * 20);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn building_without_images_fails_and_remove_deletes_only_that_agent() {
        let d = data("remove");
        assert!(build_mascot(&d, "codex").unwrap_err().starts_with("no images in "));
        for kind in ["claude", "codex"] {
            fs::create_dir_all(d.join("mascot").join(kind).join("src")).unwrap();
            fs::write(d.join("mascot").join(kind).join("src/idle.png"), encode(&disc([1, 2, 3], 8))).unwrap();
            build_mascot(&d, kind).unwrap();
        }
        remove_mascot(&d, "codex");
        assert_eq!(names(&d.join("mascot")), vec!["claude"]);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn migrate_files_a_top_level_mascot_as_claudes_and_builds_old_ones() {
        let d = data("migrate");
        let m = d.join("mascot");
        fs::create_dir_all(m.join("src")).unwrap();
        fs::create_dir_all(m.join("frames")).unwrap();
        fs::write(m.join("src/idle.png"), encode(&disc([1, 2, 3], 8))).unwrap();
        fs::write(m.join("frames.json"), "{}").unwrap();
        migrate(&d);
        assert_eq!(names(&m), vec!["claude"]);
        assert_eq!(sheets(&d, "claude")["idle"]["frames"], 1, "built as sheets");
        fs::write(m.join("claude/sheets.json"), "{}").unwrap();
        migrate(&d);
        assert_eq!(fs::read_to_string(m.join("claude/sheets.json")).unwrap(), "{}", "a built one is left alone");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn icons_are_64_pixel_pngs_and_one_missing_keeps_its_generic_icon() {
        let d = data("icons");
        let get = |url: &str| (!url.contains("notion")).then(|| encode(&disc([10, 20, 30], 128)));
        let said = fetch_icons(&d, false, &get, &mut |_| {}).unwrap();
        assert_eq!(said, "couldn't download notion.so");
        let (img, _) = imaging::load(&d.join("icons/slack.png")).unwrap();
        assert_eq!((img[0].w, img[0].h), (64, 64));
        assert!(!d.join("icons/notion.png").exists());
        let none = data("icons-none");
        assert!(fetch_icons(&none, false, &|_| None, &mut |_| {}).is_err());
        remove_icons(&d);
        assert!(!d.join("icons").exists());
        let _ = fs::remove_dir_all(d);
        let _ = fs::remove_dir_all(none);
    }
}
