// The agent's box, bottom right over the draft, in the agent's colours and
// titled with its name: its working line, replies, notices, and the request
// input all use it.
use crate::agent::Profile;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The widest a box gets: 64 columns, or the screen less a margin
pub fn max_width(area: Rect) -> usize {
    (area.width as usize).saturating_sub(6).clamp(16, 64)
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

/// A styled line word-wrapped, each word keeping its style. A line of
/// several pieces (a key and what it does) hangs its later rows under the
/// second piece.
pub fn wrap_line(line: &Line, width: usize) -> Vec<Line<'static>> {
    let hang = if line.spans.len() > 1 { line.spans[0].width().min(width / 2) } else { 0 };
    // words with their spaces, as (text, style) pieces
    let mut words: Vec<Vec<(String, Style)>> = Vec::new();
    let mut space_next = true;
    for span in &line.spans {
        for part in span.content.split_word_bounds() {
            let is_space = part.trim().is_empty();
            if words.is_empty() || (space_next && !is_space) {
                words.push(Vec::new());
            }
            words.last_mut().unwrap().push((part.to_string(), span.style));
            space_next = is_space;
        }
    }
    let mut out: Vec<Vec<(String, Style)>> = vec![Vec::new()];
    let mut w = 0;
    for word in words {
        let ww: usize = word.iter().map(|(t, _)| t.trim_end().width()).sum();
        if w + ww > width && w > hang {
            out.push(vec![(" ".repeat(hang), Style::default())]);
            w = hang;
        }
        for (t, st) in word {
            w += t.width();
            out.last_mut().unwrap().push((t, st));
        }
    }
    out.into_iter()
        .map(|pieces| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for (t, st) in pieces {
                match spans.last_mut() {
                    Some(last) if last.style == st => last.content = format!("{}{t}", last.content).into(),
                    _ => spans.push(Span::styled(t, st)),
                }
            }
            if let Some(last) = spans.last_mut() {
                last.content = last.content.trim_end().to_string().into();
            }
            Line::from(spans)
        })
        .collect()
}

/// The request input's lines: "› " and the text, broken at the box's width,
/// and where its cursor (a byte in text) sits: row and column
pub fn input_lines(text: &str, cursor: usize, width: usize) -> (Vec<String>, (usize, usize)) {
    let mut lines = vec![String::from("› ")];
    let mut w = 2;
    let mut at = (0, 2);
    for (i, g) in text.grapheme_indices(true) {
        if i == cursor {
            at = (lines.len() - 1, w);
        }
        let gw = g.width();
        if w + gw > width {
            lines.push(String::from("  "));
            w = 2;
            if i == cursor {
                at = (lines.len() - 1, w);
            }
        }
        lines.last_mut().unwrap().push_str(g);
        w += gw;
    }
    if cursor >= text.len() {
        if w + 1 > width {
            lines.push(String::from("  "));
            w = 2;
        }
        at = (lines.len() - 1, w);
    }
    (lines, at)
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
    fn the_input_wraps_under_its_prompt_with_the_cursor_placed() {
        let (lines, at) = input_lines("hello world", 11, 8);
        assert_eq!(lines, vec!["› hello ", "  world"]);
        assert_eq!(at, (1, 7));
        let (_, at) = input_lines("hello", 0, 20);
        assert_eq!(at, (0, 2));
    }
}
