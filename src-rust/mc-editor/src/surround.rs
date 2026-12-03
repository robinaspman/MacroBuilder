//! mc-editor::surround — Surround operations (ported from helix-core/src/surround.rs)
//!
//! Vim surround: ys (add), ds (delete), cs (change)
//! "ysiw(" → surround inner word with ()
//! "ds'"    → delete surrounding quotes
//! "cs'"    → change surrounding quotes

use crate::{Change, ChangeSet, Range, Selection, Transaction};
use ropey::RopeSlice;

/// Known bracket/quote pairs.
pub const PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('\'', '\''),
    ('"', '"'),
    ('`', '`'),
];

/// Find matching bracket position scanning outward.
fn find_matching_pair(text: RopeSlice, pos: usize, direction: i32) -> Option<usize> {
    let len = text.len_chars();
    if pos >= len {
        return None;
    }

    let ch = text.char(pos);
    let (open, close, is_open) = PAIRS
        .iter()
        .find(|&&(o, c)| o == ch || c == ch)
        .map(|&(o, c)| (o, c, o == ch))?;

    let mut depth = 0;
    let mut p = pos as i32;

    while p >= 0 && (p as usize) < len {
        let c = text.char(p as usize);
        if c == open {
            if !is_open && depth == 0 {
                return Some(p as usize);
            }
            depth += 1;
        } else if c == close {
            if is_open && depth == 1 {
                return Some(p as usize);
            }
            depth -= 1;
        }
        p += direction;
    }
    None
}

/// Find the nearest enclosing pair around a range.
pub fn find_surround_pair(text: RopeSlice, range: Range) -> Option<(usize, usize)> {
    let pos = range.from();

    // Search backward for opening bracket
    for i in (0..=pos).rev() {
        let ch = text.char(i);
        if PAIRS.iter().any(|&(o, _)| o == ch) {
            // Found opening, now find its close through the shared pair matcher.
            if let Some(j) = find_matching_pair(text, i, 1) {
                if i <= range.from() && j >= range.to() {
                    return Some((i, j + 1));
                }
            }
        }
    }
    None
}

/// Add surround: wrap selection with open/close chars.
pub fn add_surround(
    doc: &RopeSlice,
    selection: &Selection,
    open: char,
    close: char,
) -> Transaction {
    let close_str = close.to_string();
    let changes: Vec<Change> = selection
        .iter()
        .flat_map(|range| {
            let from = range.from();
            let to = range.to();
            vec![
                (from, from, Some(open.to_string())),
                (to, to, Some(close_str.clone())),
            ]
        })
        .collect();

    
    Transaction::from(ChangeSet::from_changes(
        &ropey::Rope::from(doc.to_string()),
        changes.into_iter(),
    ))
}

/// Delete surround: remove the enclosing pair.
pub fn delete_surround(text: RopeSlice, selection: &Selection) -> Option<Transaction> {
    let mut all_changes = Vec::new();

    for range in selection.iter() {
        let (open_pos, close_pos) = find_surround_pair(text, *range)?;
        all_changes.push((open_pos, open_pos + 1, None)); // delete open
        all_changes.push((close_pos - 1, close_pos, None)); // delete close (shifted)
    }

    if all_changes.is_empty() {
        return None;
    }

    let rope = ropey::Rope::from(text.to_string());
    let txn = Transaction::from(ChangeSet::from_changes(&rope, all_changes.into_iter()));
    Some(txn)
}

/// Change surround: replace old pair with new pair.
pub fn change_surround(
    text: RopeSlice,
    selection: &Selection,
    new_open: char,
    new_close: char,
) -> Option<Transaction> {
    let mut all_changes = Vec::new();

    for range in selection.iter() {
        let (open_pos, close_pos) = find_surround_pair(text, *range)?;
        all_changes.push((open_pos, open_pos + 1, Some(new_open.to_string())));
        all_changes.push((close_pos - 1, close_pos, Some(new_close.to_string())));
    }

    if all_changes.is_empty() {
        return None;
    }

    let rope = ropey::Rope::from(text.to_string());
    let txn = Transaction::from(ChangeSet::from_changes(&rope, all_changes.into_iter()));
    Some(txn)
}

/// Get the character at a position, or None.
pub fn get_char(text: RopeSlice, pos: usize) -> Option<char> {
    if pos < text.len_chars() {
        Some(text.char(pos))
    } else {
        None
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_add_surround()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("hello");
        let sel = Selection::single(0, 5);
        let txn = add_surround(&doc.slice(..), &sel, '(', ')');
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        assert_eq!(new_doc.to_string(), "(hello)");
    
        Ok(())}

    #[test]
    fn test_find_surround_pair()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("(hello world)");
        let range = Range::point(5);
        let result = find_surround_pair(doc.slice(..), range);
        // open at 0, close at 13 (exclusive end)
        assert_eq!(result, Some((0, 13)));
    
        Ok(())}

    #[test]
    fn test_delete_surround()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("(hello)");
        let sel = Selection::single(3, 3);
        let txn = delete_surround(doc.slice(..), &sel)?;
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        assert_eq!(new_doc.to_string(), "hello");
    
        Ok(())}

    #[test]
    fn test_change_surround()  -> Result<(), Box<dyn std::error::Error>> {
        let doc = Rope::from("(hello)");
        let sel = Selection::point(3);
        let txn = change_surround(doc.slice(..), &sel, '[', ']')?;
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        assert_eq!(new_doc.to_string(), "[hello]");
    
        Ok(())}
}
