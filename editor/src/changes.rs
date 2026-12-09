// What changed in the draft since the agent last saw it, for its messages:
// a git-style unified diff with one line of context (a draft's lines are
// whole paragraphs, so git's three would mostly repeat text the agent
// knows), and the changed lines' numbers in the draft as it is now.
use diffy::{DiffOptions, Line};

pub struct Changes {
    pub diff: String,
    /// The changed lines, as "12-15, 40"
    pub lines: String,
}

pub fn changes(file: &str, seen: &str, now: &str) -> Option<Changes> {
    if seen == now {
        return None;
    }
    let mut opts = DiffOptions::new();
    opts.set_context_len(1);
    opts.set_original_filename(format!("a/{file}"));
    opts.set_modified_filename(format!("b/{file}"));
    let patch = opts.create_patch(seen, now);
    let mut marks = Vec::new();
    for h in patch.hunks() {
        let mut n = h.new_range().start().max(1);
        for l in h.lines() {
            match l {
                Line::Context(_) => n += 1,
                Line::Insert(_) => {
                    marks.push(n);
                    n += 1;
                }
                Line::Delete(_) => marks.push(n),
            }
        }
    }
    marks.sort_unstable();
    marks.dedup();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for m in marks {
        match ranges.last_mut() {
            Some((_, end)) if m == *end + 1 => *end = m,
            _ => ranges.push((m, m)),
        }
    }
    let lines = ranges
        .iter()
        .map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") })
        .collect::<Vec<_>>()
        .join(", ");
    Some(Changes { diff: format!("diff --git a/{file} b/{file}\n{patch}"), lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_a_git_diff_with_one_line_of_context() {
        let seen = "a\nb\nc\nd\ne\nf\ng\n";
        let now = "a\nb\nC\nd\ne\nf\ng\nh\n";
        let c = changes("d.md", seen, now).unwrap();
        assert_eq!(c.lines, "3, 8");
        assert!(c.diff.starts_with("diff --git a/d.md b/d.md\n--- a/d.md\n+++ b/d.md\n"));
        assert!(c.diff.contains("@@ -2,3 +2,3 @@\n b\n-c\n+C\n d\n"), "{}", c.diff);
        assert!(!c.diff.contains("\n e\n"), "one line of context, not three");
    }

    #[test]
    fn deleted_lines_are_marked_where_they_were() {
        let c = changes("d.md", "a\nb\nc\nd\n", "a\nd\n").unwrap();
        assert_eq!(c.lines, "2");
    }

    #[test]
    fn nothing_changed_is_no_diff() {
        assert!(changes("d.md", "same\n", "same\n").is_none());
    }
}
