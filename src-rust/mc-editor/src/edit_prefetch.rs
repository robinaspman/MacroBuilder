//! LLM edit prediction prefetch system

use crate::Position;
use std::collections::VecDeque;
use std::time::Instant;

/// LLM edit prediction prefetch engine
pub struct EditPrefetcher {
    edit_history: VecDeque<(Position, u64)>,
    pending_predictions: Vec<PredictedEdit>,
    last_typing_event: Instant,
}

/// Predicted edit waiting for user confirmation
#[derive(Debug, Clone)]
pub struct PredictedEdit {
    pub start_position: Position,
    pub predicted_edit: String,
    pub confidence: f32,
    pub generated_at: Instant,
}

impl EditPrefetcher {
    pub fn new() -> Self {
        Self {
            edit_history: VecDeque::with_capacity(32),
            pending_predictions: Vec::with_capacity(4),
            last_typing_event: Instant::now(),
        }
    }

    /// Record user typing event
    pub fn record_typing(&mut self, pos: Position) {
        self.last_typing_event = Instant::now();
        self.edit_history.push_front((pos, 1));

        if self.edit_history.len() > 32 {
            self.edit_history.pop_back();
        }
    }

    /// Predict next edit location
    pub fn predict_next_edit(&self) -> Option<Position> {
        if self.edit_history.is_empty() {
            return None;
        }

        self.edit_history.front().map(|(last_pos, _)| *last_pos)
    }

    /// Add precomputed edit
    pub fn add_predicted_edit(&mut self, edit: PredictedEdit) {
        self.pending_predictions.push(edit);
    }

    /// Get pending edit matching user cursor position
    pub fn get_pending_edit(&self, pos: Position) -> Option<&PredictedEdit> {
        self.pending_predictions
            .iter()
            .find(|e| e.start_position == pos && e.confidence > 0.7)
    }
}

impl Default for EditPrefetcher {
    fn default() -> Self {
        Self::new()
    }
}
