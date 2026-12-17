// The agent's mascot in its box's title, with kitty graphics Unicode
// placeholders: each sprite sheet is sent to the terminal once as a virtual
// placement (U=1, cols x rows cells); text cells holding U+10EEEE whose
// 24-bit foreground colour is the image id then show it. A cell's diacritics
// name the image row and column it shows, so a sheet, its frames stacked one
// cell row each, animates by changing the row alone, and redraws never
// disturb the image. The sheets (mascot/<kind>/sheets.json in the data
// folder) are built by extras.rs.
use base64::Engine;
use ratatui::style::{Color, Style};
use ratatui::text::Span;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

const PH: char = '\u{10EEEE}';

/// Kitty's row/column diacritics, in order (its rowcolumn-diacritics.txt),
/// the first 64 of them: a sheet has at most this many frames
const DIACRITICS: [u32; 64] = [
    0x0305, 0x030D, 0x030E, 0x0310, 0x0312, 0x033D, 0x033E, 0x033F, 0x0346, 0x034A, 0x034B, 0x034C, 0x0350, 0x0351,
    0x0352, 0x0357, 0x035B, 0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369, 0x036A, 0x036B, 0x036C, 0x036D,
    0x036E, 0x036F, 0x0483, 0x0484, 0x0485, 0x0486, 0x0487, 0x0592, 0x0593, 0x0594, 0x0595, 0x0597, 0x0598, 0x0599,
    0x059C, 0x059D, 0x059E, 0x059F, 0x05A0, 0x05A1, 0x05A8, 0x05A9, 0x05AB, 0x05AC, 0x05AF, 0x05C4, 0x0610, 0x0611,
    0x0612, 0x0613, 0x0614, 0x0615, 0x0616, 0x0617, 0x0657, 0x0658,
];

fn diacritic(n: usize) -> char {
    char::from_u32(DIACRITICS[n]).unwrap_or('\u{0305}')
}

/// One row of an image, cols cells wide: the row and column-0 diacritics on
/// the first cell; the cells after it continue it
pub fn cells(cols: usize, row: usize) -> String {
    let mut s = String::new();
    s.push(PH);
    s.push(diacritic(row));
    s.push(diacritic(0));
    for _ in 1..cols {
        s.push(PH);
    }
    s
}

/// A PNG sent as a cols x rows-cell virtual placement with this image id
pub fn send_image(out: &mut impl Write, png: &[u8], id: u32, cols: usize, rows: usize) -> std::io::Result<()> {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    let chunks: Vec<&[u8]> = data.as_bytes().chunks(4096).collect();
    for (k, chunk) in chunks.iter().enumerate() {
        let more = usize::from(k + 1 < chunks.len());
        let ctrl = if k == 0 {
            format!("a=T,U=1,f=100,t=d,i={id},c={cols},r={rows},q=2,m={more}")
        } else {
            format!("m={more}")
        };
        out.write_all(b"\x1b_G")?;
        out.write_all(ctrl.as_bytes())?;
        out.write_all(b";")?;
        out.write_all(chunk)?;
        out.write_all(b"\x1b\\")?;
    }
    out.flush()
}

struct Sheet {
    id: u32,
    rows: usize,
    cols: usize,
    delays: Vec<u64>,
}

pub struct Mascot {
    sheets: HashMap<String, Sheet>,
    pub cols: usize,
}

impl Mascot {
    /// The agent kind's sheets in the data folder sent to the terminal,
    /// their ids from base_id on in the states' sorted order (so every draft
    /// gives each sheet the same id); none when it has no mascot
    pub fn load(data: &Path, kind: &str, base_id: u32, out: &mut impl Write) -> Option<Mascot> {
        let dir = data.join("mascot").join(kind);
        let states: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("sheets.json")).ok()?).ok()?;
        let mut names: Vec<&String> = states.as_object()?.keys().collect();
        names.sort();
        let mut sheets = HashMap::new();
        let mut cols = 0;
        for (i, name) in names.into_iter().enumerate() {
            let m = &states[name];
            let id = base_id + i as u32;
            let (Some(file), Some(rows)) = (m["sheet"].as_str(), m["frames"].as_u64()) else { continue };
            let rows = rows as usize;
            let c = m["cols"].as_u64().unwrap_or(2) as usize;
            if rows == 0 || rows > DIACRITICS.len() {
                continue;
            }
            let Ok(png) = std::fs::read(dir.join(file)) else { continue };
            if send_image(out, &png, id, c, rows).is_err() {
                continue;
            }
            let delays = m["delays"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            sheets.insert(name.clone(), Sheet { id, rows, cols: c, delays });
            cols = c;
        }
        (!sheets.is_empty()).then_some(Mascot { sheets, cols })
    }

    /// The state's frame shown after a while: its cells, and how long until
    /// the next frame (none for a still). Played once, it stays on its last
    /// frame after that.
    pub fn frame(&self, state: &str, shown: Duration, once: bool) -> Option<(Span<'static>, Option<Duration>)> {
        // a state without a sheet keeps the mascot's room, so the title
        // doesn't shift
        let Some(s) = self.sheets.get(state) else {
            return Some((Span::raw(" ".repeat(self.cols)), None));
        };
        let color = Color::Rgb((s.id >> 16) as u8, (s.id >> 8) as u8, s.id as u8);
        if s.rows < 2 {
            return Some((Span::styled(cells(s.cols, 0), Style::default().fg(color)), None));
        }
        let delay = |k: usize| s.delays.get(k).copied().unwrap_or(100).max(10);
        let cycle: u64 = (0..s.rows).map(delay).sum();
        if once && shown.as_millis() as u64 >= cycle {
            return Some((Span::styled(cells(s.cols, s.rows - 1), Style::default().fg(color)), None));
        }
        let mut t = shown.as_millis() as u64 % cycle;
        let mut row = 0;
        while t >= delay(row) {
            t -= delay(row);
            row += 1;
        }
        let next = Duration::from_millis(delay(row) - t);
        Some((Span::styled(cells(s.cols, row), Style::default().fg(color)), Some(next)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_a_placeholder_with_its_row_and_column_then_continuations() {
        let c = cells(3, 2);
        let chars: Vec<char> = c.chars().collect();
        assert_eq!(chars, vec![PH, '\u{030E}', '\u{0305}', PH, PH]);
    }

    #[test]
    fn frames_follow_their_delays_and_loop() {
        let m = Mascot {
            sheets: HashMap::from([("working".to_string(), Sheet { id: 0x4d_0000, rows: 3, cols: 2, delays: vec![100, 200, 100] })]),
            cols: 2,
        };
        let row = |ms, once| {
            let (span, next) = m.frame("working", Duration::from_millis(ms), once).unwrap();
            let d = span.content.chars().nth(1).unwrap();
            (DIACRITICS.iter().position(|x| *x == d as u32).unwrap(), next.map(|n| n.as_millis()))
        };
        assert_eq!(row(0, false), (0, Some(100)));
        assert_eq!(row(150, false), (1, Some(150)));
        assert_eq!(row(350, false), (2, Some(50)));
        assert_eq!(row(400, false), (0, Some(100)), "loops");
        assert_eq!(row(350, true), (2, Some(50)), "played once: the same until its end");
        assert_eq!(row(400, true), (2, None), "then its last frame, still");
        assert_eq!(row(5000, true), (2, None));
        let (span, _) = m.frame("working", Duration::ZERO, false).unwrap();
        assert_eq!(span.style.fg, Some(Color::Rgb(0x4d, 0, 0)), "the image id as the colour");
    }
}
