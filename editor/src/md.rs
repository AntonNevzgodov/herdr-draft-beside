// What each line of the draft is in Markdown, for drawing it rendered: its
// kind, its quote and list prefixes, and the byte ranges to hide (syntax such
// as ** or a link's URL) or to style.
use crate::meta::{split_field, Meta};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub mention: bool,
    /// Inside a ⟦note⟧ to the agent, its brackets, or a bracket without its
    /// other half
    pub note: bool,
    pub note_bracket: bool,
    pub note_broken: bool,
    /// Dimmed: front matter keys, Slack's :emoji: names
    pub dim: bool,
    /// Wrong: past a commit message's 72 columns, a value the destination
    /// doesn't allow
    pub over: bool,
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
    /// Front matter's opening or closing ---
    MetaFence { open: bool },
    /// A front matter line: where its value starts (0 when it isn't a
    /// field), and the widest key's width, for the values to line up
    MetaField { value: usize, label: usize },
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub start: usize,
    pub end: usize,
    pub ordered: bool,
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callout {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl Callout {
    fn parse(word: &str) -> Option<Self> {
        Some(match word.to_ascii_uppercase().as_str() {
            "NOTE" | "INFO" => Callout::Note,
            "TIP" | "HINT" => Callout::Tip,
            "IMPORTANT" => Callout::Important,
            "WARNING" => Callout::Warning,
            "CAUTION" | "DANGER" => Callout::Caution,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Callout::Note => "Note",
            Callout::Tip => "Tip",
            Callout::Important => "Important",
            Callout::Warning => "Warning",
            Callout::Caution => "Caution",
        }
    }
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
    /// Icons drawn before the byte they're at: a link's, an image's
    pub icons: Vec<(usize, &'static str)>,
    /// Each link's part on this line, with where it goes
    pub links: Vec<(Range<usize>, String)>,
    /// The callout this line belongs to, if its quote is one
    pub callout: Option<Callout>,
    /// On a callout's first line, its [!TYPE] marker with the spaces after
    pub callout_marker: Option<Range<usize>>,
    /// A code line's syntax colours (highlight.rs)
    pub code_colors: Vec<(Range<usize>, (u8, u8, u8))>,
    /// Where the line's complete ⟦notes⟧ open: the agent's marker goes
    /// before each
    pub note_opens: Vec<usize>,
    /// The code block this line belongs to, named by its first line: its
    /// lines don't wrap but scroll sideways together
    pub block: Option<usize>,
}

impl LineInfo {
    /// Where the link at col goes
    pub fn link_at(&self, col: usize) -> Option<&str> {
        self.links.iter().find(|(r, _)| r.contains(&col)).map(|(_, u)| u.as_str())
    }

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
                f.mention |= s.mention;
                f.note |= s.note;
                f.note_bracket |= s.note_bracket;
                f.note_broken |= s.note_broken;
                f.dim |= s.dim;
                f.over |= s.over;
            }
        }
        f
    }
}

#[derive(Clone, Debug)]
pub struct Table {
    pub delim: usize,
    /// Each row's line and its cells' byte ranges, the header first
    pub rows: Vec<(usize, Vec<Range<usize>>)>,
}

pub struct Analysis {
    pub lines: Vec<LineInfo>,
    pub tables: Vec<Table>,
    /// The destination's required fields the front matter lacks
    pub missing: Vec<String>,
}

/// How a destination writes: Markdown, Slack's mrkdwn, or plain text (a
/// commit message, anything else)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Markdown,
    Mrkdwn,
    Commit,
    Plain,
}

impl Dialect {
    pub fn rendered(self) -> bool {
        matches!(self, Dialect::Markdown | Dialect::Mrkdwn)
    }
}

struct Frame {
    range: Range<usize>,
    flags: Flags,
    children: Vec<Range<usize>>,
    icon: Option<&'static str>,
    /// Markup the dialect doesn't have, shown as typed
    literal: bool,
    /// A link's or an image's destination
    url: Option<String>,
}

pub const LINK_ICON: &str = "󰌹 ";
pub const IMAGE_ICON: &str = "󰥶 ";

pub fn analyze(lines: &[String]) -> Analysis {
    analyze_as(lines, Dialect::Markdown)
}

