// Keys that edit text and the mouse selecting it, alike in the draft and
// in the boxes' inputs, and the boxes' input itself: one line of text
// under a "› " prompt, wrapped to its box.
use crate::app::SELECTION;
use crate::boxes::{wrap, wrap_line};
use crate::clipboard::{copy, paste};
use crate::doc::{Doc, Pos};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::ops::Range;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    /// Where to, and whether it selects
    Move(Motion, bool),
    SelectAll,
    Type(char),
    Backspace,
    Delete,
    DeleteWord,
    DeleteToLineStart,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
}

impl Edit {
    /// What a key does to text, if it moves in or edits it
    pub fn of(k: &KeyEvent) -> Option<Edit> {
        Edit::on(k, cfg!(target_os = "macos"))
    }

    /// The same on macOS or elsewhere. On macOS Cmd arrives as Super;
    /// Ghostty sends Option+←/→ as Alt+B/F, and Cmd+←/→ and Cmd+Backspace as
    /// Ctrl+A/E/U. Elsewhere there's no Cmd and Ctrl stands in for it, so
    /// Ctrl+A selects all; terminals send Ctrl+Backspace as Ctrl+H.
    fn on(k: &KeyEvent, mac: bool) -> Option<Edit> {
        use Edit::*;
        use Motion::*;
        let m = k.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let sup = m.contains(KeyModifiers::SUPER);
        let cmd = ctrl || sup;
        let shift = m.contains(KeyModifiers::SHIFT);
        let alt = m.contains(KeyModifiers::ALT);
        let word = alt || ctrl;
        Some(match k.code {
            KeyCode::Left if sup => Move(LineStart, shift),
            KeyCode::Right if sup => Move(LineEnd, shift),
            KeyCode::Up if sup => Move(Start, shift),
            KeyCode::Down if sup => Move(End, shift),
            KeyCode::Left => Move(if word { WordLeft } else { Left }, shift),
            KeyCode::Right => Move(if word { WordRight } else { Right }, shift),
            KeyCode::Up => Move(Up, shift),
            KeyCode::Down => Move(Down, shift),
            KeyCode::Home => Move(if cmd { Start } else { LineStart }, shift),
            KeyCode::End => Move(if cmd { End } else { LineEnd }, shift),
            KeyCode::Char('b' | 'B') if alt => Move(WordLeft, shift || k.code == KeyCode::Char('B')),
            KeyCode::Char('f' | 'F') if alt => Move(WordRight, shift || k.code == KeyCode::Char('F')),
            KeyCode::Char('a') if ctrl && mac => Move(LineStart, shift),
            KeyCode::Char('e') if ctrl => Move(LineEnd, shift),
            KeyCode::Char('a') if cmd => SelectAll,
            KeyCode::Char('h') if ctrl && !mac => DeleteWord,
            KeyCode::Char('z' | 'Z') if cmd && shift => Redo,
            KeyCode::Char('z') if cmd => Undo,
            KeyCode::Char('y') if ctrl => Redo,
            KeyCode::Char('c') if cmd => Copy,
            KeyCode::Char('x') if cmd => Cut,
            KeyCode::Char('v') if cmd => Paste,
            KeyCode::Char('u') if ctrl => DeleteToLineStart,
            KeyCode::Char('w') if ctrl => DeleteWord,
            KeyCode::Char(c) if !cmd => Type(c),
            KeyCode::Backspace if sup => DeleteToLineStart,
            KeyCode::Backspace if word => DeleteWord,
            KeyCode::Backspace => Backspace,
            KeyCode::Delete => Delete,
            _ => return None,
        })
    }

