//! mc-editor::scratch — Inline scratch buffer for notes/snippets

use crate::Buffer;

/// A scratch buffer for temporary notes.
pub struct ScratchBuffer {
    buffer: Buffer,
    persistent: bool,
}

impl ScratchBuffer {
    pub fn new() -> Self {
        Self::new_with_content("")
    }

    pub fn new_with_content(content: &str) -> Self {
        Self {
            buffer: Buffer::new(content),
            persistent: false,
        }
    }

    pub fn make_persistent(&mut self) {
        self.persistent = true;
    }

    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.buffer
    }

    pub fn content(&self) -> String {
        self.buffer.text()
    }

    pub fn set_content(&mut self, content: &str) {
        self.buffer = Buffer::new(content);
    }

    pub fn append(&mut self, text: &str) {
        self.buffer.insert(text);
    }

    pub fn clear(&mut self) {
        if !self.persistent {
            self.buffer = Buffer::new("");
        }
    }
}

impl Default for ScratchBuffer {
    fn default() -> Self {
        Self::new()
    }
}
