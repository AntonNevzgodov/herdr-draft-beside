// Lines laid out as screen rows. Every cell remembers the byte of its line
// it shows (None for decoration: bars, bullets, borders), so the cursor and
// clicks map between the screen and the text. A line is laid out rendered,
// or raw (the cursor's line), always wrapped by what it shows.
use crate::md::{Analysis, Callout, Flags, Kind, LineInfo, Table};
use ratatui::style::{Color, Modifier, Style};
use std::collections::HashMap;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const DIM: Color = Color::Rgb(0x7a, 0x7f, 0x8e);
pub const RULE: Color = Color::Rgb(0x7a, 0x7f, 0x8e);
const HEADING: Color = Color::Rgb(0x87, 0xaf, 0xd7);
const LINK: Color = Color::Rgb(0x7a, 0xa2, 0xf7);
const CODE_FG: Color = Color::Rgb(0xe0, 0xaf, 0x68);
const CODE_BG: Color = Color::Rgb(0x2a, 0x2d, 0x36);
const BLOCK_BG: Color = Color::Rgb(0x23, 0x26, 0x2e);
const WRONG: Color = Color::Rgb(0xff, 0x5f, 0x5f);
const MENTION: Color = Color::Rgb(0x87, 0xd7, 0xff);
const DONE: Color = Color::Rgb(0x8e, 0xc0, 0x7c);

fn callout_look(c: Callout) -> (&'static str, Color) {
    match c {
        Callout::Note => ("󰋽 ", Color::Rgb(0x87, 0xaf, 0xd7)),
        Callout::Tip => ("󰌶 ", Color::Rgb(0x8e, 0xc0, 0x7c)),
        Callout::Important => ("󰅾 ", Color::Rgb(0xc4, 0xa7, 0xe7)),
        Callout::Warning => ("󰀪 ", Color::Rgb(0xe0, 0xaf, 0x68)),
        Callout::Caution => ("󰳦 ", Color::Rgb(0xff, 0x5f, 0x5f)),
    }
}

#[derive(Clone, Debug)]
pub struct Atom {
    pub sym: String,
    pub w: usize,
    pub style: Style,
    pub src: Option<usize>,
    /// For decoration, where a click on it puts the cursor (a table cell's
    /// padding: its text's end or start)
    pub target: Option<usize>,
}

