//! LLM native predictive cursor tracking

use crate::Selection;
use std::time::Instant;

/// Predictive cursor state for LLM stream alignment
pub struct PredictiveCursor {
    target_position: usize,
    predicted_position: usize,
    stream_offset: usize,
    last_update: Instant,
    confidence: f32,
    active: bool,
}

impl PredictiveCursor {
    pub fn new() -> Self {
        Self {
            target_position: 0,
            predicted_position: 0,
            stream_offset: 0,
            last_update: Instant::now(),
            confidence: 0.0,
            active: false,
        }
    }

    /// Start predictive tracking for incoming LLM stream
    pub fn start_tracking(&mut self, start_position: usize) {
        self.target_position = start_position;
        self.predicted_position = start_position;
        self.stream_offset = 0;
        self.active = true;
        self.confidence = 1.0;
        self.last_update = Instant::now();
    }

    /// Advance prediction with stream delta
    pub fn advance_prediction(&mut self, byte_length: usize) {
        if !self.active {
            return;
        }
        self.predicted_position += byte_length;
        self.stream_offset += byte_length;
        self.last_update = Instant::now();
    }

    /// Commit confirmed bytes from LLM output
    pub fn commit_bytes(&mut self, confirmed_length: usize) {
        if !self.active {
            return;
        }
        self.target_position += confirmed_length;
        self.confidence = 1.0
            - ((self.predicted_position - self.target_position) as f32 / 1000.0).clamp(0.0, 0.5);
    }

    /// Get predicted cursor position for rendering
    pub fn predicted_position(&self) -> Option<usize> {
        if self.active && self.confidence > 0.3 {
            Some(self.predicted_position)
        } else {
            None
        }
    }

    /// Stop predictive tracking
    pub fn stop_tracking(&mut self) {
        self.active = false;
        self.confidence = 0.0;
    }

    /// Apply predictive selection adjustment to buffer
    pub fn adjust_selection(&self, selection: &Selection) -> Selection {
        if let Some(predicted_pos) = self.predicted_position() {
            Selection::point(predicted_pos)
        } else {
            selection.clone()
        }
    }

    /// Check if tracking is active
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Get current confidence level 0.0 - 1.0
    pub fn confidence(&self) -> f32 {
        self.confidence
    }
}

impl Default for PredictiveCursor {
    fn default() -> Self {
        Self::new()
    }
}
