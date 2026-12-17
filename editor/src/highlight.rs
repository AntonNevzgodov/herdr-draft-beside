// Fenced code blocks coloured by their language, with bat's grammars and
// themes (two-face over syntect). Each block keeps its lines' colours and
// the parser's state after each line, so an edit re-colours only from the
// line it changed, and only as far as the state after a line differs.
use crate::md::{Analysis, Kind};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;
use syntect::highlighting::{HighlightIterator, HighlightState, Highlighter as Painter, Theme};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use two_face::theme::EmbeddedThemeName;

pub type Colors = Vec<(Range<usize>, (u8, u8, u8))>;

struct Assets {
    syntaxes: SyntaxSet,
    theme: Theme,
}

fn assets() -> &'static Assets {
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    ASSETS.get_or_init(|| Assets {
        syntaxes: two_face::syntax::extra_newlines(),
        theme: two_face::theme::extra().get(EmbeddedThemeName::OneHalfDark).clone(),
    })
}

/// The parser's and the highlighter's state after a line
type State = (ParseState, HighlightState);

/// A block as last coloured: its lines, their colours, and the state after
/// each line
struct Block {
    lang: String,
    lines: Vec<String>,
    colors: Vec<Colors>,
    states: Vec<State>,
}

#[derive(Default)]
pub struct Highlighter {
    /// The blocks coloured on the last pass, by their first code line
    blocks: HashMap<usize, Block>,
}

impl Highlighter {
    /// Sets the colours of every code line of a fenced block with a known
    /// language
    pub fn apply(&mut self, an: &mut Analysis, lines: &[String]) {
        let mut old = std::mem::take(&mut self.blocks);
        let mut i = 0;
        while i < lines.len() {
            let Kind::Fence(lang) = &an.lines[i].kind else {
                i += 1;
                continue;
            };
            let lang = lang.clone();
            let start = i + 1;
            let mut end = start;
            while end < lines.len() && an.lines[end].kind == Kind::Code {
                end += 1;
            }
            if !lang.is_empty()
                && end > start
                && let Some(syntax) = assets().syntaxes.find_syntax_by_token(&lang)
            {
                let text = &lines[start..end];
                // the block where it was, else one that moved with its text
                // as it was
                let prev = match old.get(&start) {
                    Some(b) if b.lang == lang => old.remove(&start),
                    _ => old.iter().find(|(_, b)| b.lang == lang && b.lines == text).map(|(k, _)| *k).and_then(|k| old.remove(&k)),
                };
                let block = colour(syntax, lang, text, prev);
                for (k, c) in block.colors.iter().enumerate() {
                    an.lines[start + k].code_colors = c.clone();
                }
                self.blocks.insert(start, block);
            }
            i = end.max(i + 1);
        }
    }
}

/// A block's colours, from the first line that differs from how it was
/// last coloured, until the state after a line matches that line's then
fn colour(syntax: &SyntaxReference, lang: String, lines: &[String], prev: Option<Block>) -> Block {
    let a = assets();
    let painter = Painter::new(&a.theme);
    let fresh = || (ParseState::new(syntax), HighlightState::new(&painter, ScopeStack::new()));
    let Some(prev) = prev else {
        let mut state = fresh();
        let (mut colors, mut states) = (Vec::with_capacity(lines.len()), Vec::with_capacity(lines.len()));
        for l in lines {
            colors.push(colour_line(l, &mut state, &painter, &a.syntaxes));
            states.push(state.clone());
        }
        return Block { lang, lines: lines.to_vec(), colors, states };
    };
    let (n, m) = (lines.len(), prev.lines.len());
    let same = lines.iter().zip(&prev.lines).take_while(|(x, y)| x == y).count();
    let tail = lines[same..].iter().rev().zip(prev.lines[same..].iter().rev()).take_while(|(x, y)| x == y).count();
    if same == n && n == m {
        return prev;
    }
    let mut colors: Vec<Colors> = prev.colors[..same].to_vec();
    let mut states: Vec<State> = prev.states[..same].to_vec();
    let mut state = states.last().cloned().unwrap_or_else(fresh);
    let mut k = same;
    while k < n {
        colors.push(colour_line(&lines[k], &mut state, &painter, &a.syntaxes));
        states.push(state.clone());
        // in the unchanged lines at the end, the same state after a line
        // colours the rest as before
        if k >= n - tail {
            let j = k + m - n;
            if prev.states[j] == state {
                colors.extend_from_slice(&prev.colors[j + 1..]);
                states.extend_from_slice(&prev.states[j + 1..]);
                break;
            }
        }
        k += 1;
    }
    Block { lang, lines: lines.to_vec(), colors, states }
}

