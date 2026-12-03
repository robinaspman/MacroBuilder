//! QuickInput (Command Palette / Search) with fuzzy matching.

use mc_commands::CommandRegistry;
use mc_editor::Theme;
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, List, ListItem, Paragraph},
};

pub struct QuickInput {
    pub visible: bool,
    pub query: String,
    pub prompt: Option<String>,
    pub results: Vec<QuickInputItem>,
    pub selected: usize,
}

pub struct QuickInputItem {
    pub label: String,
    pub description: String,
    pub score: i32,
}

impl Default for QuickInput {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickInput {
    pub fn new() -> Self {
        Self {
            visible: false,
            query: String::new(),
            prompt: None,
            results: Vec::new(),
            selected: 0,
        }
    }

    fn fuzzy_match(text: &str, pattern: &str) -> Option<i32> {
        let text_lower = text.to_lowercase();
        let pattern_lower = pattern.to_lowercase();
        let pattern_chars: Vec<char> = pattern_lower.chars().collect();

        let mut score = 0;
        let mut pi = 0;
        let mut prev_match_bonus = 0;

        for (i, c) in text_lower.char_indices() {
            if pi >= pattern_chars.len() {
                break;
            }
            if c == pattern_chars[pi] {
                score += 1 + prev_match_bonus;
                prev_match_bonus += 2;

                if i == 0
                    || text
                        .chars()
                        .nth(i - 1)
                        .map(|p| p == '.' || p == ':' || p == '/')
                        .unwrap_or(false)
                {
                    score += 5;
                }
                if pi == 0 {
                    score += 3;
                }
                pi += 1;
            } else {
                prev_match_bonus = 0;
            }
        }

        if pi == pattern_chars.len() {
            Some(score)
        } else {
            None
        }
    }

    pub fn update_completions(&mut self, registry: &CommandRegistry) {
        let cmds = registry.list();
        let q = &self.query;

        if q.is_empty() {
            self.results = cmds
                .iter()
                .map(|(id, desc)| QuickInputItem {
                    label: id.to_string(),
                    description: desc.to_string(),
                    score: 0,
                })
                .collect();
        } else {
            let mut matches: Vec<QuickInputItem> = cmds
                .iter()
                .filter_map(|(id, desc)| {
                    let score = Self::fuzzy_match(id, q).or_else(|| Self::fuzzy_match(desc, q));
                    score.map(|s| QuickInputItem {
                        label: id.to_string(),
                        description: desc.to_string(),
                        score: s,
                    })
                })
                .collect();

            matches.sort_by(|a, b| b.score.cmp(&a.score));
            matches.truncate(50);
            self.results = matches;
        }
        self.selected = 0;
    }

    pub fn select_prev(&mut self) {
        if self.selected > 0 {
            self.selected -= 1;
        }
    }
    pub fn select_next(&mut self) {
        if self.selected + 1 < self.results.len() {
            self.selected += 1;
        }
    }
    pub fn selected_id(&self) -> Option<&str> {
        self.results.get(self.selected).map(|r| r.label.as_str())
    }
    pub fn is_search(&self) -> bool {
        self.prompt.as_deref() == Some("/")
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let border_style = theme.get("ui.quickinput.border");

        // Input line
        let prompt_str = self.prompt.as_deref().unwrap_or("> ");
        let input_area = Rect::new(area.x + 1, area.y + 1, area.width - 2, 1);
        let input = Paragraph::new(format!("{}{}█", prompt_str, self.query))
            .style(theme.get("ui.quickinput.prompt"));
        frame.render_widget(input, input_area);

        // Results (only for command palette, not search)
        if !self.is_search() {
            let list_area = Rect::new(
                area.x + 1,
                area.y + 3,
                area.width - 2,
                area.height.saturating_sub(4),
            );
            let items: Vec<ListItem> = self
                .results
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let style = if i == self.selected {
                        theme.get("ui.quickinput.selected")
                    } else {
                        theme.get("ui.text")
                    };
                    ListItem::new(format!("  {} — {}", item.label, item.description)).style(style)
                })
                .collect();
            let list = List::new(items).highlight_symbol("> ");
            frame.render_widget(list, list_area);
        }

        let title = if self.is_search() {
            " Search "
        } else {
            " Command Palette "
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(border_style);
        frame.render_widget(block, area);
    }
}
