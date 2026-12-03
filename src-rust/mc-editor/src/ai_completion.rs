//! mc-editor::ai_completion — AI-powered completion
//!
//! Combines word-based completion with AI suggestions.
//! Ctrl+Space triggers AI completion, Tab accepts.

use crate::completion::{word_completions, CompletionItem, CompletionKind, CompletionState};
use ropey::RopeSlice;
use std::sync::Arc;

pub trait LlmProvider: Send + Sync {}

/// AI completion source.
#[derive(Debug, Clone, PartialEq)]
pub struct AiCompletion {
    pub label: String,
    pub detail: String,
    pub insert_text: String,
    pub confidence: f32, // 0.0 to 1.0
    pub source: AiCompletionSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiCompletionSource {
    Word,      // from buffer
    Lsp,       // from language server
    AiInline,  // from AI model
    AiSnippet, // AI-generated snippet
}

/// Combined completion engine — word + LSP + AI.
pub struct AiCompletionEngine {
    pub state: CompletionState,
    pub ai_suggestions: Vec<AiCompletion>,
    pub trigger_pos: usize,
    pub legacy_external_terminal_provider: Option<Arc<dyn LlmProvider>>,
}

impl AiCompletionEngine {
    pub fn new() -> Self {
        Self {
            state: CompletionState::new(),
            ai_suggestions: Vec::new(),
            trigger_pos: 0,
            legacy_external_terminal_provider: None,
        }
    }

    /// Attach a legacy_external_terminal LLM provider to this completion engine.
    pub fn with_legacy_external_terminal_provider(mut self, provider: Arc<dyn LlmProvider>) -> Self {
        self.legacy_external_terminal_provider = Some(provider);
        self
    }

    /// Set legacy_external_terminal LLM provider at runtime.
    pub fn set_legacy_external_terminal_provider(&mut self, provider: Arc<dyn LlmProvider>) {
        self.legacy_external_terminal_provider = Some(provider);
    }

    /// Trigger completions at cursor position.
    pub fn trigger(&mut self, text: RopeSlice, cursor: usize) {
        self.trigger_pos = cursor;

        // Get word-based completions
        let word_items = word_completions(text, cursor, 20);

        // Convert AI suggestions to completion items
        let ai_items: Vec<CompletionItem> = self
            .ai_suggestions
            .iter()
            .map(|ai| {
                CompletionItem {
                    label: ai.label.clone(),
                    detail: Some(format!("[AI] {}", ai.detail)),
                    kind: if ai.label.contains('(') {
                        CompletionKind::Function
                    } else {
                        CompletionKind::Snippet
                    },
                    insert_text: Some(ai.insert_text.clone()),
                    score: (ai.confidence * 100.0) as i64 + 50, // AI gets a boost
                }
            })
            .collect();

        // Merge and sort
        let mut all_items = word_items;
        all_items.extend(ai_items);
        all_items.sort_by(|a, b| b.score.cmp(&a.score));
        all_items.truncate(50);

        self.state.show(all_items, cursor);
    }

    /// Accept the selected completion.
    pub fn accept(&mut self) -> Option<String> {
        let text = self.state.selected_text()?.to_string();
        self.state.hide();
        Some(text)
    }

    /// Navigate completions.
    pub fn next(&mut self) {
        self.state.select_next();
    }
    pub fn prev(&mut self) {
        self.state.select_prev();
    }

    /// Dismiss completions.
    pub fn dismiss(&mut self) {
        self.state.hide();
        self.ai_suggestions.clear();
    }

    /// Check if completions are active.
    pub fn is_active(&self) -> bool {
        self.state.active
    }

    /// Get the selected completion label.
    pub fn selected_label(&self) -> Option<&str> {
        self.state.selected_item().map(|item| item.label.as_str())
    }

    /// Update AI suggestions (called when AI responds).
    pub fn update_ai_suggestions(&mut self, suggestions: Vec<AiCompletion>) {
        self.ai_suggestions = suggestions;
        // Re-trigger to include new AI items
        if self.state.active {
            // Items are already showing, AI items will be picked up on next trigger
        }
    }

    /// Generate a Lua request for Neovim LSP completions.
    pub fn nvim_completion_request(buf: u64, line: u64, col: u64) -> String {
        format!(
            r#"vim.lsp.buf_request({}, 'textDocument/completion', {{textDocument = vim.lsp.util.make_text_document_params({}), position = {{line = {}, character = {}}}}})"#,
            buf, buf, line, col
        )
    }
}

impl Default for AiCompletionEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_engine_trigger() {
        let text = Rope::from("hello world hello_there hello_world");
        let mut engine = AiCompletionEngine::new();
        engine.trigger(text.slice(..), 2); // cursor after "he"
        assert!(engine.is_active());
    }

    #[test]
    fn test_engine_accept() {
        let text = Rope::from("hello world hello_there");
        let mut engine = AiCompletionEngine::new();
        engine.trigger(text.slice(..), 2);
        let accepted = engine.accept();
        assert!(accepted.is_some());
        assert!(!engine.is_active());
    }

    #[test]
    fn test_engine_ai_suggestions() {
        let text = Rope::from("fn main() {\n  \n}");
        let mut engine = AiCompletionEngine::new();
        engine.update_ai_suggestions(vec![AiCompletion {
            label: "let x = 42;".into(),
            detail: "declare variable".into(),
            insert_text: "let x = 42;".into(),
            confidence: 0.9,
            source: AiCompletionSource::AiInline,
        }]);
        engine.trigger(text.slice(..), 15);
        assert!(engine.is_active());
    }
}
