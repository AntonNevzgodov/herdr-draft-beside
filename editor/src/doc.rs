// The draft's text as lines, with a cursor, a selection anchor and undo.
// Columns are byte offsets into a line, always on a grapheme boundary.
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Pos { line, col }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Insert,
    Delete,
    Other,
}

struct Snapshot {
    lines: Vec<String>,
    cursor: Pos,
}

pub struct Doc {
    pub lines: Vec<String>,
    pub cursor: Pos,
    pub anchor: Option<Pos>,
    pub version: u64,
    trailing_newline: bool,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<(EditKind, Instant)>,
}

fn split(text: &str) -> (Vec<String>, bool) {
    let text = text.replace("\r\n", "\n");
    let trailing = text.ends_with('\n');
    let body = if trailing { &text[..text.len() - 1] } else { &text[..] };
    (body.split('\n').map(str::to_string).collect(), trailing)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Doc {
    pub fn new(text: &str) -> Self {
        let (lines, trailing_newline) = split(text);
        Doc {
            lines,
            cursor: Pos::default(),
            anchor: None,
            version: 0,
            trailing_newline,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }

    pub fn text(&self) -> String {
        let mut t = self.lines.join("\n");
        if self.trailing_newline {
            t.push('\n');
        }
        t
    }

    /// Replaces the whole text (a reload or a merge), keeping the cursor's
    /// line and column where they still exist. Undo can step back over it.
    pub fn replace_text(&mut self, text: &str) {
        self.snapshot(EditKind::Other);
        let (lines, trailing) = split(text);
        self.lines = lines;
        self.trailing_newline = trailing;
        self.cursor = self.clamp(self.cursor);
        self.anchor = self.anchor.map(|a| self.clamp(a));
        self.version += 1;
    }

    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = p.col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        Pos::new(line, col)
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor?;
        if a == self.cursor {
            return None;
        }
        Some(if a < self.cursor { (a, self.cursor) } else { (self.cursor, a) })
    }

    /// Puts the cursor at p; selecting, from where the selection started
    pub fn move_to(&mut self, p: Pos, select: bool) {
        if !select {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.clamp(p);
        self.keep_notes_whole();
    }

    pub fn select_all(&mut self) {
        let last = self.lines.len() - 1;
        self.anchor = Some(Pos::new(0, 0));
        self.cursor = Pos::new(last, self.lines[last].len());
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        if a.line == b.line {
            return Some(self.lines[a.line][a.col..b.col].to_string());
        }
        let mut out = self.lines[a.line][a.col..].to_string();
        for l in a.line + 1..b.line {
            out.push('\n');
            out.push_str(&self.lines[l]);
        }
        out.push('\n');
        out.push_str(&self.lines[b.line][..b.col]);
        Some(out)
    }

    fn snapshot(&mut self, kind: EditKind) {
        let now = Instant::now();
        let grouped = matches!(self.last_edit, Some((k, t)) if k == kind && kind != EditKind::Other
            && now.duration_since(t) < Duration::from_millis(1000));
        if !grouped {
            self.undo.push(Snapshot { lines: self.lines.clone(), cursor: self.cursor });
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some((kind, now));
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(Snapshot { lines: std::mem::replace(&mut self.lines, s.lines), cursor: self.cursor });
            self.cursor = self.clamp(s.cursor);
            self.anchor = None;
            self.last_edit = None;
            self.version += 1;
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(Snapshot { lines: std::mem::replace(&mut self.lines, s.lines), cursor: self.cursor });
            self.cursor = self.clamp(s.cursor);
            self.anchor = None;
            self.last_edit = None;
            self.version += 1;
        }
    }

    /// The draft's notes: each ⟦ and the first ⟧ after it, a second ⟦
    /// before that ⟧ leaving the first one unclosed
    pub fn note_pairs(&self) -> Vec<(Pos, Pos)> {
        let mut pairs = Vec::new();
        let mut open: Option<Pos> = None;
        for (l, line) in self.lines.iter().enumerate() {
            for (c, ch) in line.char_indices() {
                match ch {
                    '⟦' => open = Some(Pos::new(l, c)),
                    '⟧' => {
                        if let Some(o) = open.take() {
                            pairs.push((o, Pos::new(l, c)));
                        }
                    }
                    _ => {}
                }
            }
        }
        pairs
    }

    /// A selection never holds part of a note: started outside one, its
    /// moving end goes past a note it reaches into (after the ⟧ going on,
    /// before the ⟦ going back); started inside one, it stays within that
    /// note's text
    pub fn keep_notes_whole(&mut self) {
        let Some(anchor) = self.anchor else { return };
        let bracket = '⟦'.len_utf8();
        // inside: from just after the ⟦ to just before the ⟧
        let inside = |p: Pos, (o, c): (Pos, Pos)| p >= Pos::new(o.line, o.col + bracket) && p <= c;
        let pairs = self.note_pairs();
        if let Some(&(o, c)) = pairs.iter().find(|n| inside(anchor, **n)) {
            let start = Pos::new(o.line, o.col + bracket);
            self.cursor = self.cursor.clamp(start, c);
        } else if let Some(&(o, c)) = pairs.iter().find(|n| inside(self.cursor, **n)) {
            self.cursor = if self.cursor >= anchor { Pos::new(c.line, c.col + bracket) } else { o };
        }
    }

    /// Removes a..b, and with it the other bracket of any note that would
    /// lose just one, so a note never keeps half its brackets
    fn remove(&mut self, a: Pos, b: Pos) {
        let within = |p: Pos| p >= a && p < b;
        let mut partners: Vec<Pos> = self
            .note_pairs()
            .into_iter()
            .filter_map(|(o, c)| match (within(o), within(c)) {
                (true, false) => Some(c),
                (false, true) => Some(o),
                _ => None,
            })
            .collect();
        // from the end, so earlier positions stay put
        partners.sort();
        let mut cursor = a;
        for p in partners.iter().rev().filter(|p| **p >= b) {
            self.lines[p.line].replace_range(p.col..p.col + '⟦'.len_utf8(), "");
        }
        self.remove_range(a, b);
        for p in partners.iter().rev().filter(|p| **p < a) {
            self.lines[p.line].replace_range(p.col..p.col + '⟦'.len_utf8(), "");
            if p.line == cursor.line {
                cursor.col -= '⟦'.len_utf8();
            }
        }
        self.cursor = cursor;
    }

    fn remove_range(&mut self, a: Pos, b: Pos) {
        if a.line == b.line {
            self.lines[a.line].replace_range(a.col..b.col, "");
        } else {
            let tail = self.lines[b.line][b.col..].to_string();
            self.lines[a.line].truncate(a.col);
            self.lines[a.line].push_str(&tail);
            self.lines.drain(a.line + 1..=b.line);
        }
        self.cursor = a;
        self.anchor = None;
        self.version += 1;
    }

    fn delete_selection(&mut self) -> bool {
        if let Some((a, b)) = self.selection() {
            self.remove(a, b);
            true
        } else {
            self.anchor = None;
            false
        }
    }

    pub fn insert(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        self.snapshot(if s.contains('\n') || s.len() > 1 { EditKind::Other } else { EditKind::Insert });
        self.delete_selection();
        let Pos { line, col } = self.cursor;
        let tail = self.lines[line].split_off(col);
        let mut parts = s.split('\n');
        self.lines[line].push_str(parts.next().unwrap_or(""));
        let mut cur = line;
        for p in parts {
            cur += 1;
            self.lines.insert(cur, p.to_string());
        }
        let col = self.lines[cur].len();
        self.lines[cur].push_str(&tail);
        self.cursor = Pos::new(cur, col);
        self.version += 1;
    }

    /// Enter: a new line, continuing a list item's marker; on an empty item,
    /// the marker goes instead
    pub fn newline(&mut self) {
        let line = &self.lines[self.cursor.line];
        let indent: String = line.chars().take_while(|c| *c == ' ').collect();
        let rest = &line[indent.len()..];
        let marker = list_marker(rest);
        if let Some((m, len)) = &marker {
            if rest.len() == *len && self.selection().is_none() {
                self.snapshot(EditKind::Other);
                self.lines[self.cursor.line].clear();
                self.cursor.col = 0;
                self.version += 1;
                return;
            }
            let next = format!("\n{indent}{m}");
            self.insert(&next);
        } else {
            self.insert(&format!("\n{indent}"));
        }
    }

    /// A deletion of a..b that would cut into a note selects instead: the
    /// range grown to hold its notes whole, so the next deletion takes the
    /// whole note. Text within a note's brackets deletes as usual. True when
    /// it selected.
    fn select_if_cutting_note(&mut self, a: Pos, b: Pos) -> bool {
        let bracket = '⟦'.len_utf8();
        let (mut s, mut e) = (a, b);
        let pairs = self.note_pairs();
        loop {
            let mut grew = false;
            for &(o, c) in &pairs {
                let end = Pos::new(c.line, c.col + bracket);
                let touches = s < end && e > o;
                let whole = s <= o && e >= end;
                let within_text = s >= Pos::new(o.line, o.col + bracket) && e <= c;
                if touches && !whole && !within_text {
                    s = s.min(o);
                    e = e.max(end);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        if (s, e) == (a, b) {
            return false;
        }
        self.anchor = Some(e);
        self.cursor = s;
        true
    }

    /// Deletes a..b as one step of this kind, or selects the notes it would
    /// cut into
    fn delete_range(&mut self, a: Pos, b: Pos, kind: EditKind) {
        if a == b || self.select_if_cutting_note(a, b) {
            return;
        }
        self.snapshot(kind);
        self.remove(a, b);
    }

    /// Deletes the selection, if there's one
    fn take_selection(&mut self, kind: EditKind) -> bool {
        if self.selection().is_none() {
            self.anchor = None;
            return false;
        }
        self.snapshot(kind);
        self.delete_selection()
    }

    pub fn backspace(&mut self) {
        if self.take_selection(EditKind::Delete) {
            return;
        }
        let Pos { line, col } = self.cursor;
        if col > 0 {
            let prev = self.prev_boundary(self.cursor);
            self.delete_range(prev, self.cursor, EditKind::Delete);
        } else if line > 0 {
            let at = Pos::new(line - 1, self.lines[line - 1].len());
            self.delete_range(at, self.cursor, EditKind::Delete);
        }
    }

    pub fn delete(&mut self) {
        if self.take_selection(EditKind::Delete) {
            return;
        }
        let next = self.next_boundary(self.cursor);
        self.delete_range(self.cursor, next, EditKind::Delete);
    }

    pub fn delete_word_back(&mut self) {
        if self.take_selection(EditKind::Other) {
            return;
        }
        let start = self.word_left(self.cursor);
        self.delete_range(start, self.cursor, EditKind::Other);
    }

    /// Whether the place is within a note's text: after its ⟦, up to its ⟧
    pub fn in_note(&self, p: Pos) -> bool {
        self.note_pairs().iter().any(|&(o, c)| o < p && p <= c)
    }

    /// Ctrl+Shift+Enter: an empty ⟦note⟧ with the cursor inside, or the
    /// selection wrapped in one with the cursor before its ⟧. Notes don't
    /// nest: nothing inside a note, nor when the selection holds a bracket
    /// of its own. One undo step.
    pub fn note(&mut self) -> bool {
        const OPEN: &str = "⟦";
        const CLOSE: &str = "⟧";
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        if self.in_note(a) || self.in_note(b) {
            return false;
        }
        match self.selection() {
            Some((a, b)) => {
                let text = self.selected_text().unwrap_or_default();
                if text.contains(OPEN) || text.contains(CLOSE) {
                    return false;
                }
                self.snapshot(EditKind::Other);
                self.lines[b.line].insert_str(b.col, CLOSE);
                self.lines[a.line].insert_str(a.col, OPEN);
                let shift = if a.line == b.line { OPEN.len() } else { 0 };
                self.cursor = Pos::new(b.line, b.col + shift);
            }
            None => {
                self.snapshot(EditKind::Other);
                let Pos { line, col } = self.cursor;
                self.lines[line].insert_str(col, &format!("{OPEN}{CLOSE}"));
                self.cursor = Pos::new(line, col + OPEN.len());
            }
        }
        self.anchor = None;
        self.version += 1;
        true
    }

    /// Where the selection is and what it says, for an ask: "line 3:5-12" or
    /// "lines 3:5-4:2" (columns in characters from 1, the end inclusive), and
    /// its text with each line trimmed, joined by " ⏎ ", cut to 160
    /// characters
    pub fn ask_place(&self) -> Option<(String, String)> {
        let (a, mut b) = self.selection()?;
        // a selection ending at a line start ends with the line before's break
        if b.col == 0 && b.line > a.line {
            b = Pos::new(b.line - 1, self.lines[b.line - 1].len());
        }
        let chars = |p: Pos| self.lines[p.line][..p.col].chars().count();
        let (sl, sc, el, ec) = (a.line + 1, chars(a) + 1, b.line + 1, chars(b));
        let place = if sl == el {
            if ec > sc { format!("line {sl}:{sc}-{ec}") } else { format!("line {sl}:{sc}") }
        } else {
            format!("lines {sl}:{sc}-{el}:{ec}")
        };
        let joined = self.selected_text()?.lines().map(str::trim).collect::<Vec<_>>().join(" ⏎ ");
        let quote = if joined.chars().count() > 160 {
            joined.chars().take(160).collect::<String>() + "…"
        } else {
            joined
        };
        Some((place, quote))
    }

    /// Cmd+Backspace: everything before the cursor on its line
    pub fn delete_to_line_start(&mut self) {
        if self.take_selection(EditKind::Other) {
            return;
        }
        let Pos { line, col } = self.cursor;
        if col > 0 {
            self.delete_range(Pos::new(line, 0), self.cursor, EditKind::Other);
        } else {
            self.backspace();
        }
    }

    /// Where text shows (ignoring case, ASCII letters), as ranges
    pub fn find_all(&self, text: &str) -> Vec<(Pos, Pos)> {
        let mut out = Vec::new();
        if text.is_empty() {
            return out;
        }
        let needle = text.to_ascii_lowercase();
        for (l, line) in self.lines.iter().enumerate() {
            let hay = line.to_ascii_lowercase();
            let mut from = 0;
            while let Some(i) = hay[from..].find(&needle) {
                let a = from + i;
                out.push((Pos::new(l, a), Pos::new(l, a + needle.len())));
                from = a + needle.len().max(1);
            }
        }
        out
    }

    pub fn prev_boundary(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return if p.line > 0 { Pos::new(p.line - 1, self.lines[p.line - 1].len()) } else { p };
        }
        let text = &self.lines[p.line][..p.col];
        let i = text.grapheme_indices(true).last().map(|(i, _)| i).unwrap_or(0);
        Pos::new(p.line, i)
    }

    pub fn next_boundary(&self, p: Pos) -> Pos {
        let text = &self.lines[p.line];
        if p.col >= text.len() {
            return if p.line + 1 < self.lines.len() { Pos::new(p.line + 1, 0) } else { p };
        }
        let g = text[p.col..].graphemes(true).next().map(str::len).unwrap_or(0);
        Pos::new(p.line, p.col + g)
    }

    pub fn word_left(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return self.prev_boundary(p);
        }
        let text = &self.lines[p.line][..p.col];
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = chars.len();
        while i > 0 && !is_word(chars[i - 1].1) {
            i -= 1;
        }
        while i > 0 && is_word(chars[i - 1].1) {
            i -= 1;
        }
        Pos::new(p.line, if i < chars.len() { chars[i].0 } else { 0 })
    }

    pub fn word_right(&self, p: Pos) -> Pos {
        let text = &self.lines[p.line];
        if p.col >= text.len() {
            return self.next_boundary(p);
        }
        let mut it = text[p.col..].char_indices().peekable();
        let mut end = text.len() - p.col;
        while let Some(&(_, c)) = it.peek() {
            if is_word(c) {
                break;
            }
            it.next();
        }
        while let Some(&(i, c)) = it.peek() {
            if !is_word(c) {
                end = i;
                break;
            }
            it.next();
        }
        Pos::new(p.line, p.col + end)
    }

    /// The word around p, for a double click
    pub fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let text = &self.lines[p.line];
        let mut a = p.col;
        let mut b = p.col;
        let before: Vec<(usize, char)> = text[..p.col].char_indices().collect();
        for &(i, c) in before.iter().rev() {
            if !is_word(c) {
                break;
            }
            a = i;
        }
        for (i, c) in text[p.col..].char_indices() {
            if !is_word(c) {
                break;
            }
            b = p.col + i + c.len_utf8();
        }
        (Pos::new(p.line, a), Pos::new(p.line, b))
    }
}

/// A list item's marker at the start of s (indent removed): the marker to
/// continue with on a new line, and the marker's length in s
pub fn list_marker(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        if s[2..].starts_with("[ ] ") || s[2..].starts_with("[x] ") {
            return Some((format!("{} [ ] ", b[0] as char), 6));
        }
        return Some((format!("{} ", b[0] as char), 2));
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && b.len() > digits + 1 && matches!(b[digits], b'.' | b')') && b[digits + 1] == b' ' {
        let n: u64 = s[..digits].parse().ok()?;
        return Some((format!("{}{} ", n + 1, b[digits] as char), digits + 2));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str, line: usize, col: usize) -> Doc {
        let mut d = Doc::new(text);
        d.cursor = Pos::new(line, col);
        d
    }

    #[test]
    fn enter_continues_a_list_item_and_ends_an_empty_one() {
        let mut d = doc("- one", 0, 5);
        d.newline();
        assert_eq!(d.lines, vec!["- one", "- "]);
        d.newline();
        assert_eq!(d.lines, vec!["- one", ""], "Enter on an empty item drops its marker");
        let mut d = doc("  1. one", 0, 8);
        d.newline();
        assert_eq!(d.lines[1], "  2. ", "a numbered item counts on, indent kept");
    }

    #[test]
    fn backspace_at_a_line_start_joins_it_to_the_one_before() {
        let mut d = doc("ab\ncd", 1, 0);
        d.backspace();
        assert_eq!(d.lines, vec!["abcd"]);
        assert_eq!(d.cursor, Pos::new(0, 2));
    }

    #[test]
    fn typing_undoes_as_one_step() {
        let mut d = doc("", 0, 0);
        for c in ["a", "b", "c"] {
            d.insert(c);
        }
        d.undo();
        assert_eq!(d.lines, vec![""]);
        d.redo();
        assert_eq!(d.lines, vec!["abc"]);
    }

    #[test]
    fn word_moves_skip_punctuation_and_spaces() {
        let d = doc("one, two_three four", 0, 0);
        assert_eq!(d.word_right(Pos::new(0, 0)), Pos::new(0, 3));
        assert_eq!(d.word_right(Pos::new(0, 3)), Pos::new(0, 14));
        assert_eq!(d.word_left(Pos::new(0, 14)), Pos::new(0, 5));
    }

    #[test]
    fn a_selection_is_replaced_by_what_is_typed() {
        let mut d = doc("hello world", 0, 0);
        d.anchor = Some(Pos::new(0, 6));
        d.cursor = Pos::new(0, 11);
        d.insert("there");
        assert_eq!(d.lines, vec!["hello there"]);
    }

    #[test]
    fn a_note_goes_in_empty_or_around_the_selection() {
        let mut d = doc("hello world", 0, 5);
        d.note();
        assert_eq!(d.lines[0], "hello⟦⟧ world");
        assert_eq!(d.cursor, Pos::new(0, 5 + "⟦".len()), "typing goes inside");
        let mut d = doc("hello world", 0, 11);
        d.anchor = Some(Pos::new(0, 6));
        d.note();
        assert_eq!(d.lines[0], "hello ⟦world⟧");
        assert_eq!(d.cursor, Pos::new(0, "hello ⟦world".len()), "typing goes before the ⟧");
        d.undo();
        assert_eq!(d.lines[0], "hello world", "one undo step");
    }

    #[test]
    fn notes_dont_nest() {
        let mut d = doc("a ⟦note⟧ b", 0, "a ⟦no".len());
        assert!(!d.note(), "inside a note");
        d.cursor = Pos::new(0, "a ⟦note".len());
        assert!(!d.note(), "just before its ⟧");
        d.anchor = Some(Pos::new(0, "a ⟦".len()));
        assert!(!d.note(), "a selection inside a note");
        assert_eq!(d.lines[0], "a ⟦note⟧ b");
        let mut d = doc("a ⟦note⟧ b", 0, "a ⟦note⟧".len());
        assert!(d.note(), "right after one");
        assert_eq!(d.lines[0], "a ⟦note⟧⟦⟧ b");
        let mut d = doc("a ⟦note⟧ b", 0, 2);
        assert!(d.note(), "right before one");
        assert_eq!(d.lines[0], "a ⟦⟧⟦note⟧ b");
    }

    #[test]
    fn an_ask_names_the_selections_place_and_quotes_it() {
        let mut d = doc("  first line\nsecond", 0, 2);
        d.anchor = Some(Pos::new(0, 2));
        d.cursor = Pos::new(0, 7);
        assert_eq!(d.ask_place(), Some(("line 1:3-7".into(), "first".into())));
        d.cursor = Pos::new(1, 3);
        assert_eq!(d.ask_place(), Some(("lines 1:3-2:3".into(), "first line ⏎ sec".into())));
        d.cursor = Pos::new(1, 0);
        assert_eq!(d.ask_place().unwrap().0, "line 1:3-12", "ending at a line start: the line before");
    }

    #[test]
    fn a_deletion_reaching_a_note_selects_it_whole_then_deletes_it() {
        let line = "a ⟦fix this⟧ b";
        let open = line.find('⟦').unwrap();
        let after = line.find('⟧').unwrap() + '⟧'.len_utf8();
        // Backspace after the ⟧: the note selected, nothing deleted, no undo step
        let mut d = doc(line, 0, after);
        d.backspace();
        assert_eq!(d.lines[0], line);
        assert_eq!(d.selection(), Some((Pos::new(0, open), Pos::new(0, after))));
        d.backspace();
        assert_eq!(d.lines[0], "a  b", "the next one deletes the whole note");
        d.undo();
        assert_eq!(d.lines[0], line, "one undo step back");
        // Delete before the ⟦, and from just inside either bracket
        for col in [open, open + '⟦'.len_utf8()] {
            let mut d = doc(line, 0, col);
            if col == open { d.delete() } else { d.backspace() }
            assert_eq!(d.selection(), Some((Pos::new(0, open), Pos::new(0, after))), "at {col}");
        }
        // within its text, deleting works as usual
        let mut d = doc(line, 0, open + '⟦'.len_utf8() + 3);
        d.backspace();
        assert_eq!(d.lines[0], "a ⟦fi this⟧ b");
        // Cmd+Backspace from inside it would cut its ⟦ away: it selects the
        // note too, with what it would have deleted
        let mut d = doc(line, 0, open + '⟦'.len_utf8() + 3);
        d.delete_to_line_start();
        assert_eq!(d.selection(), Some((Pos::new(0, 0), Pos::new(0, after))));
        assert_eq!(d.lines[0], line);
        // one holding the whole note deletes it with the rest
        let mut d = doc(line, 0, line.len());
        d.delete_to_line_start();
        assert_eq!(d.lines[0], "");
        // across lines
        let mut d = doc("x ⟦one\ntwo⟧ y", 0, 2);
        d.delete();
        assert_eq!(d.selection(), Some((Pos::new(0, 2), Pos::new(1, "two⟧".len()))));
        d.delete();
        assert_eq!(d.lines, vec!["x  y"]);
    }

    #[test]
    fn a_selection_takes_a_note_whole_from_outside_and_stays_in_it_from_inside() {
        let line = "ab ⟦note text⟧ cd";
        let open = line.find('⟦').unwrap();
        let close = line.find('⟧').unwrap();
        let after = close + '⟧'.len_utf8();
        let mut d = doc(line, 0, 0);
        // from outside, forward into the note: past its ⟧
        d.anchor = Some(Pos::new(0, 1));
        d.cursor = Pos::new(0, open + 5);
        d.keep_notes_whole();
        assert_eq!(d.cursor, Pos::new(0, after));
        // from outside, back into it: before its ⟦
        d.anchor = Some(Pos::new(0, line.len()));
        d.cursor = Pos::new(0, close);
        d.keep_notes_whole();
        assert_eq!(d.cursor, Pos::new(0, open));
        // from inside: kept within its text both ways
        d.anchor = Some(Pos::new(0, open + 5));
        d.cursor = Pos::new(0, line.len());
        d.keep_notes_whole();
        assert_eq!(d.cursor, Pos::new(0, close));
        d.cursor = Pos::new(0, 0);
        d.keep_notes_whole();
        assert_eq!(d.cursor, Pos::new(0, open + '⟦'.len_utf8()));
        // a selection around a whole note is left as it is
        d.anchor = Some(Pos::new(0, 0));
        d.cursor = Pos::new(0, line.len());
        d.keep_notes_whole();
        assert_eq!(d.cursor, Pos::new(0, line.len()));
    }

    #[test]
    fn the_text_keeps_its_trailing_newline() {
        assert_eq!(Doc::new("a\nb\n").text(), "a\nb\n");
        assert_eq!(Doc::new("a\nb").text(), "a\nb");
    }
}