impl Atom {
    pub fn deco(sym: &str, style: Style) -> Self {
        Atom { sym: sym.to_string(), w: sym.width(), style, src: None, target: None }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub atoms: Vec<Atom>,
    /// The bytes of the line this row covers: start..end
    pub start: usize,
    pub end: usize,
    /// A whole-row background (code blocks)
    pub fill: Option<Style>,
    /// This row is the horizontal scroll bar of the code block starting on
    /// that line
    pub hbar: Option<usize>,
}

impl Row {
    pub fn width(&self) -> usize {
        self.atoms.iter().map(|a| a.w).sum()
    }
}

fn wsum(atoms: &[Atom]) -> usize {
    atoms.iter().map(|a| a.w).sum()
}

fn style_of(f: Flags, note: (Color, Color)) -> Style {
    let mut s = Style::default();
    if f.bold {
        s = s.add_modifier(Modifier::BOLD);
    }
    if f.italic {
        s = s.add_modifier(Modifier::ITALIC);
    }
    if f.strike {
        s = s.add_modifier(Modifier::CROSSED_OUT);
    }
    if f.link {
        s = s.fg(LINK).add_modifier(Modifier::UNDERLINED);
    }
    if f.mention {
        s = s.fg(MENTION).add_modifier(Modifier::BOLD);
    }
    if f.code {
        s = s.fg(CODE_FG).bg(CODE_BG);
    }
    if f.dim {
        s = s.fg(DIM);
    }
    if f.over {
        s = s.fg(WRONG);
    }
    if f.note {
        s = s.fg(note.1).remove_modifier(Modifier::UNDERLINED);
    }
    if f.note_bracket {
        s = s.fg(note.0);
    }
    if f.note_broken {
        s = s.fg(WRONG).add_modifier(Modifier::BOLD);
    }
    s
}

/// The cells for text[range], hidden bytes left out (or dimmed when raw)
fn inline(text: &str, range: Range<usize>, info: &LineInfo, raw: bool, base: Style, ctx: &Ctx) -> Vec<Atom> {
    let note = ctx.note;
    let mut out = Vec::new();
    for (i, g) in text[range.clone()].grapheme_indices(true) {
        let off = range.start + i;
        let hidden = info.is_hidden(off);
        if hidden && !raw {
            continue;
        }
        if info.note_opens.contains(&off) {
            out.extend(ctx.note_marker.iter().cloned());
        }
        if !raw {
            for (at, icon) in &info.icons {
                if *at == off {
                    out.push(Atom::deco(icon, Style::default().fg(LINK)));
                }
            }
        }
        let mut style = base.patch(style_of(info.flags_at(off), note));
        if let Some((_, (r, g, b))) = info.code_colors.iter().find(|(c, _)| c.contains(&off)) {
            style = style.fg(Color::Rgb(*r, *g, *b));
        }
        if hidden {
            style = style.fg(DIM).remove_modifier(Modifier::UNDERLINED);
        }
        let (sym, w) = if g == "\t" { ("    ".to_string(), 4) } else { (g.to_string(), g.width()) };
        out.push(Atom { sym, w, style, src: Some(off), target: None });
    }
    out
}

fn is_space(a: &Atom) -> bool {
    a.sym == " "
}

/// Word-wraps atoms into rows of at most width cells: the first row behind
/// lead, the rest behind hanging
fn wrap(lead: Vec<Atom>, hanging: &[Atom], atoms: Vec<Atom>, width: usize, len: usize) -> Vec<Row> {
    let lead_w = wsum(&lead);
    let hang_w = wsum(hanging);
    let mut rows: Vec<Vec<Atom>> = Vec::new();
    let mut cur = lead;
    let mut cur_w = lead_w;
    let mut base_w = lead_w;
    let n = atoms.len();
    let mut i = 0;
    while i < n {
        // a chunk of a word ends at a space, or after a - or / with more of
        // the word after it, where a long path or URL may break
        let mut j = i;
        while j < n && !is_space(&atoms[j]) {
            j += 1;
            if j < n && j - i > 1 && matches!(atoms[j - 1].sym.as_str(), "-" | "/") && !is_space(&atoms[j]) {
                break;
            }
        }
        let mut k = j;
        while k < n && is_space(&atoms[k]) {
            k += 1;
        }
        let word_w = wsum(&atoms[i..j]);
        if cur_w + word_w > width && cur_w > base_w {
            rows.push(std::mem::replace(&mut cur, hanging.to_vec()));
            cur_w = hang_w;
            base_w = hang_w;
        }
        for a in &atoms[i..j] {
            if cur_w + a.w > width && cur_w > base_w {
                rows.push(std::mem::replace(&mut cur, hanging.to_vec()));
                cur_w = hang_w;
                base_w = hang_w;
            }
            cur_w += a.w;
            cur.push(a.clone());
        }
        for a in &atoms[j..k] {
            if cur_w + a.w <= width {
                cur_w += a.w;
                cur.push(a.clone());
            }
        }
        i = k;
    }
    rows.push(cur);
    finish(rows, len)
}

/// Rows with the byte ranges they cover
fn finish(rows: Vec<Vec<Atom>>, len: usize) -> Vec<Row> {
    let firsts: Vec<Option<usize>> = rows.iter().map(|r| r.iter().find_map(|a| a.src)).collect();
    let mut out = Vec::with_capacity(rows.len());
    let mut prev_end = 0;
    for (i, atoms) in rows.into_iter().enumerate() {
        let start = firsts[i].unwrap_or(prev_end);
        let end = firsts[i + 1..].iter().flatten().next().copied().unwrap_or(len).max(start);
        prev_end = end;
        out.push(Row { atoms, start, end, fill: None, hbar: None });
    }
    out
}

pub struct Ctx<'a> {
    pub lines: &'a [String],
    pub an: &'a Analysis,
    pub width: usize,
    /// How far each code block (by its first line) is scrolled sideways
    pub hscroll: &'a HashMap<usize, usize>,
    /// The agent's border and text colours, for ⟦notes⟧ to it
    pub note: (Color, Color),
    /// What stands before each note: the agent's mascot (its kitty
    /// placeholder cells) or glyph, then a space
    pub note_marker: &'a [Atom],
}

