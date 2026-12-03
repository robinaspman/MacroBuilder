//! mc-editor::buffer — ropey-backed document buffer with undo/redo history
//!
//! This is the core document type that holds text and manages undo/redo.

use crate::{History, Selection, Transaction};
use ropey::Rope;
use std::path::PathBuf;

/// A text buffer backed by a rope, with undo/redo history and selection state.
pub struct Buffer {
    pub doc: Rope,
    pub selection: Selection,
    pub history: History,
    pub path: Option<PathBuf>,
    pub modified: bool,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            doc: Rope::from(text),
            selection: Selection::point(0),
            history: History::default(),
            path: None,
            modified: false,
        }
    }

    pub fn from_file(path: PathBuf, text: &str) -> Self {
        Self {
            doc: Rope::from(text),
            selection: Selection::point(0),
            history: History::default(),
            path: Some(path),
            modified: false,
        }
    }

    /// Apply a transaction, update selection, and commit to history.
    pub fn apply_transaction(&mut self, transaction: &Transaction) -> bool {
        let state = crate::history::State {
            doc: self.doc.clone(),
            selection: self.selection.clone(),
        };
        self.history.commit_revision(transaction, &state);

        if !transaction.apply(&mut self.doc) {
            return false;
        }

        // Update selection if the transaction specifies one
        if let Some(new_selection) = transaction.selection() {
            self.selection = new_selection.clone();
        } else {
            // Map selection through changes
            self.selection = self.selection.clone().map(transaction.changes());
        }

        self.modified = true;
        true
    }

    /// Undo last edit.
    pub fn undo(&mut self) -> bool {
        if let Some(transaction) = self.history.undo().cloned() {
            transaction.apply(&mut self.doc);
            if let Some(sel) = transaction.selection() {
                self.selection = sel.clone();
            }
            true
        } else {
            false
        }
    }

    /// Redo last undone edit.
    pub fn redo(&mut self) -> bool {
        if let Some(transaction) = self.history.redo().cloned() {
            transaction.apply(&mut self.doc);
            if let Some(sel) = transaction.selection() {
                self.selection = sel.clone();
            }
            true
        } else {
            false
        }
    }

    /// Get text as a string.
    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    /// Get the number of lines.
    pub fn line_count(&self) -> usize {
        self.doc.len_lines()
    }

    /// Get the number of characters.
    pub fn char_count(&self) -> usize {
        self.doc.len_chars()
    }

    /// Insert text at the current cursor position.
    pub fn insert(&mut self, text: &str) -> bool {
        let txn = Transaction::insert(&self.doc, &self.selection, text.to_string());
        self.apply_transaction(&txn)
    }

    /// Delete the current selection.
    pub fn delete_selection(&mut self) -> bool {
        let primary = self.selection.primary();
        let from = primary.from();
        let to = primary.to();
        if from == to {
            return false;
        }

        let txn = Transaction::change(&self.doc, std::iter::once((from, to, None)));
        self.apply_transaction(&txn)
    }

    /// Delete the character before the cursor (backspace).
    pub fn backspace(&mut self) -> bool {
        let cursor = self.selection.primary().cursor();
        if cursor == 0 {
            return false;
        }
        let txn = Transaction::change(&self.doc, std::iter::once((cursor - 1, cursor, None)));
        self.apply_transaction(&txn)
    }

    /// Get the text of the current selection.
    pub fn selected_text(&self) -> Option<String> {
        let primary = self.selection.primary();
        let from = primary.from();
        let to = primary.to();
        if from == to {
            return None;
        }
        Some(self.doc.slice(from..to).to_string())
    }

    /// Get line text for a given line index (0-based).
    pub fn line_text(&self, line_idx: usize) -> Option<String> {
        if line_idx >= self.line_count() {
            return None;
        }
        Some(self.doc.line(line_idx).to_string())
    }
}

impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Buffer")
            .field("path", &self.path)
            .field("modified", &self.modified)
            .field("chars", &self.doc.len_chars())
            .field("lines", &self.doc.len_lines())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_buffer_new() {
        let buf = Buffer::new("hello world");
        assert_eq!(buf.char_count(), 11);
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.text(), "hello world");
        assert!(!buf.modified);
    }

    #[test]
    fn test_buffer_multiline() {
        let buf = Buffer::new("line1\nline2\nline3");
        assert_eq!(buf.line_count(), 3);
        assert_eq!(buf.line_text(0), Some("line1\n".into()));
        assert_eq!(buf.line_text(1), Some("line2\n".into()));
        assert_eq!(buf.line_text(2), Some("line3".into()));
    }

    #[test]
    fn test_buffer_insert() {
        let mut buf = Buffer::new("");
        buf.insert("hello");
        assert_eq!(buf.text(), "hello");
        assert!(buf.modified);
    }

    #[test]
    fn test_buffer_delete_selection() {
        let mut buf = Buffer::new("hello world");
        // Set selection to "hello "
        buf.selection = Selection::single(0, 6);
        assert!(buf.delete_selection());
        assert_eq!(buf.text(), "world");
    }

    #[test]
    fn test_buffer_backspace() {
        let mut buf = Buffer::new("hello");
        // Set cursor to end
        buf.selection = Selection::point(5);
        assert!(buf.backspace());
        assert_eq!(buf.text(), "hell");
    }

    #[test]
    fn test_buffer_undo_redo() {
        let mut buf = Buffer::new("hello");
        buf.selection = Selection::point(5); // cursor at end
        buf.insert(" world");
        assert_eq!(buf.text(), "hello world");

        assert!(buf.undo());
        assert_eq!(buf.text(), "hello");

        assert!(buf.redo());
        assert_eq!(buf.text(), "hello world");
    }

    #[test]
    fn test_buffer_selected_text() {
        let mut buf = Buffer::new("hello world");
        buf.selection = Selection::single(0, 5);
        assert_eq!(buf.selected_text(), Some("hello".into()));

        buf.selection = Selection::point(0);
        assert_eq!(buf.selected_text(), None);
    }
}
