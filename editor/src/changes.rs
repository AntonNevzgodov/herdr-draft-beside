// What changed in the draft since the agent last saw it, for its messages:
// a git-style unified diff with one line of context (a draft's lines are
// whole paragraphs, so git's three would mostly repeat text the agent
// knows), and the changed lines' numbers in the draft as it is now.
use diffy::{ConflictStyle, DiffOptions, Line, MergeOptions};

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
    // a deletion at the end is marked on the last line
    let last = now.lines().count().max(1);
    for m in &mut marks {
        *m = (*m).min(last);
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

/// A three-way merge of `keep` and `other`, both changed from `base`, that
/// resolves each overlap in favour of `keep` and takes every other change
/// of both; true when there was an overlap
pub fn merge(base: &str, keep: &str, other: &str) -> (String, bool) {
    // markers longer than any run of their characters in the texts can only
    // be markers
    let run = |c: char| {
        [base, keep, other]
            .iter()
            .flat_map(|t| t.split(|x| x != c).map(str::len))
            .max()
            .unwrap_or(0)
    };
    let n = (run('<').max(run('=')).max(run('>')) + 1).max(7);
    let mut opts = MergeOptions::new();
    opts.set_conflict_style(ConflictStyle::Merge).set_conflict_marker_length(n);
    let marked = match opts.merge(base, keep, other) {
        Ok(merged) => return (merged, false),
        Err(marked) => marked,
    };
    let start = format!("{} ours\n", "<".repeat(n));
    let mid = format!("{}\n", "=".repeat(n));
    let end = format!("{} theirs\n", ">".repeat(n));
    let mut out = String::new();
    let mut rest = marked.as_str();
    while let Some(i) = rest.find(&start) {
        out.push_str(&rest[..i]);
        rest = &rest[i + start.len()..];
        let (Some(j), Some(k)) = (rest.find(&mid), rest.find(&end)) else { break };
        out.push_str(&rest[..j]);
        rest = &rest[k + end.len()..];
    }
    out.push_str(rest);
    (out, true)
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
    fn a_deletion_at_the_end_is_marked_on_the_last_line() {
        assert_eq!(changes("d.md", "a\nb\nc\n", "a\n").unwrap().lines, "1");
        assert_eq!(changes("d.md", "a\nb\n", "").unwrap().lines, "1");
    }

    #[test]
    fn a_merge_keeps_both_sides_changes_and_one_side_where_they_overlap() {
        let base = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let user = "1\n2 user\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let agent = "1\n2 agent\n3\n4\n5\n6\n7\n8\n9\n10 agent\n";
        assert_eq!(merge(base, user, agent), ("1\n2 user\n3\n4\n5\n6\n7\n8\n9\n10 agent\n".to_string(), true));
        assert_eq!(merge(base, agent, user).0, agent, "the other way round, the agent's kept");
        assert_eq!(merge("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n"), ("A\nb\nC\n".to_string(), false));
    }

    #[test]
    fn a_merge_overlap_at_an_unfinished_last_line_or_among_marker_lines_resolves_cleanly() {
        assert_eq!(merge("a\nb", "a\nb user", "a\nb agent").0, "a\nb user");
        let base = "<<<<<<< ours\n=======\nx\n>>>>>>> theirs\ny\n";
        let keep = "<<<<<<< ours\n=======\nx keep\n>>>>>>> theirs\ny\n";
        let other = "<<<<<<< ours\n=======\nx other\n>>>>>>> theirs\ny other\n";
        assert_eq!(merge(base, keep, other).0, "<<<<<<< ours\n=======\nx keep\n>>>>>>> theirs\ny other\n");
    }

    #[test]
    fn nothing_changed_is_no_diff() {
        assert!(changes("d.md", "same\n", "same\n").is_none());
    }
}