    /// Does it to the doc. Moving a row up or down takes the layout, so the
    /// caller does that.
    pub fn apply(self, doc: &mut Doc) {
        match self {
            Edit::Move(m, select) => {
                if let Some(p) = target(doc, m, select) {
                    doc.move_to(p, select);
                }
            }
            Edit::SelectAll => doc.select_all(),
            Edit::Type(c) => doc.insert(c.encode_utf8(&mut [0; 4])),
            Edit::Backspace => doc.backspace(),
            Edit::Delete => doc.delete(),
            Edit::DeleteWord => doc.delete_word_back(),
            Edit::DeleteToLineStart => doc.delete_to_line_start(),
            Edit::Undo => doc.undo(),
            Edit::Redo => doc.redo(),
            Edit::Copy => {
                if let Some(t) = doc.selected_text() {
                    copy(&t);
                }
            }
            Edit::Cut => {
                if let Some(t) = doc.selected_text() {
                    copy(&t);
                    doc.backspace();
                }
            }
            Edit::Paste => {
                if let Some(t) = paste() {
                    doc.insert(&t);
                }
            }
        }
    }
}

/// Where a move along the text goes: off a selection, to its end that way
fn target(doc: &Doc, m: Motion, select: bool) -> Option<Pos> {
    use Motion::*;
    let c = doc.cursor;
    let last = doc.lines.len() - 1;
    Some(match (m, doc.selection()) {
        (Left | WordLeft, Some((a, _))) if !select => a,
        (Right | WordRight, Some((_, b))) if !select => b,
        (Left, _) => doc.prev_boundary(c),
        (Right, _) => doc.next_boundary(c),
        (WordLeft, _) => doc.word_left(c),
        (WordRight, _) => doc.word_right(c),
        (LineStart, _) => Pos::new(c.line, 0),
        (LineEnd, _) => Pos::new(c.line, doc.lines[c.line].len()),
        (Start, _) => Pos::new(0, 0),
        (End, _) => Pos::new(last, doc.lines[last].len()),
        (Up | Down, _) => return None,
    })
}

/// How soon after a press another on the same line makes it a double or
/// triple click
const MULTI_CLICK: Duration = Duration::from_millis(400);

/// Selecting with the mouse: a press places the cursor, a second or third
/// quick one on the same line selects the word or the line, and a drag
/// from it grows the selection by that unit, keeping what the press took
#[derive(Default)]
pub struct Selecting {
    /// The last press: when, where, and which of a run of quick ones
    last: Option<(Instant, Pos, u8)>,
    /// While the button is down: its unit (1 a character, 2 a word, 3 a
    /// line) and what the press selected
    held: Option<(u8, Pos, Pos)>,
}

impl Selecting {
    pub fn press(&mut self, doc: &mut Doc, p: Pos) {
        let n = match self.last {
            Some((t, q, n)) if q.line == p.line && t.elapsed() < MULTI_CLICK => n % 3 + 1,
            _ => 1,
        };
        self.last = Some((Instant::now(), p, n));
        let (a, b) = match n {
            2 => doc.word_at(p),
            3 => (Pos::new(p.line, 0), Pos::new(p.line, doc.lines[p.line].len())),
            _ => (p, p),
        };
        doc.anchor = Some(a);
        doc.cursor = b;
        doc.keep_notes_whole();
        self.held = Some((n, a, doc.cursor));
    }

    /// Whether the button went down here and is still down
    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// The pointer at p with the button down: the selection grows to it
    pub fn drag(&mut self, doc: &mut Doc, p: Pos) {
        let Some((unit, s0, s1)) = self.held else { return };
        let (anchor, cursor) = match unit {
            2 => {
                let (a, b) = doc.word_at(p);
                if p < s0 { (s1, a) } else { (s0, b.max(s1)) }
            }
            3 if p.line < s0.line => (s1, Pos::new(p.line, 0)),
            3 => (s0, Pos::new(p.line, doc.lines[p.line].len())),
            _ => (s0, p),
        };
        doc.anchor = Some(anchor);
        doc.cursor = cursor;
        doc.keep_notes_whole();
    }

    /// The button up: a selection of nothing is none
    pub fn release(&mut self, doc: &mut Doc) {
        if self.held.take().is_some() && doc.anchor == Some(doc.cursor) {
            doc.anchor = None;
        }
    }
}

const PROMPT: &str = "› ";
const PROMPT_W: usize = 2;

