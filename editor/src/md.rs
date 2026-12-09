// What each line of the draft is in Markdown, for drawing it rendered: its
// kind, its quote and list prefixes, and the byte ranges to hide (syntax such
// as ** or a link's URL) or to style.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Kind {
    #[default]
    Text,
    Heading(u8),
    /// A code fence, with its language on the opening one
    Fence(String),
    Code,
    Rule,
    Table(usize),
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub start: usize,
    pub end: usize,
    pub ordered: bool,
    pub depth: usize,
}

#[derive(Clone, Debug, Default)]
pub struct LineInfo {
    pub kind: Kind,
    pub quote: usize,
    /// Where the line's > markers end
    pub quote_end: usize,
    pub marker: Option<Marker>,
    /// A task's [ ] or [x]: its range and whether it's checked
    pub task: Option<(usize, usize, bool)>,
    /// Where a heading's #s and the space after them end
    pub heading_end: usize,
    pub hidden: Vec<Range<usize>>,
    pub styles: Vec<(Range<usize>, Flags)>,
}

impl LineInfo {
    pub fn is_hidden(&self, col: usize) -> bool {
        self.hidden.iter().any(|r| r.contains(&col))
    }

    pub fn flags_at(&self, col: usize) -> Flags {
        let mut f = Flags::default();
        for (r, s) in &self.styles {
            if r.contains(&col) {
                f.bold |= s.bold;
                f.italic |= s.italic;
                f.strike |= s.strike;
                f.code |= s.code;
                f.link |= s.link;
            }
        }
        f
    }
}

#[derive(Clone, Debug)]
pub struct Table {
    pub head: usize,
    pub delim: usize,
    /// Each row's line and its cells' byte ranges, the header first
    pub rows: Vec<(usize, Vec<Range<usize>>)>,
}

pub struct Analysis {
    pub lines: Vec<LineInfo>,
    pub tables: Vec<Table>,
}

struct Frame {
    range: Range<usize>,
    flags: Flags,
    children: Vec<Range<usize>>,
}

