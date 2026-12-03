//! mc-editor::completion — Completion system
//!
//! Provides completion popup with fuzzy matching.
//! Works with LSP completions or word-based completions from the buffer.

use ropey::RopeSlice;

/// A completion item.
#[derive(Debug, Clone)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    pub kind: CompletionKind,
    pub insert_text: Option<String>,
    pub score: i64,
}

/// Completion item kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Function,
    Variable,
    Type,
    Keyword,
    Snippet,
    Module,
    Field,
    Method,
    Property,
    Constant,
    Text,
}

/// Completion state.
pub struct CompletionState {
    pub items: Vec<CompletionItem>,
    pub selected: usize,
    pub trigger_position: usize, // char offset where completion was triggered
    pub active: bool,
}

impl CompletionState {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            selected: 0,
            trigger_position: 0,
            active: false,
        }
    }

    /// Show completions at a position.
    pub fn show(&mut self, items: Vec<CompletionItem>, trigger_pos: usize) {
        self.items = items;
        self.selected = 0;
        self.trigger_position = trigger_pos;
        self.active = !self.items.is_empty();
    }

    /// Hide completions.
    pub fn hide(&mut self) {
        self.active = false;
        self.items.clear();
        self.selected = 0;
    }

    /// Select next item.
    pub fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.selected = (self.selected + 1) % self.items.len();
        }
    }

    /// Select previous item.
    pub fn select_prev(&mut self) {
        if !self.items.is_empty() {
            self.selected = if self.selected == 0 {
                self.items.len() - 1
            } else {
                self.selected - 1
            };
        }
    }

    /// Get the currently selected item.
    pub fn selected_item(&self) -> Option<&CompletionItem> {
        self.items.get(self.selected)
    }

    /// Get the text to insert for the selected item.
    pub fn selected_text(&self) -> Option<&str> {
        self.selected_item()
            .and_then(|item| item.insert_text.as_deref())
            .or_else(|| self.selected_item().map(|item| item.label.as_str()))
    }
}

impl Default for CompletionState {
    fn default() -> Self {
        Self::new()
    }
}

/// Word-based completion from buffer content.
pub fn word_completions(text: RopeSlice, cursor: usize, max_items: usize) -> Vec<CompletionItem> {
    let text_str = text.to_string();

    // Find the word being typed
    let chars: Vec<char> = text_str.chars().collect();
    let mut word_start = cursor.min(chars.len());
    while word_start > 0
        && (chars[word_start - 1].is_alphanumeric() || chars[word_start - 1] == '_')
    {
        word_start -= 1;
    }
    let prefix: String = chars[word_start..cursor.min(chars.len())].iter().collect();

    if prefix.is_empty() {
        return Vec::new();
    }

    // Collect all words in the buffer
    let mut words: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for word in text_str.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if !word.is_empty() && word.len() > 1 && word != prefix {
            *words.entry(word.to_string()).or_insert(0) += 1;
        }
    }

    // Filter and score
    let mut items: Vec<CompletionItem> = words
        .into_iter()
        .filter(|(w, _)| w.starts_with(&prefix) && w.len() > prefix.len())
        .map(|(label, count)| {
            let score = (count as i64) * 10 - (label.len() as i64);
            CompletionItem {
                label: label.clone(),
                detail: Some(format!("{} occurrences", count)),
                kind: CompletionKind::Text,
                insert_text: Some(label),
                score,
            }
        })
        .collect();

    // Sort by score (highest first)
    items.sort_by(|a, b| b.score.cmp(&a.score));
    items.truncate(max_items);
    items
}

/// Fuzzy match a query against a target. Returns a score (higher = better).
pub fn fuzzy_score(query: &str, target: &str) -> i64 {
    let query_lower = query.to_lowercase();
    let target_lower = target.to_lowercase();

    if target_lower.starts_with(&query_lower) {
        return 100 - (target.len() as i64 - query.len() as i64);
    }

    let mut score = 0i64;
    let mut qi = 0;
    let qchars: Vec<char> = query_lower.chars().collect();
    let tchars: Vec<char> = target_lower.chars().collect();

    for (ti, &tc) in tchars.iter().enumerate() {
        if qi < qchars.len() && tc == qchars[qi] {
            score += 10;
            // Bonus for consecutive matches
            if qi > 0 && ti > 0 && tchars[ti - 1] == qchars[qi - 1] {
                score += 5;
            }
            // Bonus for matching at word boundary
            if ti == 0
                || target.chars().nth(ti - 1) == Some('_')
                || target.chars().nth(ti - 1) == Some(' ')
            {
                score += 3;
            }
            qi += 1;
        }
    }

    if qi == qchars.len() {
        score
    } else {
        0
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_word_completions()  -> Result<(), Box<dyn std::error::Error>> {
        let text = Rope::from("hello world hello_there hello_world hello");
        let items = word_completions(text.slice(..), 2, 10); // cursor after "he"
        assert!(!items.is_empty());
        assert!(items.iter().any(|i| i.label.starts_with("hello")));
    
        Ok(())}

    #[test]
    fn test_completion_state()  -> Result<(), Box<dyn std::error::Error>> {
        let mut state = CompletionState::new();
        assert!(!state.active);

        state.show(
            vec![
                CompletionItem {
                    label: "foo".into(),
                    detail: None,
                    kind: CompletionKind::Function,
                    insert_text: None,
                    score: 0,
                },
                CompletionItem {
                    label: "bar".into(),
                    detail: None,
                    kind: CompletionKind::Variable,
                    insert_text: None,
                    score: 0,
                },
            ],
            0,
        );

        assert!(state.active);
        assert_eq!(state.selected_item().ok_or("missing selected item")?.label, "foo");

        state.select_next();
        assert_eq!(state.selected_item().ok_or("missing selected item")?.label, "bar");

        state.hide();
        assert!(!state.active);
    
        Ok(())}

    #[test]
    fn test_fuzzy_score()  -> Result<(), Box<dyn std::error::Error>> {
        assert!(fuzzy_score("fn", "function") > 0);
        assert!(fuzzy_score("fo", "foo") > fuzzy_score("fo", "barfoo"));
        assert_eq!(fuzzy_score("xyz", "abc"), 0);
    
        Ok(())}
}