/// One line's colours, the state carried on past it
fn colour_line(l: &str, (parse, hl): &mut State, painter: &Painter, syntaxes: &SyntaxSet) -> Colors {
    let line = format!("{l}\n");
    let Ok(ops) = parse.parse_line(&line, syntaxes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = 0;
    for (style, s) in HighlightIterator::new(hl, &ops, &line, painter) {
        let end = (at + s.len()).min(l.len());
        if at < end {
            let c = style.foreground;
            out.push((at..end, (c.r, c.g, c.b)));
        }
        at += s.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::analyze;

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_fenced_block_is_coloured_by_its_language() {
        let lines = owned(&["```rust", "fn main() {}", "```", "", "```nolang", "x", "```"]);
        let mut an = analyze(&lines);
        Highlighter::default().apply(&mut an, &lines);
        let colors = &an.lines[1].code_colors;
        assert!(colors.len() > 1, "fn, the name and the braces in their own colours");
        let distinct: std::collections::HashSet<_> = colors.iter().map(|c| c.1).collect();
        assert!(distinct.len() > 1);
        assert!(an.lines[5].code_colors.is_empty(), "an unknown language stays plain");
    }

    #[test]
    fn colours_after_edits_match_colouring_the_block_afresh() {
        let mut lines = owned(&["intro", "```rust", "fn a() -> u32 {", "    let s = \"x\";", "    1 // one", "}", "", "fn b() {}", "```", "", "```py", "x = 1", "```"]);
        let mut h = Highlighter::default();
        let edits: Vec<Box<dyn Fn(&mut Vec<String>)>> = vec![
            // a quote opening a string the rest of the block is then in
            Box::new(|l| l[3].insert(8, '"')),
            Box::new(|l| {
                l[3].remove(8);
            }),
            Box::new(|l| l[2].insert_str(0, "/* ")),
            Box::new(|l| l[7].push_str(" */")),
            Box::new(|l| l.insert(4, "    let t = 'c';".into())),
            Box::new(|l| {
                l.remove(5);
            }),
            Box::new(|l| l[2].replace_range(0..3, "")),
            // a line above every block: both move
            Box::new(|l| l.insert(0, "more".into())),
            Box::new(|l| l[12].push_str(" + 2")),
            Box::new(|l| l[9] = "fn c() { \"open".into()),
            Box::new(|l| {
                l.remove(3);
            }),
        ];
        for (n, edit) in edits.iter().enumerate() {
            let mut an = analyze(&lines);
            h.apply(&mut an, &lines);
            edit(&mut lines);
            let mut an = analyze(&lines);
            h.apply(&mut an, &lines);
            let mut fresh = analyze(&lines);
            Highlighter::default().apply(&mut fresh, &lines);
            for (i, (x, y)) in an.lines.iter().zip(&fresh.lines).enumerate() {
                assert_eq!(x.code_colors, y.code_colors, "edit {n}, line {i}: {:?}", lines[i]);
            }
        }
    }

    #[test]
    fn only_the_blocks_still_there_are_kept() {
        let mut lines = owned(&["```rust", "fn a() {}", "```", "```rust", "fn b() {}", "```"]);
        let mut h = Highlighter::default();
        h.apply(&mut analyze(&lines), &lines);
        assert_eq!(h.blocks.len(), 2);
        lines.truncate(3);
        h.apply(&mut analyze(&lines), &lines);
        assert_eq!(h.blocks.keys().copied().collect::<Vec<_>>(), vec![1]);
    }
}