/// The draft as its dialect reads it, the front matter apart: its lines
/// are read as blank, then marked as front matter
pub fn analyze_as(lines: &[String], dialect: Dialect) -> Analysis {
    let Some(meta) = Meta::parse(lines) else { return analyze_body(lines, dialect) };
    let mut blanked = lines.to_vec();
    blanked[..meta.end].iter_mut().for_each(String::clear);
    let mut a = analyze_body(&blanked, dialect);
    mark_meta(lines, meta.end, &mut a.lines);
    a
}

fn mark_meta(lines: &[String], end: usize, infos: &mut [LineInfo]) {
    let fields: Vec<Option<(usize, usize)>> = lines[..end].iter().map(|l| split_field(l)).collect();
    let label = (1..end - 1).filter_map(|i| fields[i].map(|(colon, _)| lines[i][..colon].trim_end().width())).max().unwrap_or(0);
    for (i, info) in infos[..end].iter_mut().enumerate() {
        *info = LineInfo::default();
        if i == 0 || i == end - 1 {
            info.kind = Kind::MetaFence { open: i == 0 };
            continue;
        }
        let value = match fields[i] {
            Some((colon, value)) => {
                info.styles.push((0..colon, Flags { dim: true, ..Flags::default() }));
                info.hidden.push(colon..value);
                value
            }
            None => 0,
        };
        info.kind = Kind::MetaField { value, label };
        mark_urls_and_mentions(&lines[i], info, true);
    }
    mark_notes(&lines[..end], &mut infos[..end]);
}

