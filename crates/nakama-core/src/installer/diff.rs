//! Line diffs for the review screen (PRD 05 FR-13, FR-14): added and removed lines with old and
//! new line numbers, and runs of unchanged lines folded.
//!
//! The diff is computed from the exact text a plan will write, so the preview is the change
//! (AC-2): [`FileDiff::old_text`] and [`FileDiff::new_text`] give back the file before and after,
//! byte for byte. Each line keeps its line ending (`\n`, `\r\n`, or none on a last line without
//! one); the screen trims it for display.

use serde::Serialize;

/// Whether a line is unchanged, added or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Unchanged,
    Added,
    Removed,
}

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: LineKind,
    /// 1-based line number in the file before; `None` for an added line.
    pub old_line: Option<usize>,
    /// 1-based line number in the file after; `None` for a removed line.
    pub new_line: Option<usize>,
    /// The line, with its line ending.
    pub text: String,
}

/// A row of a folded diff: a line, or a run of unchanged lines shown as "9 unchanged lines".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum DiffRow {
    Line(DiffLine),
    Folded {
        /// How many unchanged lines are folded.
        count: usize,
        /// The first folded line's number before and after.
        old_line: usize,
        new_line: usize,
    },
}

/// The diff of one file: every line, unchanged ones included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub added: usize,
    pub removed: usize,
    pub lines: Vec<DiffLine>,
}

impl FileDiff {
    /// The diff from `old` to `new` (either may be empty, for a new or removed file).
    #[must_use]
    pub fn new(old: &str, new: &str) -> Self {
        let a: Vec<&str> = old.split_inclusive('\n').collect();
        let b: Vec<&str> = new.split_inclusive('\n').collect();
        let mut lines = Vec::with_capacity(a.len().max(b.len()));
        let (mut i, mut j) = (0, 0);
        for op in ops(&a, &b) {
            let (kind, old_line, new_line, text) = match op {
                Op::Same => (LineKind::Unchanged, Some(i + 1), Some(j + 1), a[i]),
                Op::Remove => (LineKind::Removed, Some(i + 1), None, a[i]),
                Op::Add => (LineKind::Added, None, Some(j + 1), b[j]),
            };
            i += usize::from(op != Op::Add);
            j += usize::from(op != Op::Remove);
            lines.push(DiffLine {
                kind,
                old_line,
                new_line,
                text: text.to_owned(),
            });
        }
        let count = |kind| lines.iter().filter(|l| l.kind == kind).count();
        Self {
            added: count(LineKind::Added),
            removed: count(LineKind::Removed),
            lines,
        }
    }

    /// The file before, rebuilt from the diff.
    #[must_use]
    pub fn old_text(&self) -> String {
        self.text_without(LineKind::Added)
    }

    /// The file after, rebuilt from the diff.
    #[must_use]
    pub fn new_text(&self) -> String {
        self.text_without(LineKind::Removed)
    }

    fn text_without(&self, skip: LineKind) -> String {
        self.lines
            .iter()
            .filter(|l| l.kind != skip)
            .map(|l| l.text.as_str())
            .collect()
    }

