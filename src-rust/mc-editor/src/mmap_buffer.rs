//! Zero copy memory mapped file buffer

use anyhow::{Context, Result};
use memmap2::{Mmap, MmapOptions};
use ropey::Rope;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// Zero copy memory mapped file buffer
pub struct MmapBuffer {
    path: PathBuf,
    _file: File,
    mmap: Mmap,
    rope: Option<Rope>,
}

impl MmapBuffer {
    /// Open file as memory mapped buffer
    pub fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("Failed to open file: {}", path.display()))?;

        let mmap = unsafe {
            MmapOptions::new()
                .map(&file)
                .context("Failed to create memory mapping")?
        };

        Ok(Self {
            path: path.to_path_buf(),
            _file: file,
            mmap,
            rope: None,
        })
    }

    /// Get file contents as bytes
    pub fn as_bytes(&self) -> &[u8] {
        &self.mmap
    }

    /// Get file contents as str
    pub fn as_str(&self) -> Result<&str> {
        std::str::from_utf8(&self.mmap).context("File contains invalid UTF-8")
    }

    /// Build rope from mapped memory (zero copy if valid UTF-8)
    pub fn to_rope(&mut self) -> Result<Rope> {
        if let Some(ref rope) = self.rope {
            return Ok(rope.clone());
        }

        let s = self.as_str()?;
        let rope = Rope::from(s);
        self.rope = Some(rope.clone());

        Ok(rope)
    }

    /// Get length of mapped file
    pub fn len(&self) -> usize {
        self.mmap.len()
    }

    /// Check if file is empty
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get path of mapped file
    pub fn path(&self) -> &Path {
        &self.path
    }
}
