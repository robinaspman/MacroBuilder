//! mc-editor::bookmarks — Color-coded bookmarks with categories

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BookmarkCategory {
    Bookmark,
    Todo,
    Fixme,
    Hack,
    Note,
}

impl BookmarkCategory {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Bookmark => "📌",
            Self::Todo => "TODO",
            Self::Fixme => "FIXME",
            Self::Hack => "HACK",
            Self::Note => "NOTE",
        }
    }

    pub fn from_label(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "todo" => Some(Self::Todo),
            "fixme" => Some(Self::Fixme),
            "hack" => Some(Self::Hack),
            "note" => Some(Self::Note),
            _ => Some(Self::Bookmark),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub line: usize,
    pub col: usize,
    pub label: String,
    pub category: BookmarkCategory,
    pub file: String,
}

impl Bookmark {
    pub fn new(
        line: usize,
        col: usize,
        label: String,
        category: BookmarkCategory,
        file: String,
    ) -> Self {
        Self {
            line,
            col,
            label,
            category,
            file,
        }
    }
}

pub struct Bookmarks {
    items: Vec<Bookmark>,
    by_category: HashMap<BookmarkCategory, Vec<usize>>,
}

impl Bookmarks {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            by_category: HashMap::new(),
        }
    }

    pub fn add(&mut self, bookmark: Bookmark) {
        let idx = self.items.len();
        let cat = bookmark.category;
        self.items.push(bookmark.clone());
        self.by_category.entry(cat).or_default().push(idx);
    }

    pub fn get(&self, category: BookmarkCategory) -> Vec<&Bookmark> {
        self.by_category
            .get(&category)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&i| self.items.get(i))
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    }

    pub fn all(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn at_line(&self, line: usize) -> Vec<&Bookmark> {
        self.items.iter().filter(|b| b.line == line).collect()
    }

    pub fn clear_line(&mut self, line: usize) {
        self.items.retain(|b| b.line != line);
        self.rebuild_index();
    }

    fn rebuild_index(&mut self) {
        self.by_category.clear();
        for (i, b) in self.items.iter().enumerate() {
            self.by_category.entry(b.category).or_default().push(i);
        }
    }

    pub fn next(&self, from: usize) -> Option<&Bookmark> {
        self.items.iter().find(|b| b.line > from)
    }

    pub fn prev(&self, from: usize) -> Option<&Bookmark> {
        self.items.iter().rev().find(|b| b.line < from)
    }
}

impl Default for Bookmarks {
    fn default() -> Self {
        Self::new()
    }
}
