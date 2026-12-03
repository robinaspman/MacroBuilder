//! mc-editor::view — View state (ported from helix-view/src/view.rs)
//!
//! Each view tracks scroll position, jump list, and cursor history.
//! The Tree manages multiple views as horizontal/vertical splits.

use crate::Selection;
use std::collections::VecDeque;

const JUMP_LIST_CAPACITY: usize = 30;

/// Unique identifier for a view.
pub type ViewId = usize;

/// A jump entry (position in a buffer).
pub type Jump = (ViewId, Selection);

/// Navigate back/forward through edit positions.
#[derive(Debug, Clone)]
pub struct JumpList {
    jumps: VecDeque<Jump>,
    current: usize,
}

impl JumpList {
    pub fn new(initial: Jump) -> Self {
        let mut jumps = VecDeque::with_capacity(JUMP_LIST_CAPACITY);
        jumps.push_back(initial);
        Self { jumps, current: 0 }
    }

    pub fn push(&mut self, jump: Jump) {
        self.jumps.truncate(self.current);
        if self.jumps.back() != Some(&jump) {
            while self.jumps.len() >= JUMP_LIST_CAPACITY {
                self.jumps.pop_front();
            }
            self.jumps.push_back(jump);
            self.current = self.jumps.len();
        }
    }

    pub fn forward(&mut self) -> Option<&Jump> {
        if self.current + 1 < self.jumps.len() {
            self.current += 1;
            self.jumps.get(self.current)
        } else {
            None
        }
    }

    pub fn backward(&mut self) -> Option<&Jump> {
        if let Some(current) = self.current.checked_sub(1) {
            self.current = current;
            self.jumps.get(self.current)
        } else {
            None
        }
    }
}

/// Scroll/viewport state for a view.
#[derive(Debug, Clone)]
#[derive(Default)]
pub struct ViewPosition {
    pub anchor: usize, // char index of the first visible character
    pub vertical_offset: usize,
    pub horizontal_offset: usize,
}


/// A view into a buffer. Tracks scroll position and jump history.
#[derive(Debug)]
pub struct View {
    pub id: ViewId,
    pub doc_id: usize,
    pub offset: ViewPosition,
    pub jumps: JumpList,
    pub last_accessed: std::time::Instant,
}

impl View {
    pub fn new(id: ViewId, doc_id: usize) -> Self {
        Self {
            id,
            doc_id,
            offset: ViewPosition::default(),
            jumps: JumpList::new((id, Selection::point(0))),
            last_accessed: std::time::Instant::now(),
        }
    }

    /// Ensure the cursor is visible in the viewport.
    pub fn ensure_cursor_in_view(&mut self, cursor: usize, line: usize, viewport_height: usize) {
        if line < self.offset.vertical_offset {
            self.offset.vertical_offset = line;
        } else if line >= self.offset.vertical_offset + viewport_height {
            self.offset.vertical_offset = line - viewport_height + 1;
        }
        self.offset.anchor = cursor;
    }

    /// Push current position to jump list.
    pub fn push_jump(&mut self, selection: Selection) {
        self.jumps.push((self.id, selection));
    }
}
