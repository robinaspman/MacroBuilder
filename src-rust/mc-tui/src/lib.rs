//! mc-tui — TUI rendering layer
//!
//! Renders editor views from mc-editor. Adapted for ratatui + crossterm.

use mc_editor::Buffer;

/// Represents a visible region of a buffer in the TUI.
pub struct EditorView {
    pub buffer: Buffer,
    pub viewport_start: usize,  // first visible line
    pub viewport_height: usize, // number of visible lines
    pub cursor_visible: bool,
}

impl EditorView {
    pub fn new(buffer: Buffer, viewport_height: usize) -> Self {
        Self {
            buffer,
            viewport_start: 0,
            viewport_height,
            cursor_visible: true,
        }
    }

    /// Get the visible lines as strings for rendering.
    pub fn visible_lines(&self) -> Vec<String> {
        let start = self.viewport_start;
        let end = (start + self.viewport_height).min(self.buffer.line_count());

        (start..end)
            .filter_map(|i| self.buffer.line_text(i))
            .collect()
    }

    /// Get the cursor position relative to the viewport.
    pub fn cursor_viewport_pos(&self) -> (usize, usize) {
        let cursor = self.buffer.selection.primary().cursor();
        let line_idx = self.buffer.doc.char_to_line(cursor);
        let line_start = self.buffer.doc.line_to_char(line_idx);
        let col = cursor - line_start;

        if line_idx >= self.viewport_start && line_idx < self.viewport_start + self.viewport_height
        {
            (line_idx - self.viewport_start, col)
        } else {
            // Scroll to make cursor visible
            (0, col)
        }
    }

    /// Scroll the viewport to ensure the cursor is visible.
    pub fn scroll_to_cursor(&mut self) {
        let cursor = self.buffer.selection.primary().cursor();
        let line_idx = self.buffer.doc.char_to_line(cursor);

        if line_idx < self.viewport_start {
            self.viewport_start = line_idx;
        } else if line_idx >= self.viewport_start + self.viewport_height {
            self.viewport_start = line_idx - self.viewport_height + 1;
        }
    }

    /// Get the status bar text (filename, modified, cursor position).
    pub fn status_line(&self) -> String {
        let filename = self
            .buffer
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| "[untitled]".into());

        let modified = if self.buffer.modified { " [+]" } else { "" };

        let cursor = self.buffer.selection.primary().cursor();
        let line = self.buffer.doc.char_to_line(cursor);
        let col = cursor - self.buffer.doc.line_to_char(line);

        format!(
            " {}{} | Ln {}, Col {} | {} lines",
            filename,
            modified,
            line + 1,
            col + 1,
            self.buffer.line_count()
        )
    }

    /// Get the title bar text.
    pub fn title_bar(&self) -> String {
        let filename = self
            .buffer
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| "[untitled]".into());

        format!(" MacroCoder IDE — {}", filename)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use mc_editor::Buffer;

    #[test]
    fn test_visible_lines() -> Result<(), Box<dyn std::error::Error>> {
        let buf = Buffer::new("line1\nline2\nline3\nline4\nline5");
        let view = EditorView::new(buf, 3);
        let lines = view.visible_lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines.first().map(String::as_str), Some("line1\n"));
        assert_eq!(lines.get(1).map(String::as_str), Some("line2\n"));
        assert_eq!(lines.get(2).map(String::as_str), Some("line3\n"));
        Ok(())
    }

    #[test]
    fn test_cursor_position() {
        let buf = Buffer::new("hello\nworld");
        let mut view = EditorView::new(buf, 10);
        // Cursor at position 3 (col 3 on line 0)
        view.buffer.selection = Selection::point(3);
        let (row, col) = view.cursor_viewport_pos();
        assert_eq!(row, 0);
        assert_eq!(col, 3);
    }

    #[test]
    fn test_scroll_to_cursor() {
        let buf = Buffer::new("a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl");
        let mut view = EditorView::new(buf, 3);
        assert_eq!(view.viewport_start, 0);

        // Move cursor to line 5
        view.buffer.selection = Selection::point(12);
        view.scroll_to_cursor();
        assert!(view.viewport_start > 0);
    }

    #[test]
    fn test_status_line() {
        let buf = Buffer::new("hello world");
        let view = EditorView::new(buf, 10);
        let status = view.status_line();
        assert!(status.contains("Ln 1"));
        assert!(status.contains("1 lines"));
    }

    #[test]
    fn test_title_bar() {
        let buf = Buffer::new("test");
        let view = EditorView::new(buf, 10);
        let title = view.title_bar();
        assert!(title.contains("MacroCoder IDE"));
    }
}
