//! mc-editor::macros — Macro recording and replay (vim q/register/@)
//!
//! Record keystrokes into a register, replay them.
//! Supports nested macro protection.

use std::collections::HashMap;

/// A recorded macro — a sequence of key names.
#[derive(Debug, Clone)]
pub struct Macro {
    pub keys: Vec<String>,
}

impl Default for Macro {
    fn default() -> Self {
        Self::new()
    }
}

impl Macro {
    pub fn new() -> Self {
        Self { keys: Vec::new() }
    }

    pub fn push(&mut self, key: &str) {
        self.keys.push(key.to_string());
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Macro recorder and player.
pub struct MacroEngine {
    /// Named macros (register name → macro)
    macros: HashMap<char, Macro>,
    /// Currently recording (register name, partial macro)
    recording: Option<(char, Macro)>,
    /// Stack of replaying macros (to prevent recursion)
    replaying: Vec<char>,
}

impl MacroEngine {
    pub fn new() -> Self {
        Self {
            macros: HashMap::new(),
            recording: None,
            replaying: Vec::new(),
        }
    }

    /// Start recording into a register.
    pub fn start_recording(&mut self, register: char) {
        if self.recording.is_none() {
            self.recording = Some((register, Macro::new()));
        }
    }

    /// Stop recording and save the macro.
    pub fn stop_recording(&mut self) -> Option<char> {
        if let Some((register, macro_data)) = self.recording.take() {
            self.macros.insert(register, macro_data);
            Some(register)
        } else {
            None
        }
    }

    /// Record a key press.
    pub fn record_key(&mut self, key: &str) {
        if let Some((_, ref mut m)) = self.recording {
            // Protect against recursive recording
            if key != "q" || m.keys.last().map(|k| k.as_str()) != Some("q") {
                m.push(key);
            }
        }
    }

    /// Check if currently recording.
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Get the recording register.
    pub fn recording_register(&self) -> Option<char> {
        self.recording.as_ref().map(|(reg, _)| *reg)
    }

    /// Get a macro by register name.
    pub fn get(&self, register: char) -> Option<&Macro> {
        self.macros.get(&register)
    }

    /// Start replaying a macro. Returns the keys to replay.
    pub fn start_replay(&mut self, register: char) -> Option<Vec<String>> {
        // Prevent recursive replay
        if self.replaying.contains(&register) {
            return None;
        }
        let macro_data = self.macros.get(&register)?.clone();
        self.replaying.push(register);
        Some(macro_data.keys)
    }

    /// End replay.
    pub fn end_replay(&mut self) {
        self.replaying.pop();
    }

    /// Check if a macro is being replayed.
    pub fn is_replaying(&self) -> bool {
        !self.replaying.is_empty()
    }

    /// List all macros.
    pub fn list(&self) -> Vec<(char, usize)> {
        let mut result: Vec<_> = self.macros.iter().map(|(&reg, m)| (reg, m.len())).collect();
        result.sort_by_key(|(reg, _)| *reg);
        result
    }
}

impl Default for MacroEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_record_and_replay()  -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = MacroEngine::new();
        engine.start_recording('a');
        assert!(engine.is_recording());
        assert_eq!(engine.recording_register(), Some('a'));

        engine.record_key("i");
        engine.record_key("hello");
        engine.record_key("Esc");

        engine.stop_recording();
        assert!(!engine.is_recording());

        let keys = engine.start_replay('a')?;
        assert_eq!(keys, vec!["i", "hello", "Esc"]);
        engine.end_replay();
    
        Ok(())}

    #[test]
    fn test_prevent_recursive_replay()  -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = MacroEngine::new();
        engine.start_recording('a');
        engine.record_key("@a"); // tries to replay itself
        engine.stop_recording();

        // Should prevent recursive replay
        let result = engine.start_replay('a');
        assert!(result.is_some());

        // While replaying, should not replay same macro again
        let nested = engine.start_replay('a');
        assert!(nested.is_none());
    
        Ok(())}

    #[test]
    fn test_list_macros()  -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = MacroEngine::new();
        engine.start_recording('a');
        engine.record_key("dd");
        engine.stop_recording();

        engine.start_recording('b');
        engine.record_key("yy");
        engine.record_key("p");
        engine.stop_recording();

        let list = engine.list();
        assert_eq!(list.len(), 2);
        assert_eq!(*list.first().ok_or("missing first macro")?, ('a', 1));
        assert_eq!(*list.get(1).ok_or("missing second macro")?, ('b', 2));
    
        Ok(())}
}