fn analyze_body(lines: &[String], dialect: Dialect) -> Analysis {
    if !dialect.rendered() {
        return analyze_plain(lines, dialect);
    }
    let slack = dialect == Dialect::Mrkdwn;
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
    let mut icons: Vec<(usize, &'static str)> = Vec::new();
    let mut links: Vec<(Range<usize>, String)> = Vec::new();

    // Slack has no tables
    let opts = if slack {
        Options::ENABLE_STRIKETHROUGH
    } else {
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
    };
    for (ev, r) in Parser::new_ext(&text, opts).into_offset_iter() {
        match ev {
            Event::Start(tag) => {
                match &tag {
                    // Slack has no headings: a # line is text
                    Tag::Heading { .. } if slack => {}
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
                        for info in infos.iter_mut().take(l1 + 1).skip(l0) {
                            info.block = Some(l0);
                        }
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
                                end: c + m.end,
                                ordered: m.ordered,
                                depth: list_depth,
                            });
                        }
                    }
                    Tag::Table(_) => {
                        let (head, _) = loc(r.start);
                        let idx = tables.len();
                        tables.push(Table { delim: head + 1, rows: Vec::new() });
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
                        let mut icon = None;
                        let mut literal = false;
                        let url = match &tag {
                            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => Some(dest_url.to_string()),
                            _ => None,
                        };
                        match tag {
                            // Slack: *bold* and _italic_
                            Tag::Emphasis if slack && text[r.clone()].starts_with('*') => flags.bold = true,
                            Tag::Emphasis => flags.italic = true,
                            // Slack writes links as bare URLs
                            Tag::Link { .. } | Tag::Image { .. } if slack => literal = true,
                            Tag::Strong => flags.bold = true,
                            Tag::Strikethrough => flags.strike = true,
                            Tag::Image { .. } => {
                                flags.link = true;
                                icon = Some(IMAGE_ICON);
                            }
                            _ => {
                                flags.link = true;
                                icon = Some(LINK_ICON);
                            }
                        }
                        frames.push(Frame { range: r.clone(), flags, children: Vec::new(), icon, literal, url });
                    }
                    _ => {}
                }
            }
            Event::End(end) => match end {
                TagEnd::List(_) => list_depth = list_depth.saturating_sub(1),
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image => {
                    if let Some(mut f) = frames.pop() {
                        if f.literal {
                            continue;
                        }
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
                        if let (Some(icon), Some(first)) = (f.icon, f.children.first()) {
                            icons.push((first.start, icon));
                        }
                        if let Some(url) = f.url {
                            links.push((f.range.clone(), url));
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
            Event::Rule if !slack => {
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
    for (r, url) in &links {
        per_line(r, Box::new(|l, lr| infos[l].links.push((lr, url.clone()))));
    }
    for r in &quotes {
        let (l0, _) = loc(r.start);
        for info in infos.iter_mut().take(last_line(r) + 1).skip(l0) {
            info.quote += 1;
        }
    }
    for (o, icon) in &icons {
        let (l, c) = loc(*o);
        infos[l].icons.push((c, icon));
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
    // A quote whose first line is [!TYPE] is a callout
    for r in &quotes {
        let (l0, _) = loc(r.start);
        let s = &lines[l0][infos[l0].quote_end..];
        let lead = s.len() - s.trim_start().len();
        let Some(rest) = s[lead..].strip_prefix("[!") else { continue };
        let Some(close) = rest.find(']') else { continue };
        let Some(kind) = Callout::parse(&rest[..close]) else { continue };
        let start = infos[l0].quote_end + lead;
        let mut end = start + 2 + close + 1;
        end += lines[l0][end..].bytes().take_while(|b| *b == b' ').count();
        infos[l0].callout_marker = Some(start..end);
        for info in infos.iter_mut().take(last_line(r) + 1).skip(l0) {
            info.callout = Some(kind);
        }
    }
    for (l, info) in infos.iter_mut().enumerate() {
        if !matches!(info.kind, Kind::Code | Kind::Fence(_)) {
            mark_urls_and_mentions(&lines[l], info, true);
        }
    }
    if slack {
        for (l, info) in infos.iter_mut().enumerate() {
            if !matches!(info.kind, Kind::Code | Kind::Fence(_)) {
                mark_slack_tokens(&lines[l], info);
            }
        }
    }
    mark_notes(lines, &mut infos);
    Analysis { lines: infos, tables, missing: Vec::new() }
}

/// Each heading's line and its anchor, as GitHub makes them: the shown
/// text lowercased, spaces to dashes, other punctuation dropped, and -1,
/// -2… after a repeated one
pub fn heading_anchors(lines: &[String], an: &Analysis) -> Vec<(usize, String)> {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for (l, info) in an.lines.iter().enumerate() {
        if !matches!(info.kind, Kind::Heading(_)) {
            continue;
        }
        let line = &lines[l];
        let shown: String = line[info.heading_end..]
            .char_indices()
            .filter(|(i, _)| !info.is_hidden(info.heading_end + i))
            .map(|(_, c)| c)
            .collect();
        let shown = shown.trim().trim_end_matches('#').trim_end();
        let mut slug = String::new();
        for c in shown.chars() {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                slug.extend(c.to_lowercase());
            } else if c == ' ' {
                slug.push('-');
            }
        }
        let n = seen.entry(slug.clone()).or_insert(0);
        let anchor = if *n == 0 { slug.clone() } else { format!("{slug}-{n}") };
        *n += 1;
        out.push((l, anchor));
    }
    out
}

/// Plain text: nothing rendered; URLs, mentions and notes coloured, a
/// commit message's lines past 72 columns marked
fn analyze_plain(lines: &[String], dialect: Dialect) -> Analysis {
    let mut infos = vec![LineInfo::default(); lines.len()];
    for (l, info) in infos.iter_mut().enumerate() {
        let line = &lines[l];
        if dialect == Dialect::Commit {
            if let Some((at, _)) = line.char_indices().nth(72) {
                info.styles.push((at..line.len(), Flags { over: true, ..Flags::default() }));
            }
        }
        mark_urls_and_mentions(line, info, false);
    }
    mark_notes(lines, &mut infos);
    Analysis { lines: infos, tables: Vec::new(), missing: Vec::new() }
}

/// Slack's #channels and :emoji: names
fn mark_slack_tokens(line: &str, info: &mut LineInfo) {
    let b = line.as_bytes();
    let taken = |info: &LineInfo, at: usize| info.flags_at(at).code || info.flags_at(at).link;
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if b[i] == b'#' && boundary && i + 1 < b.len() && b[i + 1].is_ascii_alphanumeric() && !taken(info, i) {
            let mut end = i + 1;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || matches!(b[end], b'_' | b'-' | b'.')) {
                end += 1;
            }
            while matches!(b[end - 1], b'.' | b'-') {
                end -= 1;
            }
            info.styles.push((i..end, Flags { mention: true, ..Flags::default() }));
            i = end;
            continue;
        }
        if b[i] == b':' && boundary && !taken(info, i) {
            let mut end = i + 1;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || matches!(b[end], b'_' | b'-' | b'+')) {
                end += 1;
            }
            if end > i + 1 && end < b.len() && b[end] == b':' {
                info.styles.push((i..end + 1, Flags { dim: true, ..Flags::default() }));
                i = end + 1;
                continue;
            }
        }
        i += line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
}

pub const NOTE_OPEN: &str = "⟦";
pub const NOTE_CLOSE: &str = "⟧";

/// A note bracket's place: its line and its byte in that line
pub type NoteAt = (usize, usize);

/// The ⟦notes⟧ in some lines: each ⟦ and the first ⟧ after it, across lines
/// too, a second ⟦ before that ⟧ leaving the first one unclosed. The pairs,
/// and the brackets without their other half.
pub fn scan_notes(lines: &[String]) -> (Vec<(NoteAt, NoteAt)>, Vec<NoteAt>) {
    let mut pairs = Vec::new();
    let mut broken = Vec::new();
    let mut open: Option<NoteAt> = None;
    for (l, line) in lines.iter().enumerate() {
        for (c, ch) in line.char_indices() {
            match ch {
                '⟦' => broken.extend(open.replace((l, c))),
                '⟧' => match open.take() {
                    Some(o) => pairs.push((o, (l, c))),
                    None => broken.push((l, c)),
                },
                _ => {}
            }
        }
    }
    broken.extend(open);
    (pairs, broken)
}

/// ⟦Notes⟧ to the agent, across lines too: their text and brackets, and a
/// bracket without its other half
fn mark_notes(lines: &[String], infos: &mut [LineInfo]) {
    let flags = |f: fn(&mut Flags)| {
        let mut x = Flags::default();
        f(&mut x);
        x
    };
    let (pairs, broken) = scan_notes(lines);
    let w = NOTE_OPEN.len();
    for ((ol, oc), (l, c)) in pairs {
        infos[ol].note_opens.push(oc);
        infos[ol].styles.push((oc..oc + w, flags(|f| f.note_bracket = true)));
        infos[l].styles.push((c..c + NOTE_CLOSE.len(), flags(|f| f.note_bracket = true)));
        for (k, info) in infos.iter_mut().enumerate().take(l + 1).skip(ol) {
            let a = if k == ol { oc + w } else { 0 };
            let b = if k == l { c } else { lines[k].len() };
            if a < b {
                info.styles.push((a..b, flags(|f| f.note = true)));
            }
        }
    }
    for (l, c) in broken {
        infos[l].styles.push((c..c + w, flags(|f| f.note_broken = true)));
    }
}

/// Bare URLs and @mentions, outside code and links. A mention is `@Name`,
/// or `@[Full Name]` for one of several words, whose brackets are hidden
/// where the text is rendered (`hide`)
fn mark_urls_and_mentions(line: &str, info: &mut LineInfo, hide: bool) {
    let taken = |info: &LineInfo, at: usize| {
        let f = info.flags_at(at);
        f.code || f.link
    };
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &line[i..];
        let word_start = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if word_start && (rest.starts_with("https://") || rest.starts_with("http://")) && !taken(info, i) {
            let mut end = i + rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>').unwrap_or(rest.len());
            while end > i && matches!(b[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'"' | b')') {
                end -= 1;
            }
            info.styles.push((i..end, Flags { link: true, ..Flags::default() }));
            // Slack's <url|label>: the URL ends at the bar
            let url = line[i..end].split('|').next().unwrap_or_default();
            info.links.push((i..end, url.to_string()));
            i = end.max(i + 1);
            continue;
        }
        if b[i] == b'@' && word_start && !taken(info, i) {
            if let Some(close) = rest.strip_prefix("@[").and_then(|r| r.find(']')).filter(|&n| !rest[2..2 + n].trim().is_empty()) {
                let end = i + 2 + close + 1;
                info.styles.push((i..end, Flags { mention: true, ..Flags::default() }));
                if hide {
                    info.hidden.push(i + 1..i + 2);
                    info.hidden.push(end - 1..end);
                }
                i = end;
                continue;
            }
            if rest[1..].chars().next().is_some_and(char::is_alphabetic) {
                let mut end = i + 1;
                for c in rest[1..].chars() {
                    if !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')) {
                        break;
                    }
                    end += c.len_utf8();
                }
                while end > i + 1 && matches!(b[end - 1], b'.' | b'-') {
                    end -= 1;
                }
                info.styles.push((i..end, Flags { mention: true, ..Flags::default() }));
                i = end;
                continue;
            }
        }
        i += line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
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

/// A list item's marker at the start of a line, indent removed
pub struct ListMarker {
    pub ordered: bool,
    /// Where the bullet (- * +), or the number with its . or ), ends
    pub mark: usize,
    /// Where the spaces after it end, up to four of them
    pub end: usize,
}

pub fn parse_marker(s: &str) -> Option<ListMarker> {
    let b = s.as_bytes();
    let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let ordered = match b.get(d) {
        Some(b'-' | b'*' | b'+') if d == 0 => false,
        Some(b'.' | b')') if d > 0 => true,
        _ => return None,
    };
    let mark = d + 1;
    let mut end = mark;
    while end < b.len() && b[end] == b' ' && end - mark < 4 {
        end += 1;
    }
    Some(ListMarker { ordered, mark, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn an(lines: &[&str]) -> Analysis {
        analyze(&lines.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_link_hides_its_brackets_and_url_and_gets_an_icon() {
        let a = an(&["See [the doc](https://x.io/a) end"]);
        let l = &a.lines[0];
        assert!(l.is_hidden(4), "[");
        assert!(!l.is_hidden(5), "the text");
        assert!((12..29).all(|c| l.is_hidden(c)), "](url)");
        assert_eq!(l.icons, vec![(5, LINK_ICON)]);
    }

    #[test]
    fn a_code_span_hides_its_backticks() {
        let l = &an(&["a `b` c"]).lines[0];
        assert!(l.is_hidden(2) && l.is_hidden(4) && !l.is_hidden(3));
        assert!(l.flags_at(3).code);
    }

    #[test]
    fn a_heading_hides_its_hashes() {
        let l = &an(&["## Title"]).lines[0];
        assert_eq!(l.kind, Kind::Heading(2));
        assert_eq!(l.heading_end, 3);
    }

    #[test]
    fn a_nested_item_finds_its_marker_after_its_indent() {
        let a = an(&["* a", "    - b"]);
        let m = a.lines[1].marker.as_ref().expect("marker");
        assert_eq!((m.start, m.end, m.depth), (4, 6, 2));
    }

    #[test]
    fn a_quote_starting_with_a_type_is_a_callout() {
        let a = an(&["> [!NOTE]", "> text", "", "plain"]);
        assert_eq!(a.lines[0].callout_marker, Some(2..9));
        assert_eq!(a.lines[1].callout, Some(Callout::Note));
        assert_eq!(a.lines[3].callout, None);
        assert_eq!(an(&["> [!nope]"]).lines[0].callout, None, "an unknown type is a plain quote");
    }

    #[test]
    fn bare_urls_and_mentions_are_marked_outside_code() {
        let l = &an(&["see https://x.io/a, @anton and `@not`"]).lines[0];
        assert!(l.flags_at(4).link && l.flags_at(17).link && !l.flags_at(18).link, "the URL, not its comma");
        assert!(l.flags_at(20).mention && l.flags_at(25).mention);
        assert!(!l.flags_at(33).mention, "not inside code");
    }

    #[test]
    fn a_mention_of_several_words_is_bracketed_and_its_brackets_hidden_where_rendered() {
        let line = "ask @[Nicolas Fischer] and @Élodie, not @[ ] or a@b.io";
        let at = |s: &str| line.find(s).unwrap();
        for d in [Dialect::Markdown, Dialect::Mrkdwn, Dialect::Plain] {
            let l = &as_dialect(&[line], d).lines[0];
            assert!(l.flags_at(at("@[N")).mention && l.flags_at(at("Fischer")).mention && l.flags_at(at("] and")).mention, "{d:?}");
            assert!(!l.flags_at(at(" and")).mention, "{d:?}: the name ends at its bracket");
            assert!(l.flags_at(at("Élodie") + 2).mention, "{d:?}: a name may start with any letter");
            assert!(!l.flags_at(at("@[ ]")).mention && !l.flags_at(at("@b")).mention, "{d:?}");
            let hidden = l.is_hidden(at("[N")) && l.is_hidden(at("] and"));
            assert_eq!(hidden, d != Dialect::Plain, "{d:?}: brackets hidden only where rendered");
        }
    }

    #[test]
    fn notes_are_marked_across_lines_and_a_lone_bracket_is_broken() {
        let a = an(&["a ⟦fix", "this⟧ b ⟧ c ⟦"]);
        assert!(a.lines[0].flags_at(2).note_bracket);
        assert!(a.lines[0].flags_at(5).note && a.lines[1].flags_at(0).note);
        assert!(a.lines[1].flags_at(4).note_bracket);
        assert!(a.lines[1].flags_at(10).note_broken, "a ⟧ with no ⟦");
        let last = "this⟧ b ⟧ c ⟦".rfind('⟦').unwrap();
        assert!(a.lines[1].flags_at(last).note_broken, "a ⟦ never closed");
    }

    #[test]
    fn a_note_in_the_front_matter_is_marked_as_one() {
        for d in [Dialect::Markdown, Dialect::Mrkdwn, Dialect::Plain] {
            let a = as_dialect(&["---", "destination: slack", "channel: ⟦which one?⟧", "---", "Body ⟦x⟧"], d);
            let at = "channel: ".len();
            assert!(a.lines[2].flags_at(at).note_bracket && a.lines[2].flags_at(at + "⟦".len()).note, "{d:?}");
            assert!(a.lines[4].flags_at("Body ".len()).note_bracket, "{d:?}: the body's notes still");
        }
    }

    fn as_dialect(lines: &[&str], d: Dialect) -> Analysis {
        analyze_as(&lines.iter().map(|s| s.to_string()).collect::<Vec<_>>(), d)
    }

    #[test]
    fn headings_have_githubs_anchors() {
        let lines: Vec<String> = ["# The *Plan*: v2", "## Open `questions`?", "text", "## Open questions", "Setext", "===="]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let an = analyze(&lines);
        let anchors = heading_anchors(&lines, &an);
        let anchors: Vec<(usize, &str)> = anchors.iter().map(|(l, a)| (*l, a.as_str())).collect();
        assert_eq!(anchors, vec![(0, "the-plan-v2"), (1, "open-questions"), (3, "open-questions-1"), (4, "setext")]);
    }

    #[test]
    fn slack_reads_stars_as_bold_and_has_no_headings_or_links() {
        let a = as_dialect(&["*bold* _it_ ~gone~", "# not a heading", "[t](https://x.io) #general :wave:"], Dialect::Mrkdwn);
        let l = &a.lines[0];
        assert!(l.flags_at(1).bold && !l.flags_at(1).italic && l.is_hidden(0));
        assert!(l.flags_at(8).italic && l.flags_at(13).strike);
        assert_eq!(a.lines[1].kind, Kind::Text);
        assert!(!a.lines[2].is_hidden(0) && a.lines[2].icons.is_empty(), "a Markdown link stays as typed");
        assert!(a.lines[2].flags_at(19).mention, "#general");
        assert!(a.lines[2].flags_at(28).dim, ":wave:");
        let a = as_dialect(&["about ~3 and ~4 hours"], Dialect::Mrkdwn);
        assert!(!a.lines[0].flags_at(7).strike, "a ~ meaning about isn't a strike");
    }

    #[test]
    fn plain_text_renders_nothing_but_marks_its_destinations_bits() {
        let a = as_dialect(&["Body: **not bold** @Ann"], Dialect::Plain);
        assert!(!a.lines[0].is_hidden(6) && !a.lines[0].flags_at(8).bold);
        assert!(a.lines[0].flags_at(20).mention);
        let long = "x".repeat(80);
        let a = as_dialect(&[&long], Dialect::Commit);
        assert!(!a.lines[0].flags_at(71).over && a.lines[0].flags_at(72).over);
    }

    #[test]
    fn front_matter_is_marked_apart_and_the_text_after_it_read_as_usual() {
        let a = an(&["---", "destination: slack", "to: @Ann", "# not a heading", "---", "# Title"]);
        assert_eq!(a.lines[0].kind, Kind::MetaFence { open: true });
        assert_eq!(a.lines[4].kind, Kind::MetaFence { open: false });
        assert_eq!(a.lines[1].kind, Kind::MetaField { value: 13, label: 11 });
        assert!(a.lines[1].flags_at(0).dim && a.lines[1].is_hidden(11) && !a.lines[1].flags_at(13).dim);
        assert!(a.lines[2].flags_at(5).mention);
        assert_eq!(a.lines[3].kind, Kind::MetaField { value: 0, label: 11 });
        assert_eq!(a.lines[5].kind, Kind::Heading(1));
    }

    #[test]
    fn a_table_records_its_rows_and_cells() {
        let a = an(&["| a | b |", "|---|---|", "| c | d |"]);
        let t = &a.tables[0];
        assert_eq!(t.delim, 1);
        assert_eq!(t.rows.iter().map(|r| (r.0, r.1.len())).collect::<Vec<_>>(), vec![(0, 2), (2, 2)]);
        assert!(a.lines.iter().all(|l| l.kind == Kind::Table(0)));
    }
}