pub const NOTE_COLORS: (Color, Color) = (Color::Rgb(0x9a, 0xa3, 0xb5), Color::Rgb(0xc8, 0xcc, 0xd4));

fn bullet(depth: usize) -> &'static str {
    match depth {
        0 | 1 => "●",
        2 => "○",
        _ => "■",
    }
}

/// The rows of line idx, rendered or raw
pub fn line_rows(ctx: &Ctx, idx: usize, raw: bool) -> Vec<Row> {
    let text = &ctx.lines[idx];
    let info = &ctx.an.lines[idx];
    let width = ctx.width.max(8);
    let len = text.len();
    let dim = Style::default().fg(DIM);
    let bar = match info.callout {
        Some(c) => Style::default().fg(callout_look(c).1),
        None => dim,
    };
    let bars: Vec<Atom> = (0..info.quote).map(|_| Atom::deco("▎ ", bar)).collect();

    if raw && info.kind != Kind::Code {
        // As typed; wrapped rows hang under the text after a list marker or
        // the quote's markers
        let mut hang = 0;
        let lead_end = info.marker.as_ref().map(|m| m.end).unwrap_or(info.quote_end);
        if lead_end > 0 {
            hang = text[..lead_end].width();
        }
        let base = match info.kind {
            Kind::Heading(_) => Style::default().fg(HEADING).add_modifier(Modifier::BOLD),
            Kind::Code | Kind::Fence(_) => Style::default().fg(CODE_FG),
            _ => Style::default(),
        };
        let atoms = inline(text, 0..len, info, true, base, ctx);
        let hanging = vec![Atom::deco(&" ".repeat(hang.min(width / 2)), Style::default())];
        return wrap(Vec::new(), &hanging, atoms, width, len);
    }

    match &info.kind {
        Kind::Rule => {
            let mut atoms = vec![Atom { sym: "─".into(), w: 1, style: Style::default().fg(RULE), src: Some(0), target: None }];
            atoms.extend((1..width).map(|_| Atom::deco("─", Style::default().fg(RULE))));
            vec![Row { atoms, start: 0, end: len, fill: None, hbar: None }]
        }
        // front matter: a card, its fences the top and bottom edges, the
        // bottom one naming the fields the destination still needs
        Kind::MetaFence { open } => {
            let edge = Style::default().fg(RULE);
            let mut atoms = vec![Atom { sym: if *open { "╭" } else { "╰" }.into(), w: 1, style: edge, src: Some(0), target: None }];
            if !*open && !ctx.an.missing.is_empty() {
                atoms.push(Atom::deco("─ ", edge));
                let note = format!("missing: {} ", ctx.an.missing.join(", "));
                atoms.extend(note.graphemes(true).map(|g| Atom::deco(g, Style::default().fg(WRONG))));
            }
            while wsum(&atoms) > width - 1 {
                atoms.pop();
            }
            while wsum(&atoms) < width - 1 {
                atoms.push(Atom::deco("─", edge));
            }
            atoms.push(Atom::deco(if *open { "╮" } else { "╯" }, edge));
            vec![Row { atoms, start: 0, end: len, fill: None, hbar: None }]
        }
        // a field's rows, wrapped ones too, end in the card's right edge
        Kind::MetaField { value, label } => {
            let edge = Atom::deco("│ ", Style::default().fg(RULE));
            let mut lead = vec![edge.clone()];
            if *value > 0 {
                lead.extend(inline(text, 0..*value, info, false, Style::default(), ctx));
                let pad = (label + 2).saturating_sub(wsum(&lead) - edge.w);
                lead.push(Atom::deco(&" ".repeat(pad), Style::default()));
            }
            let hanging = vec![edge, Atom::deco(&" ".repeat((wsum(&lead) - 2).min(width / 2)), Style::default())];
            let atoms = inline(text, *value..len, info, false, Style::default(), ctx);
            let mut rows = wrap(lead, &hanging, atoms, width - 2, len);
            for row in &mut rows {
                let pad = (width - 1).saturating_sub(wsum(&row.atoms));
                row.atoms.push(Atom::deco(&" ".repeat(pad), Style::default()));
                row.atoms.push(Atom::deco("│", Style::default().fg(RULE)));
            }
            rows
        }
        // a code block wider than the window: its closing fence is its
        // horizontal scroll bar, the part in view white
        Kind::Fence(lang) if lang.is_empty() && info.block.is_some_and(|b| b != idx && block_width(ctx, b) > width) => {
            let block = info.block.unwrap();
            let (start, size) = hbar_thumb(width, block_width(ctx, block), ctx.hscroll.get(&block).copied().unwrap_or(0));
            let atoms = (0..width)
                .map(|x| {
                    let on = x >= start && x < start + size;
                    let style = Style::default().fg(if on { THUMB } else { DIM });
                    Atom { sym: "─".into(), w: 1, style, src: (x == 0).then_some(0), target: None }
                })
                .collect();
            vec![Row { atoms, start: 0, end: len, fill: None, hbar: Some(block) }]
        }
        Kind::Fence(lang) => {
            let style = Style::default().fg(DIM);
            let mut atoms = vec![Atom { sym: "─".into(), w: 1, style, src: Some(0), target: None }];
            let label = if lang.is_empty() { String::new() } else { format!("─ {lang} ") };
            for g in label.graphemes(true) {
                atoms.push(Atom::deco(g, style));
            }
            while wsum(&atoms) < width {
                atoms.push(Atom::deco("─", style));
            }
            vec![Row { atoms, start: 0, end: len, fill: None, hbar: None }]
        }
        // a code line doesn't wrap: it shows from its block's sideways
        // scroll on, as far as the window goes
        Kind::Code => {
            let bg = Style::default().bg(BLOCK_BG);
            let atoms = inline(text, 0..len, info, true, bg, ctx);
            let off = info.block.and_then(|b| ctx.hscroll.get(&b)).copied().unwrap_or(0);
            let mut x = 0;
            let mut shown = Vec::new();
            for a in atoms {
                if x >= off && x + a.w <= off + width {
                    shown.push(a.clone());
                }
                x += a.w;
            }
            let start = shown.iter().find_map(|a| a.src).unwrap_or(if off > 0 { len } else { 0 });
            vec![Row { atoms: shown, start, end: len, fill: Some(bg), hbar: None }]
        }
        Kind::Heading(level) => {
            let hs = Style::default().fg(HEADING).add_modifier(Modifier::BOLD);
            let rule = Style::default().fg(RULE);
            let icon = match level {
                1 => "┃ ",
                2 => "│ ",
                _ => "▍ ",
            };
            let mut lead = bars.clone();
            lead.push(Atom::deco(icon, if *level <= 2 { rule } else { hs }));
            let mut hanging = bars.clone();
            hanging.push(Atom::deco(icon, if *level <= 2 { rule } else { hs }));
            let style = if *level >= 4 { Style::default().add_modifier(Modifier::BOLD) } else { hs };
            let atoms = inline(text, info.heading_end..len, info, false, style, ctx);
            let mut rows = wrap(lead, &hanging, atoms, width, len);
            if *level <= 2 {
                let (corner, line) = if *level == 1 { ("┗", "━") } else { ("└", "─") };
                let mut atoms = bars.clone();
                atoms.push(Atom::deco(corner, rule));
                while wsum(&atoms) < width {
                    atoms.push(Atom::deco(line, rule));
                }
                rows.push(Row { atoms, start: len, end: len, fill: None, hbar: None });
            }
            rows
        }
        _ => {
            // Text: quote bars, then the list marker as a bullet (or its
            // number) or a task's box, then the text
            let mut lead = bars.clone();
            let mut start = info.quote_end;
            let mut base = Style::default();
            if let (Some(c), Some(marker)) = (info.callout, &info.callout_marker) {
                let (icon, color) = callout_look(c);
                base = Style::default().fg(color).add_modifier(Modifier::BOLD);
                lead.push(Atom::deco(icon, base));
                start = marker.end;
                if text[start..].trim().is_empty() {
                    lead.push(Atom::deco(c.label(), base));
                }
            }
            if let Some(m) = &info.marker {
                let indent = &text[info.quote_end..m.start];
                if !indent.is_empty() {
                    lead.push(Atom::deco(indent, Style::default()));
                }
                let task = info.task.filter(|t| t.0 == m.end);
                let task_box = |checked: bool| {
                    let (icon, color) = if checked { ("󰱒 ", DONE) } else { ("󰄱 ", DIM) };
                    Atom::deco(icon, Style::default().fg(color))
                };
                match task {
                    // a task's box stands in for its bullet
                    Some((_, b, checked)) if !m.ordered => {
                        lead.push(task_box(checked));
                        start = (b + 1).min(len);
                    }
                    _ => {
                        let mark = if m.ordered {
                            text[m.start..m.end].trim_end().to_string()
                        } else {
                            bullet(m.depth).to_string()
                        };
                        let pad = (m.end - m.start).saturating_sub(mark.width()).max(1);
                        lead.push(Atom::deco(&format!("{mark}{}", " ".repeat(pad)), Style::default().fg(DIM)));
                        start = m.end;
                        if let Some((_, b, checked)) = task {
                            lead.push(task_box(checked));
                            start = (b + 1).min(len);
                        }
                    }
                }
            }
            let hang_w = wsum(&lead) - wsum(&bars);
            let mut hanging = bars.clone();
            if hang_w > 0 {
                hanging.push(Atom::deco(&" ".repeat(hang_w.min(width / 2)), Style::default()));
            } else {
                // a list item's later lines: hang under their own indent
                let indent = text[start..].bytes().take_while(|b| *b == b' ').count();
                if indent > 0 {
                    hanging.push(Atom::deco(&" ".repeat(indent.min(width / 2)), Style::default()));
                }
            }
            let atoms = inline(text, start..len, info, false, base, ctx);
            wrap(lead, &hanging, atoms, width, len)
        }
    }
}

