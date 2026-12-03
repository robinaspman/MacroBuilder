//! mc-editor::transaction — Composable edit operations (ported from helix-core/src/transaction.rs)
//!
//! The fundamental edit primitive: ChangeSet + Transaction.
//! ChangeSet = composable, invertible edit operations.
//! Transaction = ChangeSet + optional selection update.

use ropey::RopeSlice;
use std::borrow::Cow;
use std::iter::once;

fn byte_index_for_char_offset(text: &str, char_offset: usize) -> usize {
    if char_offset == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_offset)
        .map(|(byte_index, _)| byte_index)
        .unwrap_or_else(|| text.len())
}

use crate::{Range, Rope, Selection};
use serde::{Deserialize, Serialize};

/// (from, to, replacement)
pub type Change = (usize, usize, Option<Tendril>);
pub type Deletion = (usize, usize);

/// Smart string — same as helix-core's Tendril replacement.
pub type Tendril = String;

/// A single edit operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    /// Move cursor by n characters.
    Retain(usize),
    /// Delete n characters.
    Delete(usize),
    /// Insert text at position.
    Insert(String),
}

impl Operation {
    pub fn len_chars(&self) -> usize {
        match self {
            Self::Retain(n) | Self::Delete(n) => *n,
            Self::Insert(s) => s.chars().count(),
        }
    }
}

/// Position tracking behavior when mapping through changes.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Assoc {
    Before,
    After,
    AfterWord,
    BeforeWord,
    BeforeSticky,
    AfterSticky,
}

impl Assoc {
    fn stay_at_gaps(self) -> bool {
        !matches!(self, Self::BeforeWord | Self::AfterWord)
    }

    fn insert_offset(self, s: &str) -> usize {
        let chars = s.chars().count();
        match self {
            Assoc::After | Assoc::AfterSticky => chars,
            Assoc::AfterWord => s.chars().take_while(|c| c.is_alphanumeric()).count(),
            Assoc::Before | Assoc::BeforeSticky => 0,
            Assoc::BeforeWord => {
                chars - s.chars().rev().take_while(|c| c.is_alphanumeric()).count()
            }
        }
    }

    pub fn sticky(self) -> bool {
        matches!(self, Assoc::BeforeSticky | Assoc::AfterSticky)
    }
}

/// A set of edit operations. Composable, invertible.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub(crate) changes: Vec<Operation>,
    len: usize,
    len_after: usize,
}

