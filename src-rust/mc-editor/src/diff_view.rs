//! mc-editor::diff — Multi-file diff viewer

use std::collections::HashMap;

const MAX_DIFF_CONTENT_CHARS: usize = 262_144;
const MAX_DIFF_LINES: usize = 20_000;
const MAX_DIFF_LINE_CHARS: usize = 8_192;
const MAX_DIFF_HUNKS: usize = 4_096;
const MAX_DIFF_LINES_PER_HUNK: usize = 4_096;

fn bounded_diff_text(input: &str) -> String {
    input
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .take(MAX_DIFF_CONTENT_CHARS)
        .collect()
}

fn bounded_diff_line(input: &str) -> String {
    input.chars().take(MAX_DIFF_LINE_CHARS).collect()
}

fn get_bounded_content(map: &HashMap<String, String>, path: &str) -> String {
    match map.get(path) {
        Some(content) => bounded_diff_text(content),
        None => String::new(),
    }
}

/// A diff Hunks between two files.
#[derive(Debug, Clone)]
pub struct DiffFile {
    pub path: String,
    pub hunks: Vec<DiffHunk>,
}

/// A single hunk in a diff.
#[derive(Debug, Clone)]
pub struct DiffHunk {
    pub old_start: usize,
    pub old_lines: usize,
    pub new_start: usize,
    pub new_lines: usize,
    pub lines: Vec<DiffLine>,
}

/// A single line in a diff hunk.
#[derive(Debug, Clone)]
pub struct DiffLine {
    pub content: String,
    pub kind: DiffLineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

impl DiffLine {
    pub fn context(content: &str) -> Self {
        Self {
            content: bounded_diff_line(content),
            kind: DiffLineKind::Context,
        }
    }

    pub fn added(content: &str) -> Self {
        Self {
            content: format!("+ {}", bounded_diff_line(content)),
            kind: DiffLineKind::Added,
        }
    }

    pub fn removed(content: &str) -> Self {
        Self {
            content: format!("- {}", bounded_diff_line(content)),
            kind: DiffLineKind::Removed,
        }
    }
}

/// Diff view state for multiple files.
pub struct DiffView {
    files: Vec<DiffFile>,
    active_file: usize,
    active_hunk: usize,
    old_content: HashMap<String, String>,
    new_content: HashMap<String, String>,
}

impl DiffView {
    pub fn new() -> Self {
        Self {
            files: Vec::new(),
            active_file: 0,
            active_hunk: 0,
            old_content: HashMap::new(),
            new_content: HashMap::new(),
        }
    }

    pub fn add_file(&mut self, path: &str) {
        self.files.push(DiffFile {
            path: path.to_string(),
            hunks: Vec::new(),
        });
    }

    pub fn set_old(&mut self, path: &str, content: &str) {
        self.old_content
            .insert(path.to_string(), bounded_diff_text(content));
        self.compute_diff(path);
    }

    pub fn set_new(&mut self, path: &str, content: &str) {
        self.new_content
            .insert(path.to_string(), bounded_diff_text(content));
        self.compute_diff(path);
    }

    fn compute_diff(&mut self, path: &str) {
        let old = get_bounded_content(&self.old_content, path);
        let new = get_bounded_content(&self.new_content, path);

        let old_lines: Vec<&str> = old.lines().take(MAX_DIFF_LINES).collect();
        let new_lines: Vec<&str> = new.lines().take(MAX_DIFF_LINES).collect();

        let hunks = self.compute_hunks(&old_lines, &new_lines);

        if let Some(file) = self.files.iter_mut().find(|f| f.path == path) {
            file.hunks = hunks;
        }
    }

    fn compute_hunks(&self, old: &[&str], new: &[&str]) -> Vec<DiffHunk> {
        let mut hunks = Vec::new();
        let mut current_hunk: Option<DiffHunk> = None;

        let max_lines = old.len().max(new.len()).min(MAX_DIFF_LINES);
        let mut in_hunk = false;

        for i in 0..max_lines {
            let old_line = old.get(i).copied().unwrap_or("");
            let new_line = new.get(i).copied().unwrap_or("");

            if old_line != new_line {
                if !in_hunk {
                    in_hunk = true;
                    current_hunk = Some(DiffHunk {
                        old_start: i.saturating_add(1),
                        old_lines: 0,
                        new_start: i.saturating_add(1),
                        new_lines: 0,
                        lines: Vec::new(),
                    });
                }

                if let Some(ref mut hunk) = current_hunk {
                    if old_line.is_empty() != new_line.is_empty() || old_line != new_line {
                        let kind = if old_line.is_empty() {
                            DiffLine::added(new_line)
                        } else {
                            DiffLine::removed(old_line)
                        };
                        if hunk.lines.len() < MAX_DIFF_LINES_PER_HUNK {
                            hunk.lines.push(kind);
                        }
                        if !old_line.is_empty() {
                            hunk.old_lines += 1;
                        }
                        if !new_line.is_empty() {
                            hunk.new_lines += 1;
                        }
                    }
                }
            } else if in_hunk {
                if let Some(hunk) = current_hunk.take() {
                    if hunks.len() < MAX_DIFF_HUNKS {
                        hunks.push(hunk);
                    }
                }
                in_hunk = false;
            }
        }

        if let Some(hunk) = current_hunk {
            if hunks.len() < MAX_DIFF_HUNKS {
                hunks.push(hunk);
            }
        }

        hunks
    }

    pub fn files(&self) -> &[DiffFile] {
        &self.files
    }

    pub fn active_file_mut(&mut self) -> Option<&mut DiffFile> {
        self.files.get_mut(self.active_file)
    }

    pub fn next_file(&mut self) {
        if !self.files.is_empty() {
            self.active_file = (self.active_file + 1) % self.files.len();
            self.active_hunk = 0;
        }
    }

    pub fn prev_file(&mut self) {
        if !self.files.is_empty() {
            self.active_file = self.active_file.saturating_sub(1);
            self.active_hunk = 0;
        }
    }

    pub fn next_hunk(&mut self) {
        if let Some(file) = self.files.get(self.active_file) {
            if self.active_hunk + 1 < file.hunks.len() {
                self.active_hunk += 1;
            }
        }
    }

    pub fn prev_hunk(&mut self) {
        if self.active_hunk > 0 {
            self.active_hunk -= 1;
        }
    }

    pub fn total_changes(&self) -> usize {
        self.files.iter().map(|f| f.hunks.len()).sum()
    }
}

impl Default for DiffView {
    fn default() -> Self {
        Self::new()
    }
}