/// A box's input: one line of text, shown after "› " with its later rows
/// under the text, and edited with the draft's keys
pub struct Field {
    pub doc: Doc,
    /// The width it was last drawn at and where its text started, for
    /// moving a row up or down and for the mouse
    width: usize,
    at: Option<(u16, u16)>,
    goal: Option<usize>,
    select: Selecting,
}

impl Field {
    /// With this text and the cursor after it; selected, typing replaces it
    pub fn new(text: &str, selected: bool) -> Self {
        let mut doc = Doc::new(text);
        doc.cursor = Pos::new(0, text.len());
        if selected {
            doc.anchor = Some(Pos::new(0, 0));
        }
        Field { doc, width: usize::MAX, at: None, goal: None, select: Selecting::default() }
    }

    pub fn text(&self) -> &str {
        &self.doc.lines[0]
    }

    /// Inserts text, its line breaks as spaces
    pub fn insert(&mut self, s: &str) {
        self.doc.insert(&s.lines().collect::<Vec<_>>().join(" "));
        self.goal = None;
    }

    /// A key; false when it doesn't edit text
    pub fn key(&mut self, k: &KeyEvent) -> bool {
        let Some(e) = Edit::of(k) else { return false };
        match e {
            Edit::Move(m @ (Motion::Up | Motion::Down), select) => {
                self.vertical(m == Motion::Down, select);
                return true;
            }
            Edit::Paste => {
                if let Some(t) = paste() {
                    self.insert(&t);
                }
            }
            e => e.apply(&mut self.doc),
        }
        self.goal = None;
        true
    }

    /// Up or down a row, keeping to the column it started from; past the
    /// first or last row, to the text's start or end
    fn vertical(&mut self, down: bool, select: bool) {
        let rows = self.rows();
        let (r, x) = self.cursor_at(&rows);
        let goal = *self.goal.get_or_insert(x);
        let col = match (down, r) {
            (false, 0) => 0,
            (false, r) => self.offset_at(&rows, r - 1, goal),
            (true, r) if r + 1 == rows.len() => self.text().len(),
            (true, r) => self.offset_at(&rows, r + 1, goal),
        };
        self.doc.move_to(Pos::new(0, col), select);
    }

    /// The prompt and the text, broken into rows
    fn rows(&self) -> Vec<Range<usize>> {
        wrap(&format!("{PROMPT}{}", self.text()), self.width, PROMPT_W)
    }

    /// The row and column where the cursor shows: at a break, the start of
    /// the row after
    fn cursor_at(&self, rows: &[Range<usize>]) -> (usize, usize) {
        let full = format!("{PROMPT}{}", self.text());
        let c = PROMPT.len() + self.doc.cursor.col;
        let r = rows.iter().rposition(|row| row.start <= c).unwrap_or(0);
        let indent = if r > 0 { PROMPT_W } else { 0 };
        (r, (indent + full[rows[r].start..c].width()).min(self.width))
    }

    /// The place in the text shown at this row and column, before its
    /// break on any row but the last
    fn offset_at(&self, rows: &[Range<usize>], r: usize, x: usize) -> usize {
        let full = format!("{PROMPT}{}", self.text());
        let r = r.min(rows.len() - 1);
        let row = rows[r].clone();
        let mut w = if r > 0 { PROMPT_W } else { 0 };
        let mut at = row.end;
        for (i, g) in full[row.clone()].grapheme_indices(true) {
            let gw = g.width();
            let last = row.start + i + g.len() == row.end;
            if w + gw > x || (last && r + 1 < rows.len()) {
                at = row.start + i;
                break;
            }
            w += gw;
        }
        at.saturating_sub(PROMPT.len())
    }

    /// Its rows at this width, the selection marked, and where the cursor
    /// shows among them: row and column
    pub fn lines(&mut self, width: usize, style: Style) -> (Vec<Line<'static>>, (usize, usize)) {
        let selected = style.bg(SELECTION);
        self.width = width;
        let text = self.text().to_string();
        let (a, b) = match self.doc.selection() {
            Some((a, b)) => (a.col, b.col),
            None => (text.len(), text.len()),
        };
        let line = Line::from(vec![
            Span::styled(PROMPT, style),
            Span::styled(text[..a].to_string(), style),
            Span::styled(text[a..b].to_string(), selected),
            Span::styled(text[b..].to_string(), style),
        ]);
        (wrap_line(&line, width), self.cursor_at(&self.rows()))
    }