impl ChangeSet {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            changes: Vec::with_capacity(capacity),
            len: 0,
            len_after: 0,
        }
    }

    #[must_use]
    pub fn new(doc: RopeSlice) -> Self {
        let len = doc.len_chars();
        Self {
            changes: Vec::new(),
            len,
            len_after: len,
        }
    }

    pub fn changes(&self) -> &[Operation] {
        &self.changes
    }

    pub(crate) fn delete(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len += n;
        if let Some(Operation::Delete(count)) = self.changes.last_mut() {
            *count += n;
        } else {
            self.changes.push(Operation::Delete(n));
        }
    }

    pub(crate) fn insert(&mut self, fragment: String) {
        if fragment.is_empty() {
            return;
        }
        self.len_after += fragment.chars().count();

        let new_last = match self.changes.as_mut_slice() {
            [.., Operation::Insert(prev)] | [.., Operation::Insert(prev), Operation::Delete(_)] => {
                prev.push_str(&fragment);
                return;
            }
            [.., last @ Operation::Delete(_)] => {
                std::mem::replace(last, Operation::Insert(fragment))
            }
            _ => Operation::Insert(fragment),
        };
        self.changes.push(new_last);
    }

    pub(crate) fn retain(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len += n;
        self.len_after += n;
        if let Some(Operation::Retain(count)) = self.changes.last_mut() {
            *count += n;
        } else {
            self.changes.push(Operation::Retain(n));
        }
    }

    /// Compose two changesets. If this goes docA→docB and other goes docB→docC,
    /// the result goes docA→docC.
    pub fn compose(self, other: Self) -> Self {
        if self.len_after != other.len {
            return self;
        }

        if self.changes.is_empty() {
            return other;
        }
        if other.changes.is_empty() {
            return self;
        }

        let len = self.changes.len();
        let mut changes_a = self.changes.into_iter();
        let mut changes_b = other.changes.into_iter();
        let mut head_a = changes_a.next();
        let mut head_b = changes_b.next();
        let mut changes = Self::with_capacity(len);

        loop {
            use std::cmp::Ordering;
            use Operation::*;
            match (head_a, head_b) {
                (None, None) => break,
                (Some(Delete(i)), b) => {
                    changes.delete(i);
                    head_a = changes_a.next();
                    head_b = b;
                }
                (a, Some(Insert(current))) => {
                    changes.insert(current);
                    head_a = a;
                    head_b = changes_b.next();
                }
                (None, Some(_)) => break,
                (Some(Retain(i)), None) => {
                    changes.retain(i);
                    head_a = changes_a.next();
                    head_b = None;
                }
                (Some(Insert(s)), None) => {
                    changes.insert(s);
                    head_a = changes_a.next();
                    head_b = None;
                }
                (Some(Retain(i)), Some(Retain(j))) => match i.cmp(&j) {
                    Ordering::Less => {
                        changes.retain(i);
                        head_a = changes_a.next();
                        head_b = Some(Retain(j - i));
                    }
                    Ordering::Equal => {
                        changes.retain(i);
                        head_a = changes_a.next();
                        head_b = changes_b.next();
                    }
                    Ordering::Greater => {
                        changes.retain(j);
                        head_a = Some(Retain(i - j));
                        head_b = changes_b.next();
                    }
                },
                (Some(Insert(mut s)), Some(Delete(j))) => {
                    let slen = s.chars().count();
                    match slen.cmp(&j) {
                        Ordering::Less => {
                            head_a = changes_a.next();
                            head_b = Some(Delete(j - slen));
                        }
                        Ordering::Equal => {
                            head_a = changes_a.next();
                            head_b = changes_b.next();
                        }
                        Ordering::Greater => {
                            let pos = byte_index_for_char_offset(&s, j);
                            s.replace_range(0..pos, "");
                            head_a = Some(Insert(s));
                            head_b = changes_b.next();
                        }
                    }
                }
                (Some(Insert(s)), Some(Retain(j))) => {
                    let slen = s.chars().count();
                    match slen.cmp(&j) {
                        Ordering::Less => {
                            changes.insert(s);
                            head_a = changes_a.next();
                            head_b = Some(Retain(j - slen));
                        }
                        Ordering::Equal => {
                            changes.insert(s);
                            head_a = changes_a.next();
                            head_b = changes_b.next();
                        }
                        Ordering::Greater => {
                            let pos = byte_index_for_char_offset(&s, j);
                            let mut before = s;
                            let after = before.split_off(pos);
                            changes.insert(before);
                            head_a = Some(Insert(after));
                            head_b = changes_b.next();
                        }
                    }
                }
                (Some(Retain(i)), Some(Delete(j))) => match i.cmp(&j) {
                    Ordering::Less => {
                        changes.delete(i);
                        head_a = changes_a.next();
                        head_b = Some(Delete(j - i));
                    }
                    Ordering::Equal => {
                        changes.delete(j);
                        head_a = changes_a.next();
                        head_b = changes_b.next();
                    }
                    Ordering::Greater => {
                        changes.delete(j);
                        head_a = Some(Retain(i - j));
                        head_b = changes_b.next();
                    }
                },
            };
        }
        changes
    }

    /// Returns a new changeset that reverts this one. Useful for undo.
    pub fn invert(&self, original_doc: &Rope) -> Self {
        if original_doc.len_chars() != self.len {
            let mut changes = Self::with_capacity(1);
            changes.retain(original_doc.len_chars());
            return changes;
        }
        let mut changes = Self::with_capacity(self.changes.len());
        let mut pos = 0;

        for change in &self.changes {
            match change {
                Operation::Retain(n) => {
                    changes.retain(*n);
                    pos += n;
                }
                Operation::Delete(n) => {
                    let text = Cow::from(original_doc.slice(pos..pos + *n));
                    changes.insert(text.into_owned());
                    pos += n;
                }
                Operation::Insert(s) => {
                    let chars = s.chars().count();
                    changes.delete(chars);
                }
            }
        }
        changes
    }

    /// Apply changes to a rope. Returns true on success.
    pub fn apply(&self, text: &mut Rope) -> bool {
        if text.len_chars() != self.len {
            return false;
        }
        let mut pos = 0;
        for change in &self.changes {
            match change {
                Operation::Retain(n) => pos += n,
                Operation::Delete(n) => {
                    text.remove(pos..pos + *n);
                }
                Operation::Insert(s) => {
                    text.insert(pos, s);
                    pos += s.chars().count();
                }
            }
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() || self.changes == [Operation::Retain(self.len)]
    }

    /// Map a position through the changes.
    pub fn map_pos(&self, mut pos: usize, assoc: Assoc) -> usize {
        self.update_positions(once((&mut pos, assoc)));
        pos
    }

    /// Update multiple positions through the changes. O(N+M) for sorted lists.
    pub fn update_positions<'a>(&self, positions: impl Iterator<Item = (&'a mut usize, Assoc)>) {
        let mut positions = positions.peekable();
        let mut old_pos = 0;
        let mut new_pos = 0;
        let mut iter = self.changes.iter().enumerate().peekable();

        'outer: loop {
            macro_rules! map {
                ($map: expr, $i: expr) => {
                    loop {
                        let Some((pos, assoc)) = positions.peek_mut() else {
                            return;
                        };
                        if **pos < old_pos {
                            for (i, change) in self.changes[..$i].iter().enumerate().rev() {
                                match change {
                                    Operation::Retain(r) => {
                                        old_pos -= r;
                                        new_pos -= r;
                                    }
                                    Operation::Delete(d) => {
                                        old_pos -= d;
                                    }
                                    Operation::Insert(ins) => {
                                        new_pos -= ins.chars().count();
                                    }
                                }
                                if old_pos <= **pos {
                                    iter = self.changes[i..].iter().enumerate().peekable();
                                }
                            }
                            continue 'outer;
                        }
                        #[allow(clippy::redundant_closure_call)]
                        let Some(new_pos) = $map(**pos, *assoc) else {
                            break;
                        };
                        **pos = new_pos;
                        positions.next();
                    }
                };
            }

            let Some((i, change)) = iter.next() else {
                map!(
                    |pos, _| (old_pos == pos).then_some(new_pos),
                    self.changes.len()
                );
                break;
            };

            let len = match change {
                Operation::Delete(i) | Operation::Retain(i) => *i,
                Operation::Insert(_) => 0,
            };
            let mut old_end = old_pos + len;

            match change {
                Operation::Retain(_) => {
                    map!(
                        |pos, _| (old_end > pos).then_some(new_pos + (pos - old_pos)),
                        i
                    );
                    new_pos += len;
                }
                Operation::Delete(_) => {
                    map!(|pos, _| (old_end > pos).then_some(new_pos), i);
                }
                Operation::Insert(s) => {
                    if let Some((_, Operation::Delete(len))) = iter.peek() {
                        iter.next();
                        old_end = old_pos + *len;
                        map!(
                            |pos, assoc: Assoc| (old_end > pos).then(|| {
                                if pos == old_pos && assoc.stay_at_gaps() {
                                    new_pos
                                } else {
                                    let ins = assoc.insert_offset(s);
                                    if *len == ins && assoc.sticky() {
                                        new_pos + (pos - old_pos)
                                    } else {
                                        new_pos + assoc.insert_offset(s)
                                    }
                                }
                            }),
                            i
                        );
                    } else {
                        map!(
                            |pos, assoc: Assoc| (old_pos == pos)
                                .then(|| { new_pos + assoc.insert_offset(s) }),
                            i
                        );
                    }
                    new_pos += s.chars().count();
                }
            }
            old_pos = old_end;
        }
    }

    pub fn changes_iter(&self) -> ChangeIterator<'_> {
        ChangeIterator::new(self)
    }

    pub fn from_change(doc: &Rope, change: Change) -> Self {
        Self::from_changes(doc, std::iter::once(change))
    }

    pub fn from_changes<I>(doc: &Rope, changes: I) -> Self
    where
        I: Iterator<Item = Change>,
    {
        let len = doc.len_chars();
        let (lower, upper) = changes.size_hint();
        let size = upper.unwrap_or(lower);
        let mut changeset = ChangeSet::with_capacity(2 * size + 1);

        let mut last = 0;
        for (from, to, tendril) in changes {
            let from = from.min(len);
            let to = to.min(len);
            if from < last || to < from {
                continue;
            }

            changeset.retain(from - last);
            let span = to - from;
            match tendril {
                Some(text) => {
                    changeset.insert(text);
                    changeset.delete(span);
                }
                None => changeset.delete(span),
            }
            last = to;
        }
        changeset.retain(len - last);
        changeset
    }
}

