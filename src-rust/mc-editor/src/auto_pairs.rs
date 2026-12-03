//! mc-editor::auto_pairs — Auto-close brackets (ported from helix-core/src/auto_pairs.rs)
//!
//! When typing the opening character, automatically insert the closing character.

use crate::{Change, Range, Rope, Selection, Transaction};

/// A bracket pair.
#[derive(Debug, Clone, Copy)]
pub struct Pair {
    pub open: char,
    pub close: char,
}

impl Pair {
    pub fn same(&self) -> bool {
        self.open == self.close
    }

    /// Should we auto-close? Only if next char is not alphanumeric.
    pub fn should_close(&self, doc: &Rope, range: &Range) -> bool {
        let cursor = range.cursor();
        if cursor >= doc.len_chars() {
            return true;
        }
        let next_char = doc.get_char(cursor);
        next_char.map(|c| !c.is_alphanumeric()).unwrap_or(true)
    }

    /// If typing the close char and the next char IS the close char, skip it.
    pub fn should_skip(&self, doc: &Rope, range: &Range, ch: char) -> bool {
        if ch != self.close {
            return false;
        }
        let cursor = range.cursor();
        if cursor >= doc.len_chars() {
            return false;
        }
        doc.get_char(cursor) == Some(self.close)
    }
}

/// Default pairs.
pub const DEFAULT_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('{', '}'),
    ('[', ']'),
    ('\'', '\''),
    ('"', '"'),
    ('`', '`'),
];

/// Auto-pairs handler.
pub struct AutoPairs {
    open_map: std::collections::HashMap<char, Pair>,
    close_map: std::collections::HashMap<char, Pair>,
}

impl AutoPairs {
    pub fn new(pairs: &[(char, char)]) -> Self {
        let pairs: Vec<Pair> = pairs
            .iter()
            .map(|&(open, close)| Pair { open, close })
            .collect();
        let open_map = pairs.iter().map(|p| (p.open, *p)).collect();
        let close_map = pairs.iter().map(|p| (p.close, *p)).collect();
        Self {
            open_map,
            close_map,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_PAIRS)
    }

    /// Handle an opening bracket: insert open + close, keep cursor between.
    pub fn handle_open(&self, doc: &Rope, selection: &Selection, ch: char) -> Option<Transaction> {
        let pair = self.open_map.get(&ch)?;

        let changes: Vec<Change> = selection
            .iter()
            .map(|range| {
                let cursor = range.cursor();
                if pair.should_close(doc, range) {
                    let mut text = String::new();
                    text.push(ch);
                    text.push(pair.close);
                    (cursor, cursor, Some(text))
                } else {
                    (cursor, cursor, Some(ch.to_string()))
                }
            })
            .collect();

        // Move cursor to between the pair
        let new_selection = selection.clone().transform(|mut range| {
            let cursor = range.cursor();
            range.anchor = cursor + 1;
            range.head = cursor + 1;
            range
        });

        let txn = Transaction::change(doc, changes.into_iter()).with_selection(new_selection);
        Some(txn)
    }

    /// Handle a closing bracket: if next char is the same close, skip instead of inserting.
    pub fn handle_close(&self, doc: &Rope, selection: &Selection, ch: char) -> Option<Transaction> {
        let pair = self.close_map.get(&ch)?;

        let mut skipped = false;
        let changes: Vec<Change> = selection
            .iter()
            .map(|range| {
                if pair.should_skip(doc, range, ch) {
                    skipped = true;
                    // Move cursor forward instead of inserting
                    let cursor = range.cursor();
                    (cursor, cursor, None) // no-op change
                } else {
                    let cursor = range.cursor();
                    (cursor, cursor, Some(ch.to_string()))
                }
            })
            .collect();

        let new_selection = if skipped {
            selection.clone().transform(|mut range| {
                let cursor = range.cursor();
                range.anchor = cursor + 1;
                range.head = cursor + 1;
                range
            })
        } else {
            selection.clone()
        };

        let txn = Transaction::change(doc, changes.into_iter()).with_selection(new_selection);
        Some(txn)
    }

    /// Handle backspace between a pair: delete both open and close.
    pub fn handle_backspace(&self, doc: &Rope, selection: &Selection) -> Option<Transaction> {
        let mut has_pair = false;
        let changes: Vec<Change> = selection
            .iter()
            .map(|range| {
                let cursor = range.cursor();
                if cursor == 0 || cursor >= doc.len_chars() {
                    return (cursor.saturating_sub(1), cursor, None);
                }
                let prev_char = doc.get_char(cursor - 1);
                let next_char = doc.get_char(cursor);

                if let (Some(open), Some(close)) = (prev_char, next_char) {
                    if let Some(pair) = self.open_map.get(&open) {
                        if pair.close == close {
                            has_pair = true;
                            return (cursor - 1, cursor + 1, None); // delete both
                        }
                    }
                }
                (cursor - 1, cursor, None) // normal backspace
            })
            .collect();

        Some(Transaction::change(doc, changes.into_iter()))
    }

    /// Check if a character is an opening pair.
    pub fn is_open(&self, ch: char) -> bool {
        self.open_map.contains_key(&ch)
    }

    /// Check if a character is a closing pair.
    pub fn is_close(&self, ch: char) -> bool {
        self.close_map.contains_key(&ch)
    }
}

impl Default for AutoPairs {
    fn default() -> Self {
        Self::new(DEFAULT_PAIRS)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Selection;

    #[test]
    fn test_open_pair()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("hello");
        let auto = AutoPairs::default();
        let selection = Selection::point(5);

        let txn = auto.handle_open(&doc, &selection, '(')?;
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        assert_eq!(new_doc.to_string(), "hello()");
    
        Ok(())}

    #[test]
    fn test_close_skip()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("hello()");
        let auto = AutoPairs::default();
        let selection = Selection::point(6); // cursor between ( and )

        let txn = auto.handle_close(&doc, &selection, ')')?;
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        // Should have skipped the ) instead of inserting another
        assert_eq!(new_doc.to_string(), "hello()");
    
        Ok(())}

    #[test]
    fn test_is_pair_char()  -> Result<(), Box<dyn std::error::Error>> {
        let auto = AutoPairs::default();
        assert!(auto.is_open('('));
        assert!(auto.is_close(')'));
        assert!(!auto.is_open('a'));
    
        Ok(())}
}