    /// Notes where its text was drawn; the cursor's place on screen
    pub fn placed(&mut self, x: u16, y: u16, cursor: (usize, usize)) -> Position {
        self.at = Some((x, y));
        Position::new(x + cursor.1 as u16, y + cursor.0 as u16)
    }

    /// The left button, selecting as in the draft (`Selecting`) from a
    /// press in the input. False when it's none of its business.
    pub fn mouse(&mut self, m: &MouseEvent) -> bool {
        let Some((x, y)) = self.at else { return false };
        let rows = self.rows();
        let r = m.row.saturating_sub(y) as usize;
        let over = m.row >= y && r < rows.len() && m.column >= x && ((m.column - x) as usize) <= self.width;
        let p = Pos::new(0, self.offset_at(&rows, r, m.column.saturating_sub(x) as usize));
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) if over => {
                self.select.press(&mut self.doc, p);
                self.goal = None;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.select.held() => self.select.drag(&mut self.doc, p),
            MouseEventKind::Up(MouseButton::Left) if self.select.held() => self.select.release(&mut self.doc),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(f: &mut Field, code: KeyCode, modifiers: KeyModifiers) {
        f.key(&KeyEvent::new(code, modifiers));
    }

    fn shown(f: &mut Field, width: usize) -> (Vec<String>, (usize, usize)) {
        let (lines, at) = f.lines(width, Style::default());
        (lines.iter().map(|l| l.to_string()).collect(), at)
    }

    #[test]
    fn the_input_wraps_by_word_under_its_prompt_with_the_cursor_placed() {
        let mut f = Field::new("hello world", false);
        assert_eq!(shown(&mut f, 9), (vec!["› hello".into(), "  world".into()], (1, 7)));
        press(&mut f, KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(shown(&mut f, 9).1, (0, 2));
        let mut long = Field::new("abcdefghij", false);
        assert_eq!(shown(&mut long, 8).0, vec!["› abcdef", "  ghij"], "a word too long for a row breaks inside");
    }

    #[test]
    fn up_and_down_move_a_row_keeping_the_column() {
        let mut f = Field::new("one two three four", false);
        shown(&mut f, 12);
        assert_eq!(shown(&mut f, 12).0, vec!["› one two", "  three four"]);
        press(&mut f, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(f.doc.cursor.col, 7, "the end of the row above, before its break");
        press(&mut f, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(f.doc.cursor.col, 0, "past the first row: the start");
        press(&mut f, KeyCode::Right, KeyModifiers::NONE);
        press(&mut f, KeyCode::Down, KeyModifiers::SHIFT);
        assert_eq!(f.doc.selection(), Some((Pos::new(0, 1), Pos::new(0, 9))));
        press(&mut f, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(f.doc.cursor.col, 18, "past the last row: the end");
    }

    #[test]
    fn the_drafts_keys_select_jump_and_delete_in_the_input() {
        let mut f = Field::new("one two three", false);
        press(&mut f, KeyCode::Char('b'), KeyModifiers::ALT);
        press(&mut f, KeyCode::Left, KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(f.doc.selected_text().as_deref(), Some("two "));
        press(&mut f, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(f.text(), "one xthree");
        assert_eq!(Edit::of(&KeyEvent::new(KeyCode::Char('v'), KeyModifiers::SUPER)), Some(Edit::Paste), "Cmd+V doesn't type a v");
        press(&mut f, KeyCode::Char('z'), KeyModifiers::SUPER);
        assert_eq!(f.text(), "one two three");
        press(&mut f, KeyCode::End, KeyModifiers::NONE);
        press(&mut f, KeyCode::Backspace, KeyModifiers::SUPER);
        assert_eq!(f.text(), "");
    }

    #[test]
    fn ctrl_a_goes_to_the_line_start_on_macos_and_selects_all_elsewhere() {
        let key = |c, m| KeyEvent::new(KeyCode::Char(c), m);
        assert_eq!(Edit::on(&key('a', KeyModifiers::CONTROL), true), Some(Edit::Move(Motion::LineStart, false)));
        assert_eq!(Edit::on(&key('a', KeyModifiers::SUPER), true), Some(Edit::SelectAll));
        assert_eq!(Edit::on(&key('a', KeyModifiers::CONTROL), false), Some(Edit::SelectAll));
        assert_eq!(Edit::on(&key('h', KeyModifiers::CONTROL), false), Some(Edit::DeleteWord), "Ctrl+Backspace");
        assert_eq!(Edit::on(&key('h', KeyModifiers::CONTROL), true), None);
        for mac in [true, false] {
            assert_eq!(Edit::on(&key('c', KeyModifiers::CONTROL), mac), Some(Edit::Copy));
            assert_eq!(Edit::on(&key('e', KeyModifiers::CONTROL), mac), Some(Edit::Move(Motion::LineEnd, false)));
            assert_eq!(Edit::on(&KeyEvent::new(KeyCode::Home, KeyModifiers::NONE), mac), Some(Edit::Move(Motion::LineStart, false)));
        }
    }

    #[test]
    fn a_cut_pastes_back_with_no_system_clipboard() {
        let mut f = Field::new("one two", false);
        press(&mut f, KeyCode::Left, KeyModifiers::ALT | KeyModifiers::SHIFT);
        press(&mut f, KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert_eq!(f.text(), "one ");
        press(&mut f, KeyCode::Home, KeyModifiers::NONE);
        press(&mut f, KeyCode::Char('v'), KeyModifiers::CONTROL);
        assert_eq!(f.text(), "twoone ");
    }

    #[test]
    fn a_drag_after_a_double_or_triple_click_grows_by_words_or_the_line() {
        let mut f = Field::new("one two three four", false);
        let at = f.lines(10, Style::default()).1;
        f.placed(10, 5, at);
        let ev = |kind, column, row| MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        let (down, drag, up) = (MouseEventKind::Down(MouseButton::Left), MouseEventKind::Drag(MouseButton::Left), MouseEventKind::Up(MouseButton::Left));
        // rows "› one two " and "  three ", "  four"; "two" from column 16
        f.mouse(&ev(down, 17, 5));
        f.mouse(&ev(up, 17, 5));
        f.mouse(&ev(down, 17, 5));
        assert_eq!(f.doc.selected_text().as_deref(), Some("two"));
        f.mouse(&ev(drag, 14, 6));
        assert_eq!(f.doc.selected_text().as_deref(), Some("two three"));
        f.mouse(&ev(drag, 12, 5));
        assert_eq!(f.doc.selected_text().as_deref(), Some("one two"), "back past the word, it stays selected");
        f.mouse(&ev(up, 12, 5));
        f.mouse(&ev(down, 17, 5));
        assert_eq!(f.doc.selected_text().as_deref(), Some("one two three four"), "a third press: the line");
        f.mouse(&ev(drag, 12, 7));
        f.mouse(&ev(up, 12, 7));
        assert_eq!(f.doc.selected_text().as_deref(), Some("one two three four"));
    }

    #[test]
    fn a_click_places_the_cursor_and_a_drag_selects() {
        let mut f = Field::new("hello world", false);
        let at = f.lines(9, Style::default()).1;
        f.placed(10, 5, at);
        let ev = |kind, column, row| MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        assert!(f.mouse(&ev(MouseEventKind::Down(MouseButton::Left), 13, 5)));
        assert_eq!(f.doc.cursor.col, 1);
        assert!(f.mouse(&ev(MouseEventKind::Drag(MouseButton::Left), 13, 6)));
        assert!(f.mouse(&ev(MouseEventKind::Up(MouseButton::Left), 13, 6)));
        assert_eq!(f.doc.selected_text().as_deref(), Some("ello w"));
        assert!(!f.mouse(&ev(MouseEventKind::Down(MouseButton::Left), 2, 2)), "a press elsewhere isn't the input's");
    }
}
