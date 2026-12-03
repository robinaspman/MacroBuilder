//! Incremental AST delta rendering system

use crate::Buffer;
use std::collections::HashSet;

const MAX_DELTA_LINES: usize = 20_000;
const MAX_DELTA_LINE_CHARS: usize = 8_192;

fn bounded_line_text(buffer: &Buffer, line_idx: usize) -> String {
    match buffer.line_text(line_idx) {
        Some(line) => line.chars().take(MAX_DELTA_LINE_CHARS).collect(),
        None => String::new(),
    }
}

#[derive(Debug, Clone)]
pub struct SyntaxNode {
    hash: u64,
    start_line: usize,
    end_line: usize,
}

impl SyntaxNode {
    pub fn hash(&self) -> u64 {
        self.hash
    }

    pub fn start_position(&self) -> TextPosition {
        TextPosition {
            line: self.start_line,
        }
    }

    pub fn end_position(&self) -> TextPosition {
        TextPosition {
            line: self.end_line,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TextPosition {
    pub line: usize,
}

/// Render delta tracking changed lines.
pub struct DeltaRenderer {
    last_rendered_lines: HashSet<usize>,
    damaged_lines: HashSet<usize>,
    frame_counter: u64,
}

impl DeltaRenderer {
    pub fn new() -> Self {
        Self {
            last_rendered_lines: HashSet::new(),
            damaged_lines: HashSet::new(),
            frame_counter: 0,
        }
    }

    /// Calculate render delta between old and new buffer state using line hashes.
    pub fn calculate_delta(&mut self, old_buffer: &Buffer, new_buffer: &Buffer) -> RenderDelta {
        let mut changed_nodes = Vec::new();
        let mut removed_nodes = Vec::new();
        let mut added_nodes = Vec::new();
        let mut new_line_set = HashSet::new();

        let max_lines = old_buffer.line_count().max(new_buffer.line_count()).min(MAX_DELTA_LINES);
        for line_idx in 0..max_lines {
            let old_line = bounded_line_text(old_buffer, line_idx);
            let new_line = bounded_line_text(new_buffer, line_idx);
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            use std::hash::{Hash, Hasher};
            (line_idx, &new_line).hash(&mut hasher);
            let line_hash = hasher.finish();
            new_line_set.insert(line_idx);

            if old_line != new_line || !self.last_rendered_lines.contains(&line_idx) {
                changed_nodes.push(SyntaxNode {
                    hash: line_hash,
                    start_line: line_idx,
                    end_line: line_idx,
                });
                added_nodes.push(SyntaxNode {
                    hash: line_hash,
                    start_line: line_idx,
                    end_line: line_idx,
                });
                self.damage_lines_for_node(&SyntaxNode {
                    hash: line_hash,
                    start_line: line_idx,
                    end_line: line_idx,
                });
            }
        }

        for old_line in self.last_rendered_lines.iter() {
            if !new_line_set.contains(old_line) {
                removed_nodes.push(*old_line as u64);
            }
        }

        self.last_rendered_lines = new_line_set;
        self.frame_counter += 1;

        RenderDelta {
            changed_nodes,
            removed_nodes,
            added_nodes,
            damaged_lines: std::mem::take(&mut self.damaged_lines),
            full_repaint_required: false,
        }
    }

    /// Mark lines covered by node as damaged
    fn damage_lines_for_node(&mut self, node: &SyntaxNode) {
        let start_line = node.start_position().line;
        let end_line = node.end_position().line;

        for line in start_line..=end_line {
            self.damaged_lines.insert(line);
        }
    }

    /// Invalidate entire buffer for full repaint
    pub fn invalidate_all(&mut self) {
        self.last_rendered_lines.clear();
        self.damaged_lines.clear();
    }

    /// Get damaged line range
    pub fn damaged_range(&self) -> Option<(usize, usize)> {
        if self.damaged_lines.is_empty() {
            return None;
        }

        let mut lines = self.damaged_lines.iter().copied();
        let first = match lines.next() {
            Some(line) => line,
            None => return None,
        };
        let (min, max) = lines.fold((first, first), |(min, max), line| {
            (min.min(line), max.max(line))
        });

        Some((min, max))
    }
}

/// Calculated render delta with only changed elements
#[derive(Debug, Clone)]
pub struct RenderDelta {
    pub changed_nodes: Vec<SyntaxNode>,
    pub removed_nodes: Vec<u64>,
    pub added_nodes: Vec<SyntaxNode>,
    pub damaged_lines: HashSet<usize>,
    pub full_repaint_required: bool,
}

impl Default for DeltaRenderer {
    fn default() -> Self {
        Self::new()
    }
}
