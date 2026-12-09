// Records scroll gestures as the editor receives them, each labelled with
// what it was meant to be, to choose how the editor tells a sideways swipe
// from a scroll of the draft. A gesture ends after a rest; then V (meant to
// scroll the draft up or down) or H (meant sideways) labels it, X drops it,
// Q quits. Each labelled gesture is one JSON line in the output file: its
// label and its steps, each with its time from the gesture's start (ms),
// its direction (U D L R), the pointer's cell and the modifier keys held.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, MouseEventKind};
use ratatui::crossterm::{execute, terminal};
use std::fs::OpenOptions;
use std::io::{stdout, Write};
use std::time::{Duration, Instant};

const REST: Duration = Duration::from_millis(300);

struct Step {
    t: u128,
    dir: char,
    x: u16,
    y: u16,
    mods: String,
}

fn summary(steps: &[Step]) -> String {
    let n = |d| steps.iter().filter(|s| s.dir == d).count();
    let ms = steps.last().map_or(0, |s| s.t);
    format!("{} steps in {ms} ms: ↓{} ↑{} →{} ←{}", steps.len(), n('D'), n('U'), n('R'), n('L'))
}

fn draw(out: &mut impl Write, lines: &[String]) -> std::io::Result<()> {
    write!(out, "\x1b[2J\x1b[H")?;
    for l in lines {
        write!(out, "{l}\r\n")?;
    }
    out.flush()
}

fn main() -> std::io::Result<()> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: gesture-lab OUTPUT.jsonl");
        std::process::exit(2);
    };
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    terminal::enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, terminal::EnterAlternateScreen)?;
    // the editor's mouse reporting: clicks, drags and the wheel
    out.write_all(b"\x1b[?1000h\x1b[?1002h\x1b[?1006h")?;

    let intro = [
        "Gesture lab: scroll here with the touchpad, the way you would in the editor.".to_string(),
        "After each gesture: V = meant to scroll the document up/down,".to_string(),
        "                    H = meant to scroll sideways, X = drop it, Q = quit.".to_string(),
        String::new(),
    ];
    let mut log: Vec<String> = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut start = Instant::now();
    let mut last = Instant::now();
    let mut waiting = false;
    let (mut v_count, mut h_count) = (0, 0);
    let status = |steps: &[Step], waiting: bool| {
        if waiting {
            format!("{}  → V, H or X?", summary(steps))
        } else if steps.is_empty() {
            "waiting for a gesture…".to_string()
        } else {
            format!("recording… {}", summary(steps))
        }
    };
    let screen = |log: &[String], s: String, v: usize, h: usize| {
        let mut lines = intro.to_vec();
        lines.push(format!("recorded: {v} up/down, {h} sideways   (saved to the output file)"));
        lines.push(String::new());
        lines.push(s);
        lines.push(String::new());
        lines.extend(log.iter().rev().take(20).cloned());
        lines
    };
    draw(&mut out, &screen(&log, status(&steps, waiting), v_count, h_count))?;
    loop {
        let timeout = if !steps.is_empty() && !waiting { REST.saturating_sub(last.elapsed()) } else { Duration::from_secs(3600) };
        if !event::poll(timeout)? {
            if !steps.is_empty() && !waiting {
                waiting = true;
                draw(&mut out, &screen(&log, status(&steps, waiting), v_count, h_count))?;
            }
            continue;
        }
        match event::read()? {
            Event::Mouse(m) => {
                let dir = match m.kind {
                    MouseEventKind::ScrollUp => 'U',
                    MouseEventKind::ScrollDown => 'D',
                    MouseEventKind::ScrollLeft => 'L',
                    MouseEventKind::ScrollRight => 'R',
                    _ => continue,
                };
                if waiting {
                    continue;
                }
                if steps.is_empty() {
                    start = Instant::now();
                }
                last = Instant::now();
                steps.push(Step { t: start.elapsed().as_millis(), dir, x: m.column, y: m.row, mods: format!("{:?}", m.modifiers) });
                draw(&mut out, &screen(&log, status(&steps, waiting), v_count, h_count))?;
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let label = match k.code {
                    KeyCode::Char('q') | KeyCode::Char('Q') => break,
                    KeyCode::Char('v') | KeyCode::Char('V') => "v",
                    KeyCode::Char('h') | KeyCode::Char('H') => "h",
                    KeyCode::Char('x') | KeyCode::Char('X') => "x",
                    _ => continue,
                };
                if steps.is_empty() {
                    continue;
                }
                if label != "x" {
                    let events: Vec<String> = steps
                        .iter()
                        .map(|s| format!(r#"{{"t":{},"d":"{}","x":{},"y":{},"m":"{}"}}"#, s.t, s.dir, s.x, s.y, s.mods))
                        .collect();
                    writeln!(file, r#"{{"label":"{label}","steps":[{}]}}"#, events.join(","))?;
                    file.flush()?;
                    if label == "v" { v_count += 1 } else { h_count += 1 }
                    log.push(format!("{}  {}", if label == "v" { "up/down " } else { "sideways" }, summary(&steps)));
                } else {
                    log.push(format!("dropped   {}", summary(&steps)));
                }
                steps.clear();
                waiting = false;
                draw(&mut out, &screen(&log, status(&steps, waiting), v_count, h_count))?;
            }
            _ => {}
        }
    }
    out.write_all(b"\x1b[?1006l\x1b[?1002l\x1b[?1000l")?;
    execute!(out, terminal::LeaveAlternateScreen)?;
    terminal::disable_raw_mode()
}