const THUMB: Color = Color::Rgb(0xe0, 0xe2, 0xea);

/// A code block's widest line, in cells; none past the draft's end
pub fn block_width(ctx: &Ctx, block: usize) -> usize {
    ctx.an.lines
        .get(block..)
        .unwrap_or_default()
        .iter()
        .zip(ctx.lines.get(block..).unwrap_or_default())
        .take_while(|(info, _)| info.block == Some(block))
        .filter(|(info, _)| info.kind == Kind::Code)
        .map(|(_, line)| line.replace('\t', "    ").width())
        .max()
        .unwrap_or(0)
}

/// Where a horizontal scroll bar's part in view sits, and its size: the
/// scroll range mapped onto the bar's free track
pub fn hbar_thumb(width: usize, total: usize, off: usize) -> (usize, usize) {
    if total <= width {
        return (0, width);
    }
    let size = (width * width / total).clamp(1, width);
    let (max, track) = (total - width, width - size);
    ((off.min(max) * track + max / 2) / max, size)
}

/// The scroll offset that puts a horizontal bar's part in view at x
pub fn hbar_offset(width: usize, total: usize, x: usize) -> usize {
    let (_, size) = hbar_thumb(width, total, 0);
    let (max, track) = (total.saturating_sub(width), (width - size).max(1));
    (x.min(track) * max + track / 2) / track
}