pub fn analyze(lines: &[String]) -> Analysis {
    let text = lines.join("\n");
    let mut starts = Vec::with_capacity(lines.len());
    let mut off = 0;
    for l in lines {
        starts.push(off);
        off += l.len() + 1;
    }
    let loc = |o: usize| -> (usize, usize) {
        let i = match starts.binary_search(&o) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        (i, o - starts[i])
    };
    let last_line = |r: &Range<usize>| loc(r.end.saturating_sub(1).max(r.start)).0;

    let mut infos = vec![LineInfo::default(); lines.len()];
    let mut tables: Vec<Table> = Vec::new();
    let mut quotes: Vec<Range<usize>> = Vec::new();
    let mut list_depth = 0usize;
    let mut frames: Vec<Frame> = Vec::new();
    let mut hidden: Vec<Range<usize>> = Vec::new();
    let mut styles: Vec<(Range<usize>, Flags)> = Vec::new();

    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (ev, r) in Parser::new_ext(&text, opts).into_offset_iter() {
        match ev {
            Event::Start(tag) => {
                match &tag {
                    Tag::Heading { level, .. } => {
                        let (l0, _) = loc(r.start);
                        let l1 = last_line(&r);
                        infos[l0].kind = Kind::Heading(*level as u8);
                        if l1 > l0 {
                            infos[l1].kind = Kind::Rule;
                        }
                    }
                    Tag::BlockQuote(_) => quotes.push(r.clone()),
                    Tag::CodeBlock(kind) => {
                        let (l0, _) = loc(r.start);
                        let l1 = last_line(&r);
                        match kind {
                            CodeBlockKind::Fenced(info) => {
                                let lang = info.split_whitespace().next().unwrap_or("").to_string();
                                infos[l0].kind = Kind::Fence(lang);
                                for info in infos.iter_mut().take(l1 + 1).skip(l0 + 1) {
                                    info.kind = Kind::Code;
                                }
                                let close = lines[l1].trim_start();
                                if l1 > l0 && (close.starts_with("```") || close.starts_with("~~~")) {
                                    infos[l1].kind = Kind::Fence(String::new());
                                }
                            }
                            CodeBlockKind::Indented => {
                                for info in infos.iter_mut().take(l1 + 1).skip(l0) {
                                    info.kind = Kind::Code;
                                }
                            }
                        }
                    }
                    Tag::List(_) => list_depth += 1,
                    Tag::Item => {
                        let (l, c0) = loc(r.start);
                        // the item's range can start before the marker's indent
                        let c = c0 + lines[l][c0..].bytes().take_while(|b| *b == b' ').count();
                        if let Some(m) = parse_marker(&lines[l][c..]) {
                            infos[l].marker = Some(Marker {
                                start: c,
                                end: c + m.1,
                                ordered: m.0,
                                depth: list_depth,
                            });
                        }
                    }
                    Tag::Table(_) => {
                        let (head, _) = loc(r.start);
                        let idx = tables.len();
                        tables.push(Table { head, delim: head + 1, rows: Vec::new() });
                        for info in infos.iter_mut().take(last_line(&r) + 1).skip(head) {
                            info.kind = Kind::Table(idx);
                        }
                    }
                    Tag::TableHead | Tag::TableRow => {
                        if let Some(t) = tables.last_mut() {
                            t.rows.push((loc(r.start).0, Vec::new()));
                        }
                    }
                    Tag::TableCell => {
                        let (_, c0) = loc(r.start);
                        let len = r.end - r.start;
                        if let Some(row) = tables.last_mut().and_then(|t| t.rows.last_mut()) {
                            row.1.push(c0..c0 + len);
                        }
                    }
                    Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } => {
                        if let Some(top) = frames.last_mut() {
                            top.children.push(r.clone());
                        }
                        let mut flags = Flags::default();
                        match tag {
                            Tag::Emphasis => flags.italic = true,
                            Tag::Strong => flags.bold = true,
                            Tag::Strikethrough => flags.strike = true,
                            _ => flags.link = true,
                        }
                        frames.push(Frame { range: r.clone(), flags, children: Vec::new() });
                    }
                    _ => {}
                }
            }
            Event::End(end) => match end {
                TagEnd::List(_) => list_depth = list_depth.saturating_sub(1),
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image => {
                    if let Some(mut f) = frames.pop() {
                        f.children.sort_by_key(|c| c.start);
                        let mut at = f.range.start;
                        for c in &f.children {
                            if c.start > at {
                                hidden.push(at..c.start);
                            }
                            at = at.max(c.end);
                        }
                        if at < f.range.end {
                            hidden.push(at..f.range.end);
                        }
                        styles.push((f.range, f.flags));
                    }
                }
                _ => {}
            },
            Event::Code(_) => {
                if let Some(top) = frames.last_mut() {
                    top.children.push(r.clone());
                }
                let ticks = text[r.clone()].bytes().take_while(|b| *b == b'`').count();
                hidden.push(r.start..r.start + ticks);
                hidden.push(r.end - ticks..r.end);
                styles.push((r.clone(), Flags { code: true, ..Flags::default() }));
            }
            Event::TaskListMarker(checked) => {
                let (l, c) = loc(r.start);
                infos[l].task = Some((c, c + (r.end - r.start), checked));
            }
            Event::Rule => {
                let (l, _) = loc(r.start);
                infos[l].kind = Kind::Rule;
            }
            _ => {
                if let Some(top) = frames.last_mut() {
                    top.children.push(r.clone());
                }
            }
        }
    }

    // Ranges over the whole text, cut into each line's
    let per_line = |r: &Range<usize>, mut f: Box<dyn FnMut(usize, Range<usize>) + '_>| {
        if r.start >= r.end {
            return;
        }
        let (l0, c0) = loc(r.start);
        let (l1, c1) = loc(r.end);
        for l in l0..=l1.min(lines.len() - 1) {
            let a = if l == l0 { c0 } else { 0 };
            let b = if l == l1 { c1 } else { lines[l].len() };
            if a < b {
                f(l, a..b);
            }
        }
    };
    for r in &hidden {
        per_line(r, Box::new(|l, lr| infos[l].hidden.push(lr)));
    }
    for (r, flags) in &styles {
        let flags = *flags;
        per_line(r, Box::new(|l, lr| infos[l].styles.push((lr, flags))));
    }
    for r in &quotes {
        let (l0, _) = loc(r.start);
        for info in infos.iter_mut().take(last_line(r) + 1).skip(l0) {
            info.quote += 1;
        }
    }
    for (l, info) in infos.iter_mut().enumerate() {
        info.quote_end = quote_prefix(&lines[l], info.quote);
        if let Kind::Heading(_) = info.kind {
            let s = &lines[l][info.quote_end..];
            let spaces = s.bytes().take_while(|b| *b == b' ').count();
            let hashes = s[spaces..].bytes().take_while(|b| *b == b'#').count();
            if hashes > 0 {
                let after = s[spaces + hashes..].bytes().take_while(|b| *b == b' ').count();
                info.heading_end = info.quote_end + spaces + hashes + after;
            } else {
                info.heading_end = info.quote_end;
            }
        }
    }
    Analysis { lines: infos, tables }
}

/// The byte where a line's first `depth` > markers (and the space after
/// each) end
fn quote_prefix(line: &str, depth: usize) -> usize {
    let b = line.as_bytes();
    let mut i = 0;
    for _ in 0..depth {
        let mut s = i;
        while s < b.len() && b[s] == b' ' && s - i < 3 {
            s += 1;
        }
        if s < b.len() && b[s] == b'>' {
            i = s + 1;
            if i < b.len() && b[i] == b' ' {
                i += 1;
            }
        } else {
            break;
        }
    }
    i
}

/// A list marker at the start of s: whether it's ordered and its length with
/// the spaces after it
fn parse_marker(s: &str) -> Option<(bool, usize)> {
    let b = s.as_bytes();
    let (ordered, mut i) = if !b.is_empty() && matches!(b[0], b'-' | b'*' | b'+') {
        (false, 1)
    } else {
        let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
        if d > 0 && d < b.len() && matches!(b[d], b'.' | b')') {
            (true, d + 1)
        } else {
            return None;
        }
    };
    let mark = i;
    while i < b.len() && b[i] == b' ' && i - mark < 4 {
        i += 1;
    }
    Some((ordered, i))
}
