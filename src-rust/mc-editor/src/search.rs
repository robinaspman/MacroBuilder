//! mc-editor::search — Incremental regex search (ported from helix-core/src/search.rs)
//!
//! Forward/backward search with match highlighting.

use ropey::RopeSlice;

/// Search direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDirection {
    Forward,
    Backward,
}

/// A search match.
#[derive(Debug, Clone)]
pub struct SearchMatch {
    pub start: usize, // char offset
    pub end: usize,   // char offset
    pub line: usize,
}

/// Incremental search engine.
#[derive(Clone)]
pub struct SearchEngine {
    pub query: String,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub matches: Vec<SearchMatch>,
    pub current_match: usize,
    pub direction: SearchDirection,
}

impl SearchEngine {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            case_sensitive: false,
            use_regex: false,
            matches: Vec::new(),
            current_match: 0,
            direction: SearchDirection::Forward,
        }
    }

    /// Execute search and collect all matches.
    pub fn search(&mut self, text: RopeSlice) {
        self.matches.clear();
        self.current_match = 0;

        if self.query.is_empty() {
            return;
        }

        let text_str = text.to_string();

        if self.use_regex {
            if let Ok(re) = regex::Regex::new(&self.query) {
                for mat in re.find_iter(&text_str) {
                    let line = text.byte_to_line(mat.start());
                    self.matches.push(SearchMatch {
                        start: text.byte_to_char(mat.start()),
                        end: text.byte_to_char(mat.end()),
                        line,
                    });
                }
            }
        } else {
            let search_text = if self.case_sensitive {
                text_str.clone()
            } else {
                text_str.to_lowercase()
            };
            let query = if self.case_sensitive {
                self.query.clone()
            } else {
                self.query.to_lowercase()
            };

            let mut offset = 0;
            while let Some(pos) = search_text[offset..].find(&query) {
                let byte_start = offset + pos;
                let byte_end = byte_start + query.len();
                let char_start = text.byte_to_char(byte_start);
                let char_end = text.byte_to_char(byte_end);
                let line = text.byte_to_line(byte_start);
                self.matches.push(SearchMatch {
                    start: char_start,
                    end: char_end,
                    line,
                });
                offset = byte_start + 1;
            }
        }
    }

    /// Find the next match from a cursor position.
    pub fn find_next(&mut self, cursor: usize) -> Option<&SearchMatch> {
        if self.matches.is_empty() {
            return None;
        }

        // Find first match after cursor
        if let Some(idx) = self.matches.iter().position(|m| m.start >= cursor) {
            self.current_match = idx;
        } else {
            self.current_match = 0; // wrap around
        }
        self.matches.get(self.current_match)
    }

    /// Find the previous match from a cursor position.
    pub fn find_prev(&mut self, cursor: usize) -> Option<&SearchMatch> {
        if self.matches.is_empty() {
            return None;
        }

        if let Some(idx) = self.matches.iter().rposition(|m| m.start < cursor) {
            self.current_match = idx;
        } else {
            self.current_match = self.matches.len() - 1; // wrap around
        }
        self.matches.get(self.current_match)
    }

    /// Get the current match.
    pub fn current_match(&self) -> Option<&SearchMatch> {
        self.matches.get(self.current_match)
    }

    /// Total number of matches.
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// Clear the search.
    pub fn clear(&mut self) {
        self.query.clear();
        self.matches.clear();
        self.current_match = 0;
    }

    /// Set direction.
    pub fn set_direction(&mut self, dir: SearchDirection) {
        self.direction = dir;
    }
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_search_basic()  -> Result<(), Box<dyn std::error::Error>> {
        let text = Rope::from("hello world hello");
        let mut engine = SearchEngine::new();
        engine.query = "hello".into();
        engine.search(text.slice(..));
        assert_eq!(engine.match_count(), 2);
    
        Ok(())}

    #[test]
    fn test_search_case_insensitive()  -> Result<(), Box<dyn std::error::Error>> {
        let text = Rope::from("Hello HELLO hello");
        let mut engine = SearchEngine::new();
        engine.query = "hello".into();
        engine.case_sensitive = false;
        engine.search(text.slice(..));
        assert_eq!(engine.match_count(), 3);
    
        Ok(())}

    #[test]
    fn test_search_next_prev()  -> Result<(), Box<dyn std::error::Error>> {
        let text = Rope::from("aaa bbb aaa bbb");
        let mut engine = SearchEngine::new();
        engine.query = "aaa".into();
        engine.search(text.slice(..));

        let m = engine.find_next(0).ok_or("missing next match")?;
        assert_eq!(m.start, 0);

        let m = engine.find_next(4).ok_or("missing next match")?;
        assert_eq!(m.start, 8);

        let m = engine.find_prev(10).ok_or("missing previous match")?;
        assert_eq!(m.start, 8);
    
        Ok(())}

    #[test]
    fn test_search_regex()  -> Result<(), Box<dyn std::error::Error>> {
        let text = Rope::from("foo123 bar456 baz789");
        let mut engine = SearchEngine::new();
        engine.query = r"\d+".into();
        engine.use_regex = true;
        engine.search(text.slice(..));
        assert_eq!(engine.match_count(), 3);
    
        Ok(())}
}
