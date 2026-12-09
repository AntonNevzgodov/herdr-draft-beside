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

/// Words wrapped into lines of at most width columns, a long word broken
pub fn wrap_words(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_word_bounds() {
        let w = word.width();
        if cur.width() + w > width && !cur.trim().is_empty() {
            out.push(cur.trim_end().to_string());
            cur.clear();
            if word.trim().is_empty() {
                continue;
            }
        }
        if w > width {
            for g in word.graphemes(true) {
                if cur.width() + g.width() > width {
                    out.push(std::mem::take(&mut cur));
                }
                cur.push_str(g);
            }
        } else {
            cur.push_str(word);
        }
    }
    if !cur.trim().is_empty() || out.is_empty() {
        out.push(cur.trim_end().to_string());
    }
    out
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
pub fn draw(buf: &mut Buffer, area: Rect, p: &Profile, subtitle: Option<&str>, lines: &[Line], min_inner: usize) -> (u16, u16, usize) {
    draw_at(buf, area, Place::BottomRight, p, subtitle, lines, min_inner, None)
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
) -> (u16, u16, usize) {
    let max_inner = max_inner.unwrap_or(max_width(area) - 4).min((area.width as usize).saturating_sub(6));
    let natural = lines.iter().map(|l| l.width()).max().unwrap_or(0);
    let inner = natural.clamp(min_inner.min(max_inner), max_inner);
    let mut rows: Vec<Line> = Vec::new();
    for l in lines {
        if l.width() <= inner {
            rows.push(l.clone());
            continue;
        }
        let style = l.spans.first().map(|s| s.style).unwrap_or_default();
        let text: String = l.spans.iter().map(|s| s.content.as_ref()).collect();
        rows.extend(wrap_words(&text, inner).into_iter().map(|t| Line::from(Span::styled(t, style))));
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
    let mut title = vec![Span::styled(" ", border), Span::styled(p.name.clone(), border)];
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
    fn words_wrap_to_the_width_and_long_ones_break() {
        assert_eq!(wrap_words("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap_words("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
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
