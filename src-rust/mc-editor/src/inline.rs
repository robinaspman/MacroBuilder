//! mc-editor::inline — AI inline completion rendering
//!
//! Handles inline completion UI in the editor:
//! - Ghost text rendering below cursor
//! - Acceptance logic (Tab, Enter)
//! - Multiple suggestions cycling
//! - Streaming chunk rendering

use serde::{Deserialize, Serialize};

const MAX_INLINE_LABEL_CHARS: usize = 256;
const MAX_INLINE_DETAIL_CHARS: usize = 1_024;
const MAX_INLINE_MENU_ITEMS: usize = 256;

fn bounded_inline_text(input: &str, max_chars: usize) -> String {
    input
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\t'))
        .take(max_chars)
        .collect()
}

/// An inline completion suggestion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineSuggestion {
    /// The completion text to insert.
    pub text: String,
    /// Label shown in completion menu.
    pub label: String,
    /// Detail shown after label.
    pub detail: Option<String>,
    /// Source (lsp, ai, snippet).
    pub source: InlineSource,
    /// Confidence score (0.0 to 1.0).
    pub confidence: f32,
    /// The range this suggestion replaces.
    pub replace_range: Option<(usize, usize)>,
}

/// Source of the inline suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InlineSource {
    LSP,
    AI,
    Snippet,
    Word,
}

impl InlineSource {
    pub fn label(&self) -> &'static str {
        match self {
            InlineSource::LSP => "[LSP]",
            InlineSource::AI => "[AI]",
            InlineSource::Snippet => "[Snip]",
            InlineSource::Word => "[Word]",
        }
    }
}

/// State of inline completion UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InlineState {
    Hidden,
    Ghost,     // Showing ghost text
    Menu,      // Showing menu with multiple options
    Cycling,   // Cycling through options
    Accepting, // Accepting the current option
}

impl InlineState {
    pub fn is_visible(&self) -> bool {
        !matches!(self, InlineState::Hidden)
    }
}

/// Inline completion widget state.
#[derive(Debug, Clone)]
pub struct InlineCompletion {
    pub state: InlineState,
    pub cursor_range: (usize, usize), // (start, end) of word at cursor
    pub suggestions: Vec<InlineSuggestion>,
    pub selected_index: usize,
    pub ghost_text: Option<String>,
    pub accept_key: Option<char>,
}

impl InlineCompletion {
    pub fn new() -> Self {
        Self {
            state: InlineState::Hidden,
            cursor_range: (0, 0),
            suggestions: Vec::new(),
            selected_index: 0,
            ghost_text: None,
            accept_key: None,
        }
    }

    /// Start showing completions.
    pub fn show(&mut self, suggestions: Vec<InlineSuggestion>, at: (usize, usize)) {
        self.cursor_range = at;
        self.suggestions = suggestions;
        self.selected_index = 0;
        self.state = if self.suggestions.len() == 1 {
            InlineState::Ghost
        } else {
            InlineState::Menu
        };
        self.update_ghost_text();
    }

    /// Update ghost text from selected suggestion.
    fn update_ghost_text(&mut self) {
        self.ghost_text = self
            .suggestions
            .get(self.selected_index)
            .map(|s| s.text.clone());
    }

    /// Get the current suggestion.
    pub fn current(&self) -> Option<&InlineSuggestion> {
        self.suggestions.get(self.selected_index)
    }

    /// Cycle to next suggestion.
    pub fn next(&mut self) {
        if !self.suggestions.is_empty() {
            self.selected_index = (self.selected_index + 1) % self.suggestions.len();
            self.update_ghost_text();
        }
    }

    /// Cycle to previous suggestion.
    pub fn prev(&mut self) {
        if !self.suggestions.is_empty() {
            self.selected_index = if self.selected_index == 0 {
                self.suggestions.len() - 1
            } else {
                self.selected_index - 1
            };
            self.update_ghost_text();
        }
    }

    /// Accept the current suggestion.
    pub fn accept(&mut self) -> Option<String> {
        if let Some(suggestion) = self.current() {
            let text = suggestion.text.clone();
            self.hide();
            Some(text)
        } else {
            None
        }
    }

    /// Cancel completion.
    pub fn cancel(&mut self) {
        self.hide();
    }

    /// Hide the completion widget.
    fn hide(&mut self) {
        self.state = InlineState::Hidden;
        self.suggestions.clear();
        self.ghost_text = None;
        self.selected_index = 0;
    }

    /// Check if we have any suggestions.
    pub fn has_suggestions(&self) -> bool {
        !self.suggestions.is_empty()
    }

    /// Get ghost text for rendering.
    pub fn ghost_text(&self) -> Option<&str> {
        self.ghost_text.as_deref()
    }

    /// Check if in ghost mode (single suggestion).
    pub fn is_ghost(&self) -> bool {
        matches!(self.state, InlineState::Ghost)
    }

    /// Check if in menu mode (multiple suggestions).
    pub fn is_menu(&self) -> bool {
        matches!(self.state, InlineState::Menu | InlineState::Cycling)
    }
}

impl Default for InlineCompletion {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for InlineSuggestion {
    fn default() -> Self {
        Self {
            text: String::new(),
            label: String::new(),
            detail: None,
            source: InlineSource::AI,
            confidence: 0.0,
            replace_range: None,
        }
    }
}

/// Inline renderer — renders ghost text and dropdown.
pub struct InlineRenderer;

impl InlineRenderer {
    /// Render ghost text content.
    pub fn render_ghost(inline: &InlineCompletion, _y: usize, _x: usize) -> String {
        if let Some(text) = inline.ghost_text() {
            format!("󰞺 {}", text)
        } else {
            String::new()
        }
    }

