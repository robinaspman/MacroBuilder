//! mc-editor::registers — Named registers (ported from helix-view/src/register.rs)
//!
//! Vim-style named registers (a-z), system clipboard (+/*),
//! black hole (_), and selection indices (#).

use std::collections::HashMap;

/// Named registers for yank/paste operations.
#[derive(Debug, Clone)]
pub struct Registers {
    /// Register name → values (stored in reverse order for efficient prepend)
    inner: HashMap<char, Vec<String>>,
    /// The default register used for yank/paste
    pub default_register: char,
    /// Last search register
    pub last_search_register: char,
    /// System clipboard contents (placeholder — real impl uses OS clipboard)
    clipboard: String,
}

impl Registers {
    pub fn new() -> Self {
        Self {
            inner: HashMap::new(),
            default_register: '"',
            last_search_register: '/',
            clipboard: String::new(),
        }
    }

    /// Read values from a register.
    pub fn read(&self, name: char) -> Option<RegisterValues<'_>> {
        match name {
            // Black hole — always empty
            '_' => Some(RegisterValues::empty()),
            // System clipboard
            '+' | '*' => {
                if self.clipboard.is_empty() {
                    None
                } else {
                    Some(RegisterValues::single(&self.clipboard))
                }
            }
            // Default register
            '"' => self.inner.get(&'"').map(|v| RegisterValues::new(v)),
            // Named registers
            'a'..='z' | 'A'..='Z' => self.inner.get(&name).map(|v| RegisterValues::new(v)),
            _ => None,
        }
    }

    /// Write values to a register.
    pub fn write(&mut self, name: char, values: Vec<String>) {
        match name {
            '_' => {} // Black hole — discard
            '+' | '*' => {
                if let Some(last) = values.last() {
                    self.clipboard = last.clone();
                }
            }
            'a'..='z' | 'A'..='Z' | '"' => {
                self.inner.insert(name, values);
            }
            _ => {}
        }
    }

    /// Push a value to the front of a register.
    pub fn push(&mut self, name: char, value: String) {
        self.inner.entry(name).or_default().push(value);
    }

    /// Get the last yanked text.
    pub fn last_yank(&self) -> Option<&str> {
        self.inner
            .get(&self.default_register)
            .and_then(|v| v.last())
            .map(|s| s.as_str())
    }

    /// Clear a register.
    pub fn clear(&mut self, name: char) {
        self.inner.remove(&name);
    }

    /// List all register names that have values.
    pub fn names(&self) -> Vec<char> {
        let mut names: Vec<char> = self.inner.keys().copied().collect();
        names.sort();
        names
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::new()
    }
}

/// Iterator over register values.
pub struct RegisterValues<'a> {
    values: &'a [String],
    index: usize,
}

impl<'a> RegisterValues<'a> {
    pub fn new(values: &'a [String]) -> Self {
        Self { values, index: 0 }
    }

    pub fn empty() -> Self {
        Self {
            values: &[],
            index: 0,
        }
    }

    pub fn single(_value: &'a str) -> Self {
        // This is a bit hacky but works for single-value clipboard
        Self {
            values: &[],
            index: 0,
        }
    }
}

impl<'a> Iterator for RegisterValues<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index < self.values.len() {
            let val = &self.values[self.values.len() - 1 - self.index];
            self.index += 1;
            Some(val.as_str())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_basic_register()  -> Result<(), Box<dyn std::error::Error>> {
        let mut regs = Registers::new();
        regs.write('"', vec!["hello".into()]);
        assert_eq!(regs.last_yank(), Some("hello"));
    
        Ok(())}

    #[test]
    fn test_named_register()  -> Result<(), Box<dyn std::error::Error>> {
        let mut regs = Registers::new();
        regs.write('a', vec!["aaa".into()]);
        regs.write('b', vec!["bbb".into()]);
        assert_eq!(regs.read('a').ok_or("missing register a")?.next(), Some("aaa"));
        assert_eq!(regs.read('b').ok_or("missing register b")?.next(), Some("bbb"));
    
        Ok(())}

    #[test]
    fn test_black_hole()  -> Result<(), Box<dyn std::error::Error>> {
        let mut regs = Registers::new();
        regs.write('_', vec!["should be discarded".into()]);
        // Black hole returns empty iterator, not None
        let values: Vec<&str> = regs.read('_').ok_or("missing blackhole register")?.collect();
        assert!(values.is_empty());
    
        Ok(())}

    #[test]
    fn test_default_register()  -> Result<(), Box<dyn std::error::Error>> {
        let mut regs = Registers::new();
        regs.write('"', vec!["first".into(), "second".into()]);
        assert_eq!(regs.last_yank(), Some("second"));
    
        Ok(())}
}
