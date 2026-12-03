//! 6-layer composable syntax highlighting stack

use std::array;
use std::collections::HashMap;

/// Highlight layer priority order (bottom to top)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum HighlightLayer {
    Syntax = 0,
    Lsp = 1,
    Semantic = 2,
    Ai = 3,
    Diff = 4,
    User = 5,
}

impl HighlightLayer {
    pub const COUNT: usize = 6;

    pub fn iterator() -> impl Iterator<Item = HighlightLayer> {
        [
            HighlightLayer::Syntax,
            HighlightLayer::Lsp,
            HighlightLayer::Semantic,
            HighlightLayer::Ai,
            HighlightLayer::Diff,
            HighlightLayer::User,
        ]
        .iter()
        .copied()
    }
}

/// Single highlight entry
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightRange {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

impl HighlightRange {
    pub fn new(start_line: usize, start_col: usize, end_line: usize, end_col: usize) -> Self {
        Self {
            start_line,
            start_col,
            end_line,
            end_col,
        }
    }
}

/// Single highlight entry
#[derive(Debug, Clone)]
pub struct Highlight {
    pub range: HighlightRange,
    pub color: u32,
    pub opacity: f32,
    pub priority: u8,
    pub agent_id: Option<u64>,
    pub tint: Option<[f32; 3]>,
}

/// Stacked highlight compositor with 6 independent layers
pub struct HighlightStack {
    layers: [Vec<Highlight>; HighlightLayer::COUNT],
    ai_agent_lanes: HashMap<u64, [f32; 3]>,
}

impl HighlightStack {
    pub fn new() -> Self {
        Self {
            layers: array::from_fn(|_| Vec::new()),
            ai_agent_lanes: HashMap::new(),
        }
    }

    /// Add highlight to specific layer
    pub fn add(&mut self, layer: HighlightLayer, highlight: Highlight) {
        self.layers[layer as usize].push(highlight);
    }

    /// Register an AI lane tint for a specific agent ID.
    pub fn register_ai_lane(&mut self, agent_id: u64, tint: [f32; 3]) {
        self.ai_agent_lanes.insert(agent_id, tint);
    }

    /// Add an AI highlight automatically tinted by lane configuration.
    pub fn add_ai_agent_highlight(&mut self, agent_id: u64, mut highlight: Highlight) {
        highlight.agent_id = Some(agent_id);
        if highlight.tint.is_none() {
            highlight.tint = self.ai_agent_lanes.get(&agent_id).copied();
        }
        self.add(HighlightLayer::Ai, highlight);
    }

    /// Clear all highlights on a layer
    pub fn clear_layer(&mut self, layer: HighlightLayer) {
        self.layers[layer as usize].clear();
    }

    /// Get composited highlights for a given line
    pub fn highlights_for_line(&self, line: usize) -> Vec<&Highlight> {
        let mut result = Vec::new();

        for layer in HighlightLayer::iterator() {
            for highlight in &self.layers[layer as usize] {
                if highlight.range.start_line <= line && highlight.range.end_line >= line {
                    result.push(highlight);
                }
            }
        }

        result.sort_by_key(|h| h.priority);
        result
    }

    /// Clear all layers
    pub fn clear_all(&mut self) {
        for layer in self.layers.iter_mut() {
            layer.clear();
        }
    }

    pub fn clear_ai_lanes(&mut self) {
        self.ai_agent_lanes.clear();
    }

    /// Get layer by index
    pub fn layer(&self, layer: HighlightLayer) -> &[Highlight] {
        &self.layers[layer as usize]
    }

    /// Get mutable layer by index
    pub fn layer_mut(&mut self, layer: HighlightLayer) -> &mut Vec<Highlight> {
        &mut self.layers[layer as usize]
    }

    pub fn ai_lane_tint(&self, agent_id: u64) -> Option<[f32; 3]> {
        self.ai_agent_lanes.get(&agent_id).copied()
    }

    pub fn ai_lane_ids(&self) -> Vec<u64> {
        let mut ids = self.ai_agent_lanes.keys().copied().collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    }

    pub fn ai_lane_entries(&self) -> Vec<(u64, [f32; 3])> {
        let mut entries = self
            .ai_agent_lanes
            .iter()
            .map(|(id, tint)| (*id, *tint))
            .collect::<Vec<_>>();
        entries.sort_by_key(|(id, _)| *id);
        entries
    }
}

impl Default for HighlightStack {
    fn default() -> Self {
        Self::new()
    }
}