/// The rows of every line of a table but skip (shown raw), as a grid whose
/// cells wrap within their column
pub fn table_rows(ctx: &Ctx, t: &Table, skip: Option<usize>) -> HashMap<usize, Vec<Row>> {
    let border = Style::default().fg(RULE);
    let cols = t.rows.iter().map(|r| r.1.len()).max().unwrap_or(0);
    let mut out = HashMap::new();
    if cols == 0 {
        return out;
    }
    // Each cell's content, as cells to wrap
    let cells: Vec<(usize, Vec<Vec<Atom>>)> = t
        .rows
        .iter()
        .enumerate()
        .map(|(ri, (line, ranges))| {
            let text = &ctx.lines[*line];
            let info = &ctx.an.lines[*line];
            let base = if ri == 0 { Style::default().add_modifier(Modifier::BOLD) } else { Style::default() };
            let atoms = ranges
                .iter()
                .map(|r| {
                    let s = &text[r.clone()];
                    let a = r.start + (s.len() - s.trim_start().len());
                    let b = r.end - (s.len() - s.trim_end().len());
                    inline(text, a..b.max(a), info, false, base, ctx)
                })
                .collect();
            (*line, atoms)
        })
        .collect();
    // where each cell's text starts and ends, for a click on its padding
    let spans: Vec<Vec<(usize, usize)>> = t
        .rows
        .iter()
        .map(|(line, ranges)| {
            ranges
                .iter()
                .map(|r| {
                    let s = &ctx.lines[*line][r.clone()];
                    let a = r.start + (s.len() - s.trim_start().len());
                    (a, (r.end - (s.len() - s.trim_end().len())).max(a))
                })
                .collect()
        })
        .collect();

    // Column widths: each column's widest cell, shrunk to fit the window
    let mut desired = vec![3usize; cols];
    for (_, row) in &cells {
        for (c, atoms) in row.iter().enumerate() {
            desired[c] = desired[c].max(wsum(atoms) + 2);
        }
    }
    let budget = ctx.width.saturating_sub(cols + 1).max(cols * 4);
    let widths = allocate(&desired, budget);

    let line_of = |l: &str, m: &str, r: &str| -> Vec<Atom> {
        let mut atoms = vec![Atom::deco(l, border)];
        for (c, w) in widths.iter().enumerate() {
            atoms.push(Atom::deco(&"─".repeat(*w), border));
            atoms.push(Atom::deco(if c + 1 == cols { r } else { m }, border));
        }
        atoms
    };
    let n = cells.len();
    for (ri, (line, row)) in cells.iter().enumerate() {
        let len = ctx.lines[*line].len();
        if Some(*line) == skip {
            continue;
        }
        let wrapped: Vec<Vec<Row>> = (0..cols)
            .map(|c| {
                let atoms = row.get(c).cloned().unwrap_or_default();
                wrap(Vec::new(), &[], atoms, widths[c] - 2, len)
            })
            .collect();
        let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        let mut rows = Vec::new();
        if ri == 0 {
            rows.push(Row { atoms: line_of("┌", "┬", "┐"), start: 0, end: 0, fill: None, hbar: None });
        }
        for f in 0..height {
            let mut atoms = vec![Atom::deco("│", border)];
            for (c, w) in widths.iter().enumerate() {
                let frag = wrapped[c].get(f).map(|r| r.atoms.clone()).unwrap_or_default();
                let fw = wsum(&frag);
                // a click on the padding: before the text, its start; after
                // it (or on a row the cell has no text on), its end
                let cell = spans[ri].get(c).copied();
                let first = frag.iter().find_map(|a| a.src).or(cell.map(|c| c.1));
                let last = frag.iter().rev().find(|a| a.src.is_some()).map(|a| a.src.unwrap() + a.sym.len());
                let mut pad = Atom::deco(" ", Style::default());
                pad.target = first;
                atoms.push(pad);
                atoms.extend(frag);
                let mut pad = Atom::deco(&" ".repeat(w.saturating_sub(fw + 1)), Style::default());
                pad.target = last.or(cell.map(|c| c.1));
                atoms.push(pad);
                atoms.push(Atom::deco("│", border));
            }
            rows.push(Row { atoms, start: 0, end: len, fill: None, hbar: None });
        }
        if ri == n - 1 {
            rows.push(Row { atoms: line_of("└", "┴", "┘"), start: len, end: len, fill: None, hbar: None });
        } else if ri > 0 {
            rows.push(Row { atoms: line_of("├", "┼", "┤"), start: len, end: len, fill: None, hbar: None });
        }
        // the rows' byte ranges, for the cursor and clicks
        let firsts: Vec<Option<usize>> = rows.iter().map(|r| r.atoms.iter().find_map(|a| a.src)).collect();
        for (i, r) in rows.iter_mut().enumerate() {
            if let Some(s) = firsts[i] {
                r.start = s;
                r.end = firsts[i + 1..].iter().flatten().next().copied().unwrap_or(len);
            }
        }
        out.insert(*line, rows);
    }
    if Some(t.delim) != skip {
        let len = ctx.lines[t.delim].len();
        let mut atoms = line_of("├", "┼", "┤");
        atoms[0].src = Some(0);
        out.insert(t.delim, vec![Row { atoms, start: 0, end: len, fill: None, hbar: None }]);
    }
    out
}