    /// The diff with unchanged lines more than `context` lines away from a change folded.
    #[must_use]
    pub fn folded(&self, context: usize) -> Vec<DiffRow> {
        let changed: Vec<usize> = (0..self.lines.len())
            .filter(|&i| self.lines[i].kind != LineKind::Unchanged)
            .collect();
        let near = |i: usize| {
            let k = changed.partition_point(|&c| c < i);
            let after = changed.get(k).is_some_and(|&c| c - i <= context);
            let before = k > 0 && i - changed[k - 1] <= context;
            after || before
        };
        let mut rows = Vec::new();
        let mut i = 0;
        while i < self.lines.len() {
            if near(i) || self.lines[i].kind != LineKind::Unchanged {
                rows.push(DiffRow::Line(self.lines[i].clone()));
                i += 1;
                continue;
            }
            let start = i;
            while i < self.lines.len() && !near(i) {
                i += 1;
            }
            rows.push(DiffRow::Folded {
                count: i - start,
                old_line: self.lines[start].old_line.unwrap_or_default(),
                new_line: self.lines[start].new_line.unwrap_or_default(),
            });
        }
        rows
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Same,
    Remove,
    Add,
}

/// A shortest edit script from `a` to `b`: the common prefix and suffix, and Myers' O(ND)
/// algorithm on what is left between them (removals before additions at each change).
fn ops(a: &[&str], b: &[&str]) -> Vec<Op> {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut ops = vec![Op::Same; prefix];
    ops.extend(myers(
        &a[prefix..a.len() - suffix],
        &b[prefix..b.len() - suffix],
    ));
    ops.extend(std::iter::repeat_n(Op::Same, suffix));
    ops
}

/// Myers' diff. `v[k]` is the furthest `x` reached on diagonal `k = x - y`, offset by `max`; one
/// copy of `v` is kept per edit distance `d` to walk the path back.
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "Myers' names; indices are bounded by the line counts, far below isize::MAX"
)]
fn myers(a: &[&str], b: &[&str]) -> Vec<Op> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = n + m;
    let at = |k: isize| (k + max) as usize;
    let mut v = vec![0isize; 2 * (max as usize) + 2];
    let mut trace = Vec::new();
    'search: for d in 0..=max {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                break 'search;
            }
        }
    }
    let mut ops = Vec::new();
    let (mut x, mut y) = (n, m);
    for (d, v) in trace.iter().enumerate().rev() {
        let d = d as isize;
        let k = x - y;
        let prev_k = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = if d == 0 { 0 } else { v[at(prev_k)] };
        let prev_y = prev_x - prev_k;
        while x > prev_x.max(0) && y > prev_y.max(0) {
            ops.push(Op::Same);
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            ops.push(if x == prev_x { Op::Add } else { Op::Remove });
            (x, y) = (prev_x, prev_y);
        }
    }
    ops.reverse();
    ops
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;

    /// `count` lines `<prefix><i>`.
    fn lines(count: usize, prefix: &str) -> String {
        (0..count).fold(String::new(), |mut text, i| {
            let _ = writeln!(text, "{prefix}{i}");
            text
        })
    }

    fn check(old: &str, new: &str) -> FileDiff {
        let diff = FileDiff::new(old, new);
        assert_eq!(diff.old_text(), old);
        assert_eq!(diff.new_text(), new);
        diff
    }

    #[test]
    fn rebuilds_both_sides_exactly() {
        let cases = [
            ("", ""),
            ("", "a\n"),
            ("a\n", ""),
            ("a\nb\nc", "a\nb\nc\n"),
            ("a\nb\nc\n", "a\nx\nc\n"),
            ("{}", "{\n  \"hooks\": {}\n}"),
            ("a\r\nb\r\n", "a\r\nz\r\nb\r\n"),
            ("1\n2\n3\n4\n5\n6\n", "0\n1\n3\n4\n4.5\n6\n7\n"),
        ];
        for (old, new) in cases {
            check(old, new);
        }
    }

    #[test]
    fn counts_and_numbers_lines() {
        let diff = check("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!((diff.added, diff.removed), (2, 1));
        let removed = diff.lines.iter().find(|l| l.kind == LineKind::Removed);
        assert_eq!(
            removed.map(|l| (l.old_line, l.new_line)),
            Some((Some(2), None))
        );
        let last = diff.lines.last().unwrap();
        assert_eq!(
            (last.kind, last.new_line, last.text.as_str()),
            (LineKind::Added, Some(4), "d\n")
        );
    }

    #[test]
    fn an_insertion_in_the_middle_is_only_added_lines() {
        let old = lines(40, "line ");
        let mut new = old.clone();
        new.insert_str(old.find("line 10").unwrap(), "new a\nnew b\n");
        new.insert_str(new.find("line 30").unwrap(), "new c\n");
        let diff = check(&old, &new);
        assert_eq!((diff.added, diff.removed), (3, 0));
    }

    #[test]
    fn folds_unchanged_runs_beyond_the_context() {
        let old = lines(20, "");
        let new = old.replace("10\n", "ten\n");
        let rows = check(&old, &new).folded(3);
        let folded: Vec<usize> = rows
            .iter()
            .filter_map(|r| match r {
                DiffRow::Folded { count, .. } => Some(*count),
                DiffRow::Line(_) => None,
            })
            .collect();
        // Lines 0..=6 and 14..=19 fold; 7..=9, the change and 11..=13 show.
        assert_eq!(folded, [7, 6]);
        assert_eq!(rows.len(), 2 + 3 + 2 + 3);
    }
}
