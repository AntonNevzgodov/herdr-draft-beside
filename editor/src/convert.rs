// A Slack draft's mrkdwn as standard Markdown (`draft-editor body
// --markdown`), for tools that read Markdown, such as Slack's own draft
// API: `*bold*` becomes `**bold**`, `~strike~` `~~strike~~`, and a `*` that
// isn't bold is escaped. `_italic_`, code, quotes and lists read the same in
// both. Code spans, code blocks and URLs are left exactly as they are.
//
// The text is read as the editor reads mrkdwn (md.rs): CommonMark with
// strikethrough, where a single-`*` emphasis is Slack's bold.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Bare URLs and Slack's `<…>` links and mentions (`<https://x|label>`,
/// `<@U123>`, `<#C123>`, `<!here>`): their byte ranges
fn protected(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let rest = &text[i..];
        let slack_link = b[i] == b'<' && ["<http://", "<https://", "<mailto:", "<@", "<#", "<!"].iter().any(|p| rest.starts_with(p));
        if slack_link && let Some(end) = rest.find(['>', '\n']).filter(|e| b[i + e] == b'>') {
            out.push(i..i + end + 1);
            i += end + 1;
            continue;
        }
        let word_start = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if word_start && (rest.starts_with("https://") || rest.starts_with("http://")) {
            let mut end = i + rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>').unwrap_or(rest.len());
            while end > i && matches!(b[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'"' | b')') {
                end -= 1;
            }
            out.push(i..end);
            i = end.max(i + 1);
            continue;
        }
        i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    out
}

/// Whether the byte at `at` is escaped by the backslashes before it
fn escaped(b: &[u8], at: usize) -> bool {
    b[..at].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1
}

/// The text with Slack's mrkdwn written as standard Markdown
pub fn mrkdwn_to_markdown(text: &str) -> String {
    let b = text.as_bytes();
    let urls = protected(text);
    let free = |at: usize| !urls.iter().any(|r| r.contains(&at));
    let mut edits: Vec<(Range<usize>, &str)> = Vec::new();
    let mut code_block = 0usize;
    for (ev, r) in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        match ev {
            Event::Start(Tag::CodeBlock(_)) => code_block += 1,
            Event::End(TagEnd::CodeBlock) => code_block = code_block.saturating_sub(1),
            Event::Start(Tag::Emphasis) if text[r.clone()].starts_with('*') => {
                let (open, close) = (r.start, r.end - 1);
                // Slack bolds only between word boundaries: in 2*3*4 the
                // stars are just stars
                let before = text[..open].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
                let after = text[r.end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                let bold = before && after && free(open) && free(close);
                for at in [open, close] {
                    if bold {
                        edits.push((at..at + 1, "**"));
                    } else if free(at) {
                        edits.push((at..at + 1, "\\*"));
                    }
                }
            }
            Event::Start(Tag::Strikethrough) if !text[r.clone()].starts_with("~~") => {
                let (open, close) = (r.start, r.end - 1);
                if free(open) && free(close) {
                    edits.push((open..open + 1, "~~"));
                    edits.push((close..close + 1, "~~"));
                }
            }
            Event::Text(_) if code_block == 0 => {
                for at in r.clone() {
                    if b[at] == b'*' && !escaped(b, at) && free(at) {
                        edits.push((at..at + 1, "\\*"));
                    }
                }
            }
            _ => {}
        }
    }
    edits.sort_by_key(|(r, _)| r.start);
    edits.dedup_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(text.len() + edits.len() * 2);
    let mut at = 0;
    for (r, with) in edits {
        out.push_str(&text[at..r.start]);
        out.push_str(with);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::mrkdwn_to_markdown as md;

    #[test]
    fn bold_and_strike_get_their_markdown_markers() {
        assert_eq!(md("*bold* and ~gone~"), "**bold** and ~~gone~~");
        assert_eq!(md("a *bold phrase* here."), "a **bold phrase** here.");
        assert_eq!(md("_it_ with *b* inside _a *b* c_"), "_it_ with **b** inside _a **b** c_");
        assert_eq!(md("already ~~struck~~ and **strong**"), "already ~~struck~~ and **strong**");
        assert_eq!(md("*bold*\n*more bold*"), "**bold**\n**more bold**");
    }

    #[test]
    fn a_star_that_isnt_bold_is_escaped() {
        assert_eq!(md("2*3 is 6"), "2\\*3 is 6");
        assert_eq!(md("2*3*4"), "2\\*3\\*4", "Slack bolds only between word boundaries");
        assert_eq!(md("a * b"), "a \\* b");
        assert_eq!(md("footnote*"), "footnote\\*");
        assert_eq!(md("already \\* escaped"), "already \\* escaped");
        assert_eq!(md("**"), "\\*\\*");
    }

    #[test]
    fn italic_quotes_lists_and_tildes_stay() {
        let text = "> _quoted_ line\n- one\n- two\n  - nested\n* star item\n1. first\nabout ~3 and ~4 hours";
        assert_eq!(md(text), text);
    }

    #[test]
    fn code_is_left_as_it_is() {
        assert_eq!(md("run `a*b*c` and `*x*`"), "run `a*b*c` and `*x*`");
        let block = "```\nlet x = *p * 2; // ~a~\n*bold*\n```\nthen *bold*";
        assert_eq!(md(block), "```\nlet x = *p * 2; // ~a~\n*bold*\n```\nthen **bold**");
        assert_eq!(md("    indented *code*\n\nthen *b*"), "    indented *code*\n\nthen **b**");
    }

    #[test]
    fn urls_and_slack_links_are_left_as_they_are() {
        assert_eq!(md("see https://x.io/a*b*c and *b*"), "see https://x.io/a*b*c and **b**");
        assert_eq!(md("<https://x.io/*a*|the *docs*> *b*"), "<https://x.io/*a*|the *docs*> **b**");
        assert_eq!(md("hi <@U123> in <#C9|general> ~x~"), "hi <@U123> in <#C9|general> ~~x~~");
        assert_eq!(md("https://x.io/~a~ is it"), "https://x.io/~a~ is it");
    }

    #[test]
    fn text_without_mrkdwn_markers_is_unchanged() {
        let text = "Hi all,\n\nThe release is out: https://x.io/r.\n\nThanks!\n";
        assert_eq!(md(text), text);
        assert_eq!(md(""), "");
    }
}