/// A single undoable unit of changes. Can group multiple changes.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    changes: ChangeSet,
    selection: Option<Selection>,
}

impl Transaction {
    pub fn new(doc: &Rope) -> Self {
        Self {
            changes: ChangeSet::new(doc.slice(..)),
            selection: None,
        }
    }

    pub fn changes(&self) -> &ChangeSet {
        &self.changes
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    pub fn apply(&self, doc: &mut Rope) -> bool {
        if self.changes.is_empty() {
            return true;
        }
        self.changes.apply(doc)
    }

    pub fn invert(&self, original: &Rope) -> Self {
        Self {
            changes: self.changes.invert(original),
            selection: None,
        }
    }

    pub fn compose(mut self, other: Self) -> Self {
        self.changes = self.changes.compose(other.changes);
        self.selection = other.selection;
        self
    }

    pub fn with_selection(mut self, selection: Selection) -> Self {
        self.selection = Some(selection);
        self
    }

    pub fn change<I>(doc: &Rope, changes: I) -> Self
    where
        I: Iterator<Item = Change>,
    {
        Self::from(ChangeSet::from_changes(doc, changes))
    }

    pub fn delete<I>(doc: &Rope, deletions: I) -> Self
    where
        I: Iterator<Item = Deletion>,
    {
        let len = doc.len_chars();
        let (lower, upper) = deletions.size_hint();
        let size = upper.unwrap_or(lower);
        let mut changeset = ChangeSet::with_capacity(2 * size + 1);

        let mut last = 0;
        for (mut from, to) in deletions {
            let to = to.min(len);
            if from > to || last > to {
                continue;
            }
            from = from.min(len);
            if last > from {
                from = last;
            }
            if from > to {
                continue;
            }
            changeset.retain(from - last);
            changeset.delete(to - from);
            last = to;
        }
        changeset.retain(len - last);
        Self::from(changeset)
    }

    /// Insert text at each selection head.
    pub fn insert(doc: &Rope, selection: &Selection, text: String) -> Self {
        Self::change(
            doc,
            selection
                .iter()
                .map(|range| (range.head, range.head, Some(text.clone()))),
        )
    }

    pub fn change_by_selection<F>(doc: &Rope, selection: &Selection, f: F) -> Self
    where
        F: FnMut(&Range) -> Change,
    {
        Self::change(doc, selection.iter().map(f))
    }

    pub fn changes_iter(&self) -> ChangeIterator<'_> {
        self.changes.changes_iter()
    }
}

