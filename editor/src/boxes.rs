// The agent's box, bottom right over the draft, in the agent's colours and
// titled with its name: its working line, replies, notices, and the request
// input all use it.
use crate::agent::Profile;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The widest a box gets: 64 columns, or the screen less a margin
pub fn max_width(area: Rect) -> usize {
    (area.width as usize).saturating_sub(6).clamp(16, 64)
}

/// The colours assumed for a terminal that doesn't tell its own: the dark
/// background the editor's colours are picked for, and a light grey text
pub const DEFAULT_COLORS: ((u8, u8, u8), (u8, u8, u8)) = ((0xc8, 0xcc, 0xd4), (0x1c, 0x1e, 0x24));
/// How much of each colour a cell behind the backdrop keeps
const BACKDROP_KEEP: f32 = 0.55;

/// Fades everything already drawn in the area toward the terminal's
/// background (`colors`: its default text and background), for a box to
/// stand out over it. Kitty image placeholders keep their colour: it names
/// the image they show.
pub fn backdrop(buf: &mut Buffer, area: Rect, colors: ((u8, u8, u8), (u8, u8, u8))) {
    let (text, bg0) = colors;
    let fade = |c: (u8, u8, u8)| {
        let mix = |v: u8, b: u8| (b as f32 + (v as f32 - b as f32) * BACKDROP_KEEP).round() as u8;
        Color::Rgb(mix(c.0, bg0.0), mix(c.1, bg0.1), mix(c.2, bg0.2))
    };
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if cell.symbol().starts_with('\u{10EEEE}') {
                continue;
            }
            let reverse = cell.modifier.contains(Modifier::REVERSED);
            let (mut fg, mut bg) = (cell.fg, cell.bg);
            if reverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            cell.fg = fade(match fg {
                Color::Rgb(r, g, b) => (r, g, b),
                Color::Reset if reverse => bg0,
                _ => text,
            });
            if let Color::Rgb(r, g, b) = bg {
                cell.bg = fade((r, g, b));
            } else if reverse {
                cell.bg = Color::Reset;
            }
            cell.modifier.remove(Modifier::BOLD | Modifier::REVERSED);
        }
    }
}

/// Where a box sits over the draft
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    BottomRight,
    TopRight,
    Center,
}

/// Draws the box over the area with these lines (wrapped to fit), at least
/// min_inner columns inside; returns where its text starts and its inner
/// width
pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    p: &Profile,
    subtitle: Option<&str>,
    lines: &[Line],
    min_inner: usize,
    mascot: Option<Span<'static>>,
) -> (u16, u16, usize) {
    draw_at(buf, area, Place::BottomRight, p, subtitle, lines, min_inner, None, mascot)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_at(
    buf: &mut Buffer,
    area: Rect,
    place: Place,
    p: &Profile,
    subtitle: Option<&str>,
    lines: &[Line],
    min_inner: usize,
    max_inner: Option<usize>,
    mascot: Option<Span<'static>>,
) -> (u16, u16, usize) {
    let max_inner = max_inner.unwrap_or(max_width(area) - 4).min((area.width as usize).saturating_sub(6));
    let natural = lines.iter().map(|l| l.width()).max().unwrap_or(0);
    let inner = natural.clamp(min_inner.min(max_inner), max_inner);
    let mut rows: Vec<Line> = Vec::new();
    for l in lines {
        if l.width() <= inner {
            rows.push(l.clone());
        } else {
            rows.extend(wrap_line(l, inner));
        }
    }
    let w = (inner + 4) as u16;
    let h = (rows.len() + 2) as u16;
    let (x, y) = match place {
        Place::BottomRight => (area.x + area.width.saturating_sub(w + 1), area.y + area.height.saturating_sub(h)),
        Place::TopRight => (area.x + area.width.saturating_sub(w + 1), area.y),
        Place::Center => (
            area.x + area.width.saturating_sub(w) / 2,
            area.y + area.height.saturating_sub(h) / 2,
        ),
    };
    let rect = Rect { x, y, width: w.min(area.width), height: h.min(area.height) };
    Clear.render(rect, buf);
    let border = Style::default().fg(p.border);
    let mut title = vec![Span::styled(" ", border)];
    if let Some(m) = mascot {
        title.push(m);
        title.push(Span::styled(" ", border));
    }
    title.push(Span::styled(p.name.clone(), border));
    if let Some(sub) = subtitle {
        title.push(Span::styled(format!(" · {sub}"), Style::default().fg(p.text)));
    }
    title.push(Span::styled(" ", border));
    Block::bordered().border_type(BorderType::Rounded).border_style(border).title(Line::from(title)).render(rect, buf);
    for (i, row) in rows.iter().enumerate() {
        let y = rect.y + 1 + i as u16;
        if y >= rect.y + rect.height - 1 {
            break;
        }
        buf.set_line(rect.x + 2, y, row, inner as u16);
    }
    (rect.x + 2, rect.y + 1, inner)
}

/// The look of the editor's own boxes, apart from the agent's: titled and
/// keyed in the destination's colour
pub struct Look {
    pub accent: Color,
}

impl Look {
    const TEXT: Color = Color::Rgb(0xe0, 0xe2, 0xea);
    const DIM: Color = Color::Rgb(0x8a, 0x90, 0x9c);

    /// The box's frame, titled with name
    pub fn frame(&self, name: &str) -> Profile {
        Profile {
            name: name.to_string(),
            border: self.accent,
            text: Self::TEXT,
            glyph: String::new(),
            working: String::new(),
            mascot_image_id: None,
        }
    }

    pub fn text(&self) -> Style {
        Style::default().fg(Self::TEXT)
    }

    pub fn dim(&self) -> Style {
        Style::default().fg(Self::DIM)
    }

    pub fn key(&self) -> Style {
        Style::default().fg(self.accent)
    }

    /// The keys a box takes, each with what it does: `Esc close   Enter update`
    pub fn hints(&self, hints: &[(&str, &str)]) -> Line<'static> {
        Line::from(
            hints
                .iter()
                .flat_map(|(k, d)| [Span::styled(k.to_string(), self.key()), Span::styled(format!(" {d}   "), self.dim())])
                .collect::<Vec<_>>(),
        )
    }
}

