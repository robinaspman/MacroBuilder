//! mc-editor::selection — Multi-cursor selections (ported from helix-core/src/selection.rs)
//!
//! A selection consists of one or more Range values.
//! Each Range has an anchor and head position (char offsets).

use crate::Assoc;
use serde::{Deserialize, Serialize};
use smallvec::{smallvec, SmallVec};

/// A single selection range. Anchor + head, both char-offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub anchor: usize,
    pub head: usize,
    pub old_visual_position: Option<(u32, u32)>,
}

impl Range {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            old_visual_position: None,
        }
    }

    pub fn point(head: usize) -> Self {
        Self::new(head, head)
    }

    /// Start of the range (min of anchor, head).
    #[inline]
    pub fn from(&self) -> usize {
        std::cmp::min(self.anchor, self.head)
    }

    /// End of the range (max of anchor, head).
    #[inline]
    pub fn to(&self) -> usize {
        std::cmp::max(self.anchor, self.head)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.to() - self.from()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Returns the left-side cursor position.
    pub fn cursor(self) -> usize {
        std::cmp::min(self.anchor, self.head)
    }

    pub fn contains(&self, pos: usize) -> bool {
        self.from() <= pos && pos < self.to()
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.from() == other.from() || (self.to() > other.from() && other.to() > self.from())
    }

    pub fn contains_range(&self, other: &Self) -> bool {
        self.from() <= other.from() && self.to() >= other.to()
    }

    /// Merge two ranges into one encompassing both.
    pub fn merge(&self, other: Self) -> Self {
        if self.anchor > self.head && other.anchor > other.head {
            Range::new(
                std::cmp::max(self.anchor, other.anchor),
                std::cmp::min(self.head, other.head),
            )
        } else {
            Range::new(
                std::cmp::min(self.from(), other.from()),
                std::cmp::max(self.to(), other.to()),
            )
        }
    }

    /// Map a range through a set of changes.
    pub fn map(mut self, changes: &crate::ChangeSet) -> Self {
        if changes.is_empty() {
            return self;
        }
        use std::cmp::Ordering;
        let positions_to_map = match self.anchor.cmp(&self.head) {
            Ordering::Equal => [
                (&mut self.anchor, Assoc::AfterSticky),
                (&mut self.head, Assoc::AfterSticky),
            ],
            Ordering::Less => [
                (&mut self.anchor, Assoc::AfterSticky),
                (&mut self.head, Assoc::BeforeSticky),
            ],
            Ordering::Greater => [
                (&mut self.head, Assoc::AfterSticky),
                (&mut self.anchor, Assoc::BeforeSticky),
            ],
        };
        changes.update_positions(positions_to_map.into_iter());
        self.old_visual_position = None;
        self
    }
}

impl From<(usize, usize)> for Range {
    fn from((anchor, head): (usize, usize)) -> Self {
        Self::new(anchor, head)
    }
}

/// A selection of one or more ranges. Invariant: never empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    ranges: SmallVec<[Range; 1]>,
    primary_index: usize,
}

impl Selection {
    pub fn new(ranges: SmallVec<[Range; 1]>, primary_index: usize) -> Self {
        let mut safe_ranges = ranges;
        if safe_ranges.is_empty() {
            safe_ranges.push(Range::new(0, 0));
        }
        let safe_primary_index = primary_index.min(safe_ranges.len().saturating_sub(1));
        let selection = Self {
            ranges: safe_ranges,
            primary_index: safe_primary_index,
        };
        selection.normalize()
    }

    #[inline]
    pub fn primary(&self) -> Range {
        match self.ranges.get(self.primary_index).copied() {
            Some(range) => range,
            None => match self.ranges.first().copied() {
                Some(range) => range,
                None => Range::new(0, 0),
            },
        }
    }

    #[inline]
    pub fn primary_mut(&mut self) -> &mut Range {
        if self.ranges.is_empty() {
            self.ranges.push(Range::new(0, 0));
            self.primary_index = 0;
        } else if self.primary_index >= self.ranges.len() {
            self.primary_index = self.ranges.len().saturating_sub(1);
        }
        &mut self.ranges[self.primary_index]
    }

    pub fn into_single(self) -> Self {
        if self.ranges.len() == 1 {
            self
        } else {
            let range = self.primary();
            Self {
                ranges: smallvec![range],
                primary_index: 0,
            }
        }
    }

    pub fn push(mut self, range: Range) -> Self {
        self.ranges.push(range);
        self.set_primary_index(self.ranges().len().saturating_sub(1));
        self.normalize()
    }

    pub fn remove(mut self, index: usize) -> Self {
        if self.ranges.len() <= 1 || index >= self.ranges.len() {
            return self;
        }
        self.ranges.remove(index);
        if self.ranges.is_empty() {
            self.ranges.push(Range::new(0, 0));
            self.primary_index = 0;
        } else if index < self.primary_index || self.primary_index >= self.ranges.len() {
            self.primary_index = self.primary_index.saturating_sub(1).min(self.ranges.len() - 1);
        }
        self
    }