impl From<ChangeSet> for Transaction {
    fn from(changes: ChangeSet) -> Self {
        Self {
            changes,
            selection: None,
        }
    }
}

pub struct ChangeIterator<'a> {
    iter: std::iter::Peekable<std::slice::Iter<'a, Operation>>,
    pos: usize,
}

impl<'a> ChangeIterator<'a> {
    fn new(changeset: &'a ChangeSet) -> Self {
        let iter = changeset.changes.iter().peekable();
        Self { iter, pos: 0 }
    }
}

impl Iterator for ChangeIterator<'_> {
    type Item = Change;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.iter.next()? {
                Operation::Retain(len) => {
                    self.pos += len;
                }
                Operation::Delete(len) => {
                    let start = self.pos;
                    self.pos += len;
                    return Some((start, self.pos, None));
                }
                Operation::Insert(s) => {
                    let start = self.pos;
                    if let Some(Operation::Delete(len)) = self.iter.peek() {
                        self.iter.next();
                        self.pos += *len;
                        return Some((start, self.pos, Some(s.clone())));
                    } else {
                        return Some((start, start, Some(s.clone())));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::history::State;

    #[test]
    fn composition() {
        use Operation::*;
        let a = ChangeSet {
            changes: vec![
                Retain(5),
                Insert(" test!".into()),
                Retain(1),
                Delete(2),
                Insert("abc".into()),
            ],
            len: 8,
            len_after: 15,
        };
        let b = ChangeSet {
            changes: vec![Delete(10), Insert("world".into()), Retain(5)],
            len: 15,
            len_after: 10,
        };
        let mut text = Rope::from("hello xz");
        let composed = a.compose(b);
        assert_eq!(composed.len, 8);
        assert!(composed.apply(&mut text));
        assert_eq!(text, "world! abc");
    }

    #[test]
    fn invert() {
        let changes = ChangeSet {
            changes: vec![
                Operation::Retain(4),
                Operation::Insert("test".into()),
                Operation::Delete(5),
                Operation::Retain(3),
            ],
            len: 12,
            len_after: 11,
        };
        let doc = Rope::from("hello world!");
        let revert = changes.invert(&doc);
        let mut doc2 = doc.clone();
        changes.apply(&mut doc2);
        assert_ne!(changes, revert);
        assert_ne!(doc, doc2);
        assert_eq!(changes, revert.invert(&doc2));
        revert.apply(&mut doc2);
        assert_eq!(doc, doc2);
    }

    #[test]
    fn map_pos() {
        use Operation::*;
        let cs = ChangeSet {
            changes: vec![Retain(4), Insert("!!".into()), Retain(4)],
            len: 8,
            len_after: 10,
        };
        assert_eq!(cs.map_pos(0, Assoc::Before), 0);
        assert_eq!(cs.map_pos(4, Assoc::Before), 4);
        assert_eq!(cs.map_pos(4, Assoc::After), 6);
        assert_eq!(cs.map_pos(5, Assoc::Before), 7);
    }

    #[test]
    fn transaction_change() {
        let mut doc = Rope::from("hello world!\ntest 123");
        let transaction = Transaction::change(
            &doc,
            vec![(1, 1, None), (6, 11, Some("void".into())), (12, 17, None)].into_iter(),
        );
        transaction.apply(&mut doc);
        assert_eq!(doc, Rope::from_str("hello void! 123"));
    }

    #[test]
    fn changes_iter() {
        let doc = Rope::from("hello world!\ntest 123");
        let changes = vec![(6, 11, Some("void".into())), (12, 17, None)];
        let transaction = Transaction::change(&doc, changes.clone().into_iter());
        assert_eq!(transaction.changes_iter().collect::<Vec<_>>(), changes);
    }

    #[test]
    fn optimized_composition() {
        let mut state = State {
            doc: "".into(),
            selection: Selection::point(0),
        };
        let t1 = Transaction::insert(&state.doc, &state.selection, "h".into());
        t1.apply(&mut state.doc);
        state.selection = state.selection.clone().map(t1.changes());
        let t2 = Transaction::insert(&state.doc, &state.selection, "e".into());
        t2.apply(&mut state.doc);
        state.selection = state.selection.clone().map(t2.changes());
        let t3 = Transaction::insert(&state.doc, &state.selection, "l".into());
        t3.apply(&mut state.doc);
        state.selection = state.selection.clone().map(t3.changes());
        let t4 = Transaction::insert(&state.doc, &state.selection, "l".into());
        t4.apply(&mut state.doc);
        state.selection = state.selection.clone().map(t4.changes());
        let t5 = Transaction::insert(&state.doc, &state.selection, "o".into());
        t5.apply(&mut state.doc);
        assert_eq!(state.doc, Rope::from_str("hello"));

        let changes = t1
            .changes
            .clone()
            .compose(t2.changes)
            .compose(t3.changes)
            .compose(t4.changes)
            .compose(t5.changes);
        use Operation::*;
        assert_eq!(changes.changes, &[Insert("hello".into())]);
    }
}
