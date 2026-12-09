// Fenced code blocks coloured by their language, with bat's grammars and
// themes (two-face over syntect). Each block's colours are kept until its
// text or language changes, so typing re-colours only the block it's in.
use crate::md::{Analysis, Kind};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::Theme;
use syntect::parsing::SyntaxSet;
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

#[derive(Default)]
pub struct Highlighter {
    cache: HashMap<(String, String), Rc<Vec<Colors>>>,
}

impl Highlighter {
    /// Sets the colours of every code line of a fenced block with a known
    /// language
    pub fn apply(&mut self, an: &mut Analysis, lines: &[String]) {
        if self.cache.len() > 64 {
            self.cache.clear();
        }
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
            if !lang.is_empty() && end > start {
                let key = (lang.clone(), lines[start..end].join("\n"));
                let colors = self
                    .cache
                    .entry(key)
                    .or_insert_with(|| Rc::new(highlight(&lang, &lines[start..end])))
                    .clone();
                for (k, c) in colors.iter().enumerate() {
                    an.lines[start + k].code_colors = c.clone();
                }
            }
            i = end.max(i + 1);
        }
    }
}

fn highlight(lang: &str, lines: &[String]) -> Vec<Colors> {
    let a = assets();
    let Some(syntax) = a.syntaxes.find_syntax_by_token(lang) else {
        return Vec::new();
    };
    let mut h = HighlightLines::new(syntax, &a.theme);
    lines
        .iter()
        .map(|l| {
            let line = format!("{l}\n");
            let Ok(regions) = h.highlight_line(&line, &a.syntaxes) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            let mut at = 0;
            for (style, s) in regions {
                let end = (at + s.len()).min(l.len());
                if at < end {
                    let c = style.foreground;
                    out.push((at..end, (c.r, c.g, c.b)));
                }
                at += s.len();
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::analyze;

    #[test]
    fn a_fenced_block_is_coloured_by_its_language() {
        let lines: Vec<String> = ["```rust", "fn main() {}", "```", "", "```nolang", "x", "```"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut an = analyze(&lines);
        Highlighter::default().apply(&mut an, &lines);
        let colors = &an.lines[1].code_colors;
        assert!(colors.len() > 1, "fn, the name and the braces in their own colours");
        let distinct: std::collections::HashSet<_> = colors.iter().map(|c| c.1).collect();
        assert!(distinct.len() > 1);
        assert!(an.lines[5].code_colors.is_empty(), "an unknown language stays plain");
    }
}