    /// Render the completion menu.
    pub fn render_menu(inline: &InlineCompletion) -> Vec<(String, String)> {
        inline
            .suggestions
            .iter()
            .take(MAX_INLINE_MENU_ITEMS)
            .enumerate()
            .map(|(i, s)| {
                let prefix = if i == inline.selected_index {
                    "› "
                } else {
                    "  "
                };
                let label = format!("{}{} {}", prefix, s.source.label(), bounded_inline_text(&s.label, MAX_INLINE_LABEL_CHARS));
                let detail = match &s.detail {
                    Some(detail) => bounded_inline_text(detail, MAX_INLINE_DETAIL_CHARS),
                    None => String::from("[no detail]"),
                };
                (label, detail)
            })
            .collect()
    }

    /// Get completion background color.
    pub fn completion_bg(is_selected: bool) -> &'static str {
        if is_selected {
            "#3d59a1" // Blue when selected
        } else {
            "#1e1e2e" // Dark otherwise
        }
    }

    /// Get completion text color.
    pub fn completion_fg(is_selected: bool) -> &'static str {
        if is_selected {
            "#c0caf5" // Light when selected
        } else {
            "#cdd6f4" // Normal
        }
    }

    /// Get the range to replace when accepting.
    pub fn replace_range(inline: &InlineCompletion) -> Option<(usize, usize)> {
        inline.current().and_then(|s| s.replace_range)
    }
}

/// Streaming state for AI completions.
#[derive(Debug, Clone)]
pub struct StreamingCompletion {
    pub buffer: String,
    pub is_streaming: bool,
    pub started_at: Option<std::time::Instant>,
}

impl StreamingCompletion {
    pub fn new() -> Self {
        Self {
            buffer: String::new(),
            is_streaming: false,
            started_at: None,
        }
    }

    /// Start streaming a completion.
    pub fn start(&mut self) {
        self.buffer.clear();
        self.is_streaming = true;
        self.started_at = Some(std::time::Instant::now());
    }

    /// Append a chunk.
    pub fn append(&mut self, chunk: &str) {
        self.buffer.push_str(chunk);
    }

    /// Finish streaming.
    pub fn finish(&mut self) {
        self.is_streaming = false;
    }

    /// Get the completed text.
    pub fn text(&self) -> &str {
        &self.buffer
    }

    /// Check if a timeout occurred.
    pub fn is_timeout(&self, max: std::time::Duration) -> bool {
        self.started_at.map(|s| s.elapsed() > max).unwrap_or(false)
    }
}

impl Default for StreamingCompletion {
    fn default() -> Self {
        Self::new()
    }
}

/// Event types for inline completion.
#[derive(Debug, Clone)]
pub enum InlineEvent {
    /// Trigger completion at cursor.
    Triggered { at: (usize, usize), prefix: String },
    /// New suggestions arrived.
    SuggestionsReceived(Vec<InlineSuggestion>),
    /// Streaming chunk received.
    ChunkReceived(String),
    /// User accepted suggestion.
    Accepted { text: String },
    /// User cancelled.
    Cancelled,
    /// User cycled next.
    Next,
    /// User cycled prev.
    Prev,
    /// User moved selection.
    Select(usize),
    /// Completion dismissed (e.g., cursor moved).
    Dismissed,
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_inline_completion_new() {
        let inline = InlineCompletion::new();
        assert_eq!(inline.state, InlineState::Hidden);
        assert!(!inline.has_suggestions());
    }

    #[test]
    fn test_inline_completion_show() {
        let mut inline = InlineCompletion::new();
        inline.show(
            vec![InlineSuggestion {
                text: "println!".to_string(),
                label: "println!".to_string(),
                detail: Some("macro".to_string()),
                source: InlineSource::AI,
                confidence: 0.9,
                replace_range: Some((0, 0)),
            }],
            (0, 0),
        );
        assert!(inline.is_ghost());
        assert!(inline.has_suggestions());
    }

    #[test]
    fn test_inline_cycling() {
        let mut inline = InlineCompletion::new();
        inline.show(
            vec![
                InlineSuggestion::default(),
                InlineSuggestion::default(),
                InlineSuggestion::default(),
            ],
            (0, 0),
        );

        assert_eq!(inline.selected_index, 0);
        inline.next();
        assert_eq!(inline.selected_index, 1);
        inline.next();
        assert_eq!(inline.selected_index, 2);
        inline.next();
        assert_eq!(inline.selected_index, 0);
    }

    #[test]
    fn test_inline_accept() {
        let mut inline = InlineCompletion::new();
        inline.show(
            vec![InlineSuggestion {
                text: "accepted".to_string(),
                ..Default::default()
            }],
            (0, 0),
        );

        let accepted = inline.accept();
        assert_eq!(accepted, Some("accepted".to_string()));
        assert!(!inline.has_suggestions());
    }

    #[test]
    fn test_streaming() {
        let mut stream = StreamingCompletion::new();
        stream.start();
        assert!(stream.is_streaming);

        stream.append("Hello");
        stream.append(" ");
        stream.append("World");
        assert_eq!(stream.text(), "Hello World");

        stream.finish();
        assert!(!stream.is_streaming);
    }
}
