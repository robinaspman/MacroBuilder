//! Cursor intent tracking engine

use crate::Position;
use std::time::{Duration, Instant};

/// Detected cursor intent mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorIntent {
    Reading,
    Editing,
    Debugging,
    Searching,
    Navigating,
}

/// Cursor intent tracking engine
pub struct CursorIntentTracker {
    cursor_positions: Vec<(Position, Instant)>,
    last_intent: CursorIntent,
}

impl CursorIntentTracker {
    pub fn new() -> Self {
        Self {
            cursor_positions: Vec::with_capacity(64),
            last_intent: CursorIntent::Reading,
        }
    }

    /// Record cursor movement
    pub fn record_cursor_move(&mut self, new_pos: Position) {
        let now = Instant::now();
        self.cursor_positions.push((new_pos, now));

        let overflow = self.cursor_positions.len().saturating_sub(64);
        if overflow > 0 {
            self.cursor_positions.drain(0..overflow);
        }

        self.calculate_intent();
    }

    /// Calculate current user intent
    fn calculate_intent(&mut self) {
        if self.cursor_positions.len() < 2 {
            self.last_intent = CursorIntent::Reading;
            return;
        }

        let (Some(&(first_pos, first_time)), Some(&(last_pos, last_time))) =
            (self.cursor_positions.first(), self.cursor_positions.last())
        else {
            self.last_intent = CursorIntent::Reading;
            return;
        };

        let time_delta = last_time.duration_since(first_time);

        if last_pos == first_pos && time_delta > Duration::from_millis(1200) {
            self.last_intent = CursorIntent::Reading;
        } else if time_delta < Duration::from_millis(200) {
            self.last_intent = CursorIntent::Navigating;
        } else {
            self.last_intent = CursorIntent::Editing;
        }
    }

    /// Get current detected intent
    pub fn current_intent(&self) -> CursorIntent {
        self.last_intent
    }

    /// Check if user is reading
    pub fn is_reading(&self) -> bool {
        self.last_intent == CursorIntent::Reading
    }
}

impl Default for CursorIntentTracker {
    fn default() -> Self {
        Self::new()
    }
}