    pub fn replace(mut self, index: usize, range: Range) -> Self {
        if let Some(slot) = self.ranges.get_mut(index) {
            *slot = range;
        } else {
            self.ranges.push(range);
            self.primary_index = self.ranges.len().saturating_sub(1);
        }
        self.normalize()
    }

    /// Map selections over changes.
    pub fn map(self, changes: &crate::ChangeSet) -> Self {
        if changes.is_empty() {
            return self;
        }
        let mapped: SmallVec<[Range; 1]> = self.ranges.iter().map(|r| r.map(changes)).collect();
        Self::new(mapped, self.primary_index)
    }

    pub fn ranges(&self) -> &[Range] {
        &self.ranges
    }

    pub fn primary_index(&self) -> usize {
        self.primary_index
    }

    pub fn set_primary_index(&mut self, idx: usize) {
        if self.ranges.is_empty() {
            self.ranges.push(Range::new(0, 0));
            self.primary_index = 0;
        } else {
            self.primary_index = idx.min(self.ranges.len().saturating_sub(1));
        }
    }

    pub fn single(anchor: usize, head: usize) -> Self {
        Self {
            ranges: smallvec![Range::new(anchor, head)],
            primary_index: 0,
        }
    }

    pub fn point(pos: usize) -> Self {
        Self::single(pos, pos)
    }

    fn normalize(mut self) -> Self {
        if self.ranges.is_empty() {
            self.ranges.push(Range::new(0, 0));
            self.primary_index = 0;
            return self;
        }
        if self.primary_index >= self.ranges.len() {
            self.primary_index = self.ranges.len().saturating_sub(1);
        }
        if self.len() < 2 {
            return self;
        }
        let mut primary = self.primary();
        self.ranges.sort_unstable_by_key(Range::from);

        self.ranges.dedup_by(|curr_range, prev_range| {
            if prev_range.overlaps(curr_range) {
                let new_range = curr_range.merge(*prev_range);
                if prev_range == &primary || curr_range == &primary {
                    primary = new_range;
                }
                *prev_range = new_range;
                true
            } else {
                false
            }
        });

        self.primary_index = match self.ranges.iter().position(|&range| range == primary) {
            Some(index) => index,
            None => 0,
        };
        self
    }

    pub fn transform<F>(mut self, mut f: F) -> Self
    where
        F: FnMut(Range) -> Range,
    {
        for range in self.ranges.iter_mut() {
            *range = f(*range);
        }
        self.normalize()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Range> {
        self.ranges.iter()
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}

impl<'a> IntoIterator for &'a Selection {
    type Item = &'a Range;
    type IntoIter = std::slice::Iter<'a, Range>;

    fn into_iter(self) -> std::slice::Iter<'a, Range> {
        self.ranges().iter()
    }
}

impl IntoIterator for Selection {
    type Item = Range;
    type IntoIter = smallvec::IntoIter<[Range; 1]>;

    fn into_iter(self) -> smallvec::IntoIter<[Range; 1]> {
        self.ranges.into_iter()
    }
}

impl FromIterator<Range> for Selection {
    fn from_iter<T: IntoIterator<Item = Range>>(ranges: T) -> Self {
        Self::new(ranges.into_iter().collect(), 0)
    }
}

impl From<Range> for Selection {
    fn from(range: Range) -> Self {
        Self {
            ranges: smallvec![range],
            primary_index: 0,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    #[should_panic]
    fn test_new_empty() {
        drop(Selection::new(smallvec![], 0));
    }

    #[test]
    fn test_create_normalizes_and_merges() {
        let sel = Selection::new(
            smallvec![
                Range::new(10, 12),
                Range::new(6, 7),
                Range::new(4, 5),
                Range::new(3, 4),
                Range::new(0, 6),
                Range::new(7, 8),
                Range::new(9, 13),
                Range::new(13, 14),
            ],
            0,
        );

        let res = sel
            .ranges
            .iter()
            .map(|range| format!("{}/{}", range.anchor, range.head))
            .collect::<Vec<String>>()
            .join(",");
        assert_eq!(res, "0/6,6/7,7/8,9/13,13/14");
    }

    #[test]
    fn test_contains() {
        let range = Range::new(10, 12);
        assert!(!range.contains(9));
        assert!(range.contains(10));
        assert!(range.contains(11));
        assert!(!range.contains(12));
    }

    #[test]
    fn test_overlaps() {
        fn overlaps(a: (usize, usize), b: (usize, usize)) -> bool {
            Range::new(a.0, a.1).overlaps(&Range::new(b.0, b.1))
        }
        // Two non-zero-width ranges, no overlap.
        assert!(!overlaps((0, 3), (3, 6)));
        // Overlapping ranges.
        assert!(overlaps((0, 4), (3, 6)));
        // Zero-width and non-zero-width range, no overlap (shared edge).
        assert!(!overlaps((0, 3), (3, 3)));
        // Two zero-width ranges, overlap (same position).
        assert!(overlaps((1, 1), (1, 1)));
        // Two zero-width ranges, no overlap (different positions).
        assert!(!overlaps((0, 0), (1, 1)));
    }
}
