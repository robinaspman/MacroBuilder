//! The draft's diff against the file: lines by longest common subsequence, then words inside each changed
//! pair (the same split as FRust's MM Diff). Bounded, so a huge paste never stalls the page.

use crate::escape;

const MAX_CELLS: usize = 4_000_000;
const MAX_WORD_CELLS: usize = 40_000;
const CONTEXT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Same(String),
    Removed(String),
    Added(String),
    /// A removed line and the added line that replaces it.
    Changed(String, String),
}

pub fn changed(lines: &[Line]) -> bool {
    lines.iter().any(|line| !matches!(line, Line::Same(_)))
}

fn lcs_pairs<'a>(a: &[&'a str], b: &[&'a str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len(), b.len());
    if n.saturating_mul(m) > MAX_CELLS {
        return None;
    }
    let mut table = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * (m + 1) + j] = if a[i] == b[j] {
                table[(i + 1) * (m + 1) + j + 1] + 1
            } else {
                table[(i + 1) * (m + 1) + j].max(table[i * (m + 1) + j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * (m + 1) + j] >= table[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(pairs)
}

pub fn lines(original: &str, draft: &str) -> Vec<Line> {
    let a: Vec<&str> = original.lines().collect();
    let b: Vec<&str> = draft.lines().collect();
    // Common head and tail first: a typical edit leaves most of the file alone.
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<Line> = a[..head].iter().map(|line| Line::Same((*line).into())).collect();
    let pairs = lcs_pairs(mid_a, mid_b).unwrap_or_default();
    let (mut i, mut j) = (0, 0);
    let flush = |out: &mut Vec<Line>, removed: &[&str], added: &[&str]| {
        let paired = removed.len().min(added.len());
        for k in 0..paired {
            out.push(Line::Changed(removed[k].into(), added[k].into()));
        }
        out.extend(removed[paired..].iter().map(|line| Line::Removed((*line).into())));
        out.extend(added[paired..].iter().map(|line| Line::Added((*line).into())));
    };
    for (pi, pj) in pairs {
        flush(&mut out, &mid_a[i..pi], &mid_b[j..pj]);
        out.push(Line::Same(mid_a[pi].into()));
        (i, j) = (pi + 1, pj + 1);
    }
    flush(&mut out, &mid_a[i..], &mid_b[j..]);
    out.extend(a[a.len() - tail..].iter().map(|line| Line::Same((*line).into())));
    out
}

fn tokens(line: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut previous: Option<u8> = None;
    for (index, c) in line.char_indices() {
        let kind = if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() { 1 } else { 2 };
        if index > start && (previous != Some(kind) || kind == 2) {
            result.push(&line[start..index]);
            start = index;
        }
        previous = Some(kind);
    }
    if start < line.len() {
        result.push(&line[start..]);
    }
    result
}

/// The two sides of a changed line with the changed words marked.
fn words(old: &str, new: &str) -> (String, String) {
    let (a, b) = (tokens(old), tokens(new));
    if a.len().saturating_mul(b.len()) > MAX_WORD_CELLS {
        return (escape(old), escape(new));
    }
    let pairs = lcs_pairs(&a, &b).unwrap_or_default();
    let mark = |side: &[&str], kept: &mut dyn Iterator<Item = usize>| {
        let mut keep = kept.peekable();
        let mut html = String::new();
        for (index, token) in side.iter().enumerate() {
            if keep.peek() == Some(&index) {
                keep.next();
                html.push_str(&escape(token));
            } else {
                html.push_str(&format!("<mark>{}</mark>", escape(token)));
            }
        }
        html
    };
    (
        mark(&a, &mut pairs.iter().map(|pair| pair.0)),
        mark(&b, &mut pairs.iter().map(|pair| pair.1)),
    )
}

/// Changed lines with three lines of context around them, numbered as in the file and the draft.
pub fn html(lines: &[Line]) -> String {
    if !changed(lines) {
        return r#"<p class="empty">No change yet: edit the draft above.</p>"#.into();
    }
    let near: Vec<bool> = (0..lines.len())
        .map(|index| {
            let from = index.saturating_sub(CONTEXT);
            let to = (index + CONTEXT + 1).min(lines.len());
            lines[from..to].iter().any(|line| !matches!(line, Line::Same(_)))
        })
        .collect();
    let (mut old_no, mut new_no) = (0usize, 0usize);
    let mut html = String::from(r#"<pre class="diff">"#);
    let mut gap = false;
    for (index, line) in lines.iter().enumerate() {
        let row = |class: &str, old: Option<usize>, new: Option<usize>, sign: char, body: &str| {
            let n = |v: Option<usize>| v.map(|v| v.to_string()).unwrap_or_default();
            format!(r#"<span class="{class}"><i>{:>5}</i><i>{:>5}</i> {sign} {body}</span>"#, n(old), n(new)) + "\n"
        };
        match line {
            Line::Same(text) => {
                old_no += 1;
                new_no += 1;
                if near[index] {
                    gap = false;
                    html.push_str(&row("ctx", Some(old_no), Some(new_no), ' ', &escape(text)));
                } else if !gap {
                    gap = true;
                    html.push_str("<span class=\"hunk\">…</span>\n");
                }
            }
            Line::Removed(text) => {
                old_no += 1;
                html.push_str(&row("del", Some(old_no), None, '-', &escape(text)));
            }
            Line::Added(text) => {
                new_no += 1;
                html.push_str(&row("add", None, Some(new_no), '+', &escape(text)));
            }
            Line::Changed(old, new) => {
                old_no += 1;
                new_no += 1;
                let (old_html, new_html) = words(old, new);
                html.push_str(&row("del", Some(old_no), None, '-', &old_html));
                html.push_str(&row("add", None, Some(new_no), '+', &new_html));
            }
        }
    }
    html.push_str("</pre>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_changed_line_is_paired_and_its_word_marked() {
        let lines = lines("a\nlet x = 1;\nb\n", "a\nlet x = 2;\nb\n");
        assert_eq!(lines[1], Line::Changed("let x = 1;".into(), "let x = 2;".into()));
        let html = html(&lines);
        assert!(html.contains("<mark>1</mark>") && html.contains("<mark>2</mark>"));
        assert!(!html.contains("<mark>let</mark>"));
    }

    #[test]
    fn added_and_removed_lines_and_far_context_folds() {
        let original: String = (0..40).map(|n| format!("line {n}\n")).collect();
        let draft = original.replace("line 20\n", "line 20\nnew line\n").replace("line 5\n", "");
        let lines = lines(&original, &draft);
        assert!(lines.contains(&Line::Added("new line".into())));
        assert!(lines.contains(&Line::Removed("line 5".into())));
        let html = html(&lines);
        assert!(html.contains('…') && !html.contains("line 13<"));
    }

    #[test]
    fn a_new_file_is_all_added() {
        let lines = lines("", "fn main() {}\n");
        assert_eq!(lines, vec![Line::Added("fn main() {}".into())]);
    }
}