fn allocate(desired: &[usize], budget: usize) -> Vec<usize> {
    let total: usize = desired.iter().sum();
    if total <= budget {
        return desired.to_vec();
    }
    let mut widths = desired.to_vec();
    let mut locked = vec![false; desired.len()];
    let mut left = budget;
    let mut free = desired.len();
    loop {
        let share = left / free.max(1);
        let mut changed = false;
        for i in 0..desired.len() {
            if !locked[i] && desired[i] <= share {
                locked[i] = true;
                left -= desired[i];
                free -= 1;
                changed = true;
            }
        }
        if !changed || free == 0 {
            break;
        }
    }
    let share = left / free.max(1);
    let mut extra = left - share * free;
    for i in 0..desired.len() {
        if !locked[i] {
            widths[i] = share.max(4);
            if extra > 0 {
                widths[i] += 1;
                extra -= 1;
            }
        }
    }
    widths
}

/// Where byte col of a line sits in its rows: the row and the column
pub fn cursor_xy(rows: &[Row], col: usize) -> (usize, usize) {
    for (ri, r) in rows.iter().enumerate() {
        let mut x = 0;
        for a in &r.atoms {
            if a.src == Some(col) {
                return (ri, x);
            }
            x += a.w;
        }
    }
    let last = rows.len() - 1;
    for (ri, r) in rows.iter().enumerate() {
        if r.atoms.iter().any(|a| a.src.is_some()) && col >= r.start && (col < r.end || ri == last) {
            return (ri, r.width());
        }
    }
    (last, rows[last].width())
}

