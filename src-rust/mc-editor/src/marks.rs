//! mc-editor::marks — Vim marks (set, jump, list)
//!
//! vim marks: ma (set mark 'a), 'a (jump to mark 'a)
//! Supports a-z local marks and A-Z global marks.

use crate::Selection;
use std::collections::HashMap;

/// A mark position.
#[derive(Debug, Clone)]
pub struct Mark {
    pub file: Option<String>, // None = current file, Some = global mark
    pub line: usize,
    pub col: usize,
    pub selection: Selection,
}

/// Mark manager.
pub struct Marks {
    /// Local marks (a-z) — per-file
    local: HashMap<char, Mark>,
    /// Global marks (A-Z) — across files
    global: HashMap<char, Mark>,
}

impl Marks {
    pub fn new() -> Self {
        Self {
            local: HashMap::new(),
            global: HashMap::new(),
        }
    }

    /// Set a mark at the current cursor position.
    pub fn set(
        &mut self,
        name: char,
        file: Option<&str>,
        line: usize,
        col: usize,
        selection: Selection,
    ) {
        let mark = Mark {
            file: file.map(|s| s.to_string()),
            line,
            col,
            selection,
        };
        if name.is_ascii_uppercase() {
            self.global.insert(name, mark);
        } else {
            self.local.insert(name, mark);
        }
    }

    /// Jump to a mark. Returns (file, line, col).
    pub fn jump(&self, name: char, current_file: &str) -> Option<(Option<String>, usize, usize)> {
        let mark = if name.is_ascii_uppercase() {
            self.global.get(&name)?
        } else {
            self.local.get(&name)?
        };
        // Local marks only work in the same file
        if !name.is_ascii_uppercase() {
            if let Some(ref file) = mark.file {
                if file != current_file {
                    return None;
                }
            }
        }
        Some((mark.file.clone(), mark.line, mark.col))
    }

    /// Get the saved selection for a mark.
    pub fn get_selection(&self, name: char) -> Option<&Selection> {
        if name.is_ascii_uppercase() {
            self.global.get(&name).map(|m| &m.selection)
        } else {
            self.local.get(&name).map(|m| &m.selection)
        }
    }

    /// List all marks.
    pub fn list(&self) -> Vec<(char, &Mark)> {
        let mut result = Vec::new();
        for (name, mark) in &self.local {
            result.push((*name, mark));
        }
        for (name, mark) in &self.global {
            result.push((*name, mark));
        }
        result.sort_by_key(|(name, _)| *name);
        result
    }

    /// Clear a mark.
    pub fn clear(&mut self, name: char) {
        if name.is_ascii_uppercase() {
            self.global.remove(&name);
        } else {
            self.local.remove(&name);
        }
    }

    /// Clear all local marks.
    pub fn clear_local(&mut self) {
        self.local.clear();
    }
}

impl Default for Marks {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Selection;

    #[test]
    fn test_set_and_jump() {
        let mut marks = Marks::new();
        marks.set('a', None, 10, 5, Selection::point(100));
        let result = marks.jump('a', "test.rs");
        assert_eq!(result, Some((None, 10, 5)));
    }

    #[test]
    fn test_global_mark() {
        let mut marks = Marks::new();
        marks.set('A', Some("main.rs"), 5, 0, Selection::point(50));
        let result = marks.jump('A', "other.rs");
        assert_eq!(result, Some((Some("main.rs".into()), 5, 0)));
    }

    #[test]
    fn test_local_mark_cross_file() {
        let mut marks = Marks::new();
        marks.set('a', Some("file1.rs"), 10, 0, Selection::point(0));
        // Local mark should not work from a different file
        let result = marks.jump('a', "file2.rs");
        assert_eq!(result, None);
    }

    #[test]
    fn test_list_marks() {
        let mut marks = Marks::new();
        marks.set('a', None, 1, 0, Selection::point(0));
        marks.set('b', None, 2, 0, Selection::point(0));
        let list = marks.list();
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn test_clear_mark() {
        let mut marks = Marks::new();
        marks.set('a', None, 1, 0, Selection::point(0));
        marks.clear('a');
        assert!(marks.jump('a', "test.rs").is_none());
    }
}
