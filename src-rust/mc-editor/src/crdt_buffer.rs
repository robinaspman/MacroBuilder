//! CRDT-ready buffer shim.
//!
//! Current implementation is an op-log-friendly text buffer that preserves
//! the API surface while external CRDT engines are wired.

use crate::Transaction;
use anyhow::Result;
use ropey::Rope;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// CRDT backed buffer with conflict-safe API surface.
pub struct CrdtBuffer {
    text: String,
    base_text: String,
    path: Option<PathBuf>,
    modified: bool,
    local_clock: u64,
    last_merge_conflicted: bool,
}

impl CrdtBuffer {
    /// Create new empty CRDT buffer.
    pub fn new() -> Self {
        Self {
            text: String::new(),
            base_text: String::new(),
            path: None,
            modified: false,
            local_clock: 0,
            last_merge_conflicted: false,
        }
    }

    /// Load buffer from previously saved payload.
    pub fn from_doc(data: String) -> Result<Self> {
        Ok(Self {
            text: data.clone(),
            base_text: data,
            path: None,
            modified: false,
            local_clock: 0,
            last_merge_conflicted: false,
        })
    }

    /// Insert text at position.
    pub fn insert(&mut self, pos: usize, text: &str) -> Result<()> {
        let idx = pos.min(self.text.len());
        self.text.insert_str(idx, text);
        self.mark_local_change();
        Ok(())
    }

    /// Delete text range.
    pub fn delete(&mut self, start: usize, end: usize) -> Result<()> {
        let s = start.min(self.text.len());
        let e = end.min(self.text.len());
        if s < e {
            self.text.replace_range(s..e, "");
            self.mark_local_change();
        }
        Ok(())
    }

    /// Replace text range.
    pub fn replace(&mut self, start: usize, end: usize, text: &str) -> Result<()> {
        let s = start.min(self.text.len());
        let e = end.min(self.text.len());
        if s <= e {
            self.text.replace_range(s..e, text);
            self.mark_local_change();
        }
        Ok(())
    }

    /// Apply editor transaction to CRDT surface.
    pub fn apply_transaction(&mut self, transaction: &Transaction) -> Result<()> {
        for (from, to, replacement) in transaction.changes().changes_iter() {
            if from == to {
                if let Some(text) = replacement {
                    self.insert(from, &text)?;
                }
            } else if let Some(text) = replacement {
                self.replace(from, to, &text)?;
            } else {
                self.delete(from, to)?;
            }
        }
        Ok(())
    }

    /// Get current buffer text as rope.
    pub fn to_rope(&self) -> Rope {
        Rope::from(self.text.as_str())
    }

    /// Get length of buffer in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Check if buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Get current document hash for synchronization.
    pub fn hash(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.text.hash(&mut hasher);
        hasher.finish()
    }

    /// Merge remote changes from another snapshot.
    pub fn merge(&mut self, other: &str) -> Result<()> {
        self.last_merge_conflicted = false;

        // Fast-path: no local unsynced changes, adopt remote snapshot.
        if !self.modified {
            if self.text != other {
                self.text = other.to_string();
            }
            self.base_text = other.to_string();
            return Ok(());
        }

        // Remote did not move beyond our known base.
        if other == self.base_text {
            return Ok(());
        }

        // Local and remote converged on the same content.
        if self.text == other {
            self.base_text = other.to_string();
            self.modified = false;
            return Ok(());
        }

        if self.text == self.base_text {
            self.text = other.to_string();
            self.base_text = other.to_string();
            self.modified = false;
            return Ok(());
        }

        let (merged, conflicted) = three_way_merge_lines(&self.base_text, &self.text, other);
        self.text = merged;
        self.base_text = other.to_string();
        self.modified = conflicted || self.text != self.base_text;
        self.last_merge_conflicted = conflicted;
        Ok(())
    }

    /// Serialize entire document to bytes.
    pub fn save(&self) -> Vec<u8> {
        self.text.as_bytes().to_vec()
    }

    /// Load document from serialized bytes.
    pub fn load(data: &[u8]) -> Result<Self> {
        let text = String::from_utf8(data.to_vec())?;
        Self::from_doc(text)
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    pub fn last_merge_conflicted(&self) -> bool {
        self.last_merge_conflicted
    }

    fn mark_local_change(&mut self) {
        self.modified = true;
        self.local_clock = self.local_clock.saturating_add(1);
    }
}

impl Default for CrdtBuffer {
    fn default() -> Self {
        Self::new()
    }
}

fn split_lines_preserve_last(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n').collect()
}

fn three_way_merge_lines(base: &str, local: &str, remote: &str) -> (String, bool) {
    let base_lines = split_lines_preserve_last(base);
    let local_lines = split_lines_preserve_last(local);
    let remote_lines = split_lines_preserve_last(remote);

    let max_len = base_lines
        .len()
        .max(local_lines.len())
        .max(remote_lines.len());
    let mut out = Vec::<String>::new();
    let mut conflicted = false;

    for idx in 0..max_len {
        let b = base_lines.get(idx).copied();
        let l = local_lines.get(idx).copied();
        let r = remote_lines.get(idx).copied();

        if l == r {
            if let Some(line) = l {
                out.push(line.to_string());
            }
            continue;
        }
        if l == b {
            if let Some(line) = r {
                out.push(line.to_string());
            }
            continue;
        }
        if r == b {
            if let Some(line) = l {
                out.push(line.to_string());
            }
            continue;
        }

        conflicted = true;
        out.push("<<<<<<< LOCAL".to_string());
        if let Some(line) = l {
            out.push(line.to_string());
        }
        out.push("=======".to_string());
        if let Some(line) = r {
            out.push(line.to_string());
        }
        out.push(">>>>>>> REMOTE".to_string());
    }

    (out.join("\n"), conflicted)
}

#[cfg(test)]
mod tests {
    use super::CrdtBuffer;

    #[test]
    fn merge_adopts_remote_when_local_clean()  -> Result<(), Box<dyn std::error::Error>> {
        let mut buf = CrdtBuffer::from_doc("hello".to_string())?;
        buf.merge("hello remote")?;
        assert_eq!(buf.to_rope().to_string(), "hello remote");
        assert!(!buf.last_merge_conflicted());
    
        Ok(())}

    #[test]
    fn merge_ignores_stale_remote_when_local_dirty()  -> Result<(), Box<dyn std::error::Error>> {
        let mut buf = CrdtBuffer::from_doc("base".to_string())?;
        buf.insert(4, "-local")?;
        buf.merge("base")?;
        assert_eq!(buf.to_rope().to_string(), "base-local");
        assert!(!buf.last_merge_conflicted());
    
        Ok(())}

    #[test]
    fn merge_marks_conflict_on_concurrent_edits()  -> Result<(), Box<dyn std::error::Error>> {
        let mut buf = CrdtBuffer::from_doc("line".to_string())?;
        buf.replace(0, 4, "local")?;
        buf.merge("remote")?;
        let text = buf.to_rope().to_string();
        assert!(text.contains("<<<<<<< LOCAL"));
        assert!(text.contains(">>>>>>> REMOTE"));
        assert!(buf.last_merge_conflicted());
    
        Ok(())}
}