/// A box that takes the keys until it closes, centred over the content
/// with everything behind it faded (`screen`: the whole of it, header and
/// footer included)
pub fn dialog(
    buf: &mut Buffer,
    screen: Rect,
    content: Rect,
    colors: ((u8, u8, u8), (u8, u8, u8)),
    look: &Look,
    title: &str,
    lines: &[Line],
) {
    backdrop(buf, screen, colors);
    draw_at(buf, content, Place::Center, &look.frame(title), None, lines, 30, Some(72), None);
}

/// Where text breaks to fit width columns, the rows after the first
/// indented by hang: each row's byte range. It breaks after a space, which
/// may hang past the edge, and inside a word too long for a row; never
/// within the first row's hanging part.
pub fn wrap(text: &str, width: usize, hang: usize) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    // the width of text[start..i], and after the row's last space: the
    // byte, and the width up to it
    let mut w = 0;
    let mut brk: Option<(usize, usize)> = None;
    for (i, g) in text.grapheme_indices(true) {
        let gw = g.width();
        let space = g.trim().is_empty();
        let room = if rows.is_empty() { width } else { width.saturating_sub(hang) };
        if !space && w + gw > room && i > start {
            let (at, aw) = brk.unwrap_or((i, w));
            rows.push(start..at);
            start = at;
            w -= aw;
            brk = None;
        }
        w += gw;
        if space && (!rows.is_empty() || w > hang) {
            brk = Some((i + g.len(), w));
        }
    }
    rows.push(start..text.len());
    rows
}

/// A styled line word-wrapped, each piece keeping its style. A line of
/// several pieces (a key and what it does) hangs its later rows under the
/// second piece.
pub fn wrap_line(line: &Line, width: usize) -> Vec<Line<'static>> {
    let hang = if line.spans.len() > 1 { line.spans[0].width().min(width / 2) } else { 0 };
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    wrap(&text, width, hang)
        .into_iter()
        .enumerate()
        .map(|(r, row)| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            if r > 0 && hang > 0 {
                spans.push(Span::raw(" ".repeat(hang)));
            }
            let mut at = 0;
            for s in &line.spans {
                let (a, b) = (at, at + s.content.len());
                at = b;
                let (lo, hi) = (a.max(row.start), b.min(row.end));
                if lo < hi {
                    spans.push(Span::styled(s.content[lo - a..hi - a].to_string(), s.style));
                }
            }
            // the spaces it breaks after don't show
            while let Some(last) = spans.last_mut() {
                let trimmed = last.content.trim_end().to_string();
                if !trimmed.is_empty() {
                    last.content = trimmed.into();
                    break;
                }
                spans.pop();
            }
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_key_line_keeps_its_colours_and_hangs_under_the_description() {
        let key = Style::default().fg(ratatui::style::Color::Red);
        let desc = Style::default().fg(ratatui::style::Color::Blue);
        let line = Line::from(vec![Span::styled("Ctrl+F  ", key), Span::styled("find the next one here", desc)]);
        let rows = wrap_line(&line, 21);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].to_string(), "Ctrl+F  find the next");
        assert_eq!(rows[1].to_string(), "        one here");
        assert!(rows[1].spans.iter().filter(|s| !s.content.trim().is_empty()).all(|s| s.style == desc));
    }

    #[test]
    fn the_backdrop_fades_what_is_drawn_but_not_kitty_images() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf[(0, 0)].set_symbol("a").set_fg(Color::Rgb(0xff, 0xff, 0xff)).set_bg(Color::Rgb(0x1c, 0x1e, 0x24));
        buf[(1, 0)].set_symbol("b");
        buf[(2, 0)].set_symbol("\u{10EEEE}\u{0305}").set_fg(Color::Rgb(0, 0x4c, 0x01));
        buf[(3, 0)].set_symbol("c").set_fg(Color::Rgb(0xff, 0, 0)).modifier = Modifier::BOLD;
        backdrop(&mut buf, Rect::new(0, 0, 4, 1), DEFAULT_COLORS);
        let mix = |v: u8, b: u8| (b as f32 + (v as f32 - b as f32) * BACKDROP_KEEP).round() as u8;
        assert_eq!(buf[(0, 0)].fg, Color::Rgb(mix(0xff, 0x1c), mix(0xff, 0x1e), mix(0xff, 0x24)));
        assert_eq!(buf[(0, 0)].bg, Color::Rgb(0x1c, 0x1e, 0x24), "the background itself stays");
        assert_eq!(buf[(1, 0)].fg, Color::Rgb(mix(0xc8, 0x1c), mix(0xcc, 0x1e), mix(0xd4, 0x24)), "the default colour fades too");
        assert_eq!(buf[(1, 0)].bg, Color::Reset);
        assert_eq!(buf[(2, 0)].fg, Color::Rgb(0, 0x4c, 0x01), "an image placeholder keeps its colour");
        assert!(!buf[(3, 0)].modifier.contains(Modifier::BOLD));
    }
}