/// The byte a click at column x of a row puts the cursor at
pub fn hit(rows: &[Row], ri: usize, x: usize, len: usize) -> usize {
    let row = &rows[ri];
    let mut acc = 0;
    for (ai, a) in row.atoms.iter().enumerate() {
        if x < acc + a.w {
            return match (a.src, a.target) {
                (Some(s), _) => s,
                (None, Some(t)) => t,
                (None, None) => row.atoms[ai..].iter().find_map(|a| a.src).unwrap_or(row.start),
            };
        }
        acc += a.w;
    }
    if ri + 1 == rows.len() || rows[ri + 1..].iter().all(|r| r.atoms.iter().all(|a| a.src.is_none())) {
        return len;
    }
    match row.atoms.iter().rev().find(|a| a.src.is_some()) {
        Some(a) => (a.src.unwrap() + a.sym.len()).min(row.end),
        None => row.start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::analyze;

    fn rows_of(lines: &[&str], idx: usize, width: usize, raw: bool) -> Vec<Row> {
        let lines: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let an = analyze(&lines);
        line_rows(&Ctx { lines: &lines, an: &an, width, hscroll: &HashMap::new(), note: NOTE_COLORS, note_marker: &[] }, idx, raw)
    }

    fn text(row: &Row) -> String {
        row.atoms.iter().map(|a| a.sym.as_str()).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn the_front_matter_card_is_closed_on_the_right_on_every_row() {
        let lines = [
            "---",
            "destination: slack",
            "topic: a topic long enough to wrap onto a second row of the card",
            "---",
            "Body",
        ];
        let width = 30;
        let lines: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let mut an = analyze(&lines);
        an.missing = vec!["channel".into(), "a field named at length".into()];
        let ctx = Ctx { lines: &lines, an: &an, width, hscroll: &HashMap::new(), note: NOTE_COLORS, note_marker: &[] };
        let rows: Vec<Row> = (0..4).flat_map(|i| line_rows(&ctx, i, false)).collect();
        assert!(rows.len() > 4, "the topic wraps");
        for r in &rows {
            assert_eq!(r.width(), width, "{:?}", text(r));
        }
        assert!(text(&rows[0]).starts_with('╭') && text(&rows[0]).ends_with('╮'));
        for r in &rows[1..rows.len() - 1] {
            assert!(text(r).starts_with('│') && text(r).ends_with('│'), "{:?}", text(r));
        }
        let bottom = text(rows.last().unwrap());
        assert!(bottom.starts_with('╰') && bottom.contains("missing: channel") && bottom.ends_with('╯'), "{bottom}");
    }

    #[test]
    fn a_line_wraps_by_what_it_shows_not_by_its_hidden_url() {
        let line = "See [the doc](https://example.com/a/very/long/url/that/goes/on) and the end";
        assert_eq!(rows_of(&[line], 0, 40, false).len(), 1);
        assert!(rows_of(&[line], 0, 40, true).len() > 1, "raw, the URL takes room");
        assert_eq!(text(&rows_of(&[line], 0, 40, false)[0]), "See 󰌹 the doc and the end");
    }

    #[test]
    fn a_long_path_breaks_after_a_slash_or_dash() {
        let rows = rows_of(&["go docs/customer-api-tokens/adr/x.md now"], 0, 20, false);
        assert_eq!(text(&rows[0]), "go docs/customer-");
        assert_eq!(text(&rows[1]), "api-tokens/adr/x.md");
    }

    #[test]
    fn a_cursor_position_and_a_click_map_to_each_other() {
        let line = "one two three four five six seven eight nine ten eleven twelve";
        let rows = rows_of(&[line], 0, 16, true);
        assert!(rows.len() > 3);
        for (col, _) in line.match_indices(' ').map(|(i, s)| (i + 1, s)) {
            let (ri, x) = cursor_xy(&rows, col);
            assert_eq!(hit(&rows, ri, x, line.len()), col, "word at byte {col}");
        }
    }

    #[test]
    fn a_callout_shows_its_icon_and_label_not_its_marker() {
        let rows = rows_of(&["> [!NOTE]", "> body"], 0, 40, false);
        assert_eq!(text(&rows[0]), "▎ 󰋽 Note");
    }

    #[test]
    fn a_task_shows_its_box_in_place_of_its_bullet() {
        let lines = ["- [x] done and long enough to wrap", "- [ ] open", "1. [ ] numbered"];
        let done = rows_of(&lines, 0, 20, false);
        assert_eq!(text(&done[0]), "󰱒 done and long");
        assert!(text(&done[1]).starts_with("  enough"), "{:?}", text(&done[1]));
        assert_eq!(text(&rows_of(&lines, 1, 40, false)[0]), "󰄱 open");
        assert_eq!(text(&rows_of(&lines, 2, 40, false)[0]), "1. 󰄱 numbered");
    }

    #[test]
    fn a_table_cell_wraps_within_its_column_and_maps_clicks_back() {
        let lines: Vec<String> = [
            "| Term | Meaning |",
            "|---|---|",
            "| Gateway | The new service that every request goes through |",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let an = analyze(&lines);
        let hs = HashMap::new();
        let ctx = Ctx { lines: &lines, an: &an, width: 32, hscroll: &hs, note: NOTE_COLORS, note_marker: &[] };
        let all = table_rows(&ctx, &an.tables[0], None);
        let body = &all[&2];
        assert!(body.len() > 2, "the long cell wraps onto more rows");
        assert!(text(&body[0]).starts_with("│ Gateway"));
        let (ri, row) = body.iter().enumerate().find(|(_, r)| text(r).contains("every")).expect("a row with 'every'");
        let x = text(row).find("every").map(|b| text(row)[..b].chars().count()).unwrap();
        assert_eq!(hit(body, ri, x, lines[2].len()), lines[2].find("every").unwrap());
        // the padding after "Gateway" and on the rows the cell has no text on
        let end = lines[2].find("Gateway").unwrap() + "Gateway".len();
        // "│ Gateway │ …": the padding after it is at x 9
        assert_eq!(hit(body, 0, 9, lines[2].len()), end, "after the text: its end");
        assert_eq!(hit(body, 1, 5, lines[2].len()), end, "a blank row of the cell: its text's end");
        assert_eq!(hit(body, 0, 1, lines[2].len()), lines[2].find("Gateway").unwrap(), "before the text: its start");
    }
}
