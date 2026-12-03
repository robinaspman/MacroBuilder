//! mc-editor::gutter — Line numbers + git diff marks (ported from helix-view/src/gutter.rs)
//!
//! Renders line numbers, git diff indicators, and fold markers in the gutter.

use crate::Buffer;

/// Gutter element types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GutterType {
    LineNumbers,
    Diff,
    Fold,
    Breakpoints,
}

/// Line number display mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNumberMode {
    Absolute,
    Relative,
    Both,
}

/// Gutter renderer.
pub struct Gutter {
    pub line_numbers: bool,
    pub diff: bool,
    pub line_number_mode: LineNumberMode,
    /// Diff hunks: (line_idx, change_type)
    diff_hunks: Vec<(usize, DiffType)>,
    /// Diagnostics: (line_idx, error_count, warning_count)
    diagnostics: Vec<(usize, u8, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffType {
    Added,
    Modified,
    Deleted,
}

impl Gutter {
    pub fn new() -> Self {
        Self {
            line_numbers: true,
            diff: true,
            line_number_mode: LineNumberMode::Absolute,
            diff_hunks: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Update diff hunks from git.
    pub fn update_diff(&mut self, hunks: Vec<(usize, DiffType)>) {
        self.diff_hunks = hunks;
    }

    /// Update diagnostics from LSP.
    pub fn update_diagnostics(&mut self, diags: Vec<(usize, u8, u8)>) {
        self.diagnostics = diags;
    }

    /// Get diagnostic markers for a line.
    pub fn diagnostic_markers(&self, line_idx: usize) -> (u8, u8) {
        self.diagnostics
            .iter()
            .find(|(l, _, _)| *l == line_idx)
            .map(|(_, e, w)| (*e, *w))
            .unwrap_or((0, 0))
    }

    /// Compute the width needed for the gutter.
    pub fn width(&self, line_count: usize) -> usize {
        if !self.line_numbers {
            return if self.diff { 1 } else { 0 };
        }
        let num_width = format!("{}", line_count).len().max(3);
        let diff_width = if self.diff { 1 } else { 0 };
        num_width + diff_width + 1 // +1 for separator
    }

    /// Render gutter text for a specific line.
    pub fn render_line(&self, line_idx: usize, cursor_line: usize, _buffer: &Buffer) -> String {
        let mut gutter = String::new();

        // Diagnostic indicators (error/warning markers)
        let (errors, warnings) = self.diagnostic_markers(line_idx);
        if errors > 0 || warnings > 0 {
            let marker = if errors > 0 {
                format!("{}E", errors)
            } else if warnings > 0 {
                format!("{}W", warnings)
            } else {
                String::new()
            };
            gutter.push_str(&marker);
        }

        // Diff indicator
        if self.diff {
            let diff_char = self
                .diff_hunks
                .iter()
                .find(|(l, _)| *l == line_idx)
                .map(|(_, dt)| match dt {
                    DiffType::Added => '+',
                    DiffType::Modified => '~',
                    DiffType::Deleted => '-',
                })
                .unwrap_or(' ');
            gutter.push(diff_char);
        }

        // Line number
        if self.line_numbers {
            let num = match self.line_number_mode {
                LineNumberMode::Absolute => line_idx + 1,
                LineNumberMode::Relative => {
                    if line_idx == cursor_line {
                        line_idx + 1
                    } else {
                        (line_idx as isize - cursor_line as isize).unsigned_abs()
                    }
                }
                LineNumberMode::Both => {
                    if line_idx == cursor_line {
                        line_idx + 1
                    } else {
                        (line_idx as isize - cursor_line as isize).unsigned_abs()
                    }
                }
            };
            gutter.push_str(&format!("{} │ ", num));
        }

        gutter
    }
}

impl Default for Gutter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_gutter_width() {
        let g = Gutter::new();
        assert!(g.width(100) > 0);
    }

    #[test]
    fn test_gutter_render() {
        let g = Gutter::new();
        let buf = Buffer::new("line1\nline2\nline3");
        let rendered = g.render_line(0, 0, &buf);
        assert!(rendered.contains("1"));
    }

    #[test]
    fn test_diff_indicator() {
        let mut g = Gutter::new();
        g.update_diff(vec![(0, DiffType::Added), (2, DiffType::Modified)]);
        let buf = Buffer::new("a\nb\nc");
        assert!(g.render_line(0, 0, &buf).contains('+'));
        assert!(g.render_line(2, 0, &buf).contains('~'));
    }
}
