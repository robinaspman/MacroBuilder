//! mc-workbench::project_memory — Remembers recent projects

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;

use crate::safe_io::{read_text_bounded, write_text_atomic_bounded, MAX_SMALL_STATE_BYTES};

const MAX_RECENT: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMemory {
    recent: VecDeque<ProjectEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub path: PathBuf,
    pub last_opened: std::time::SystemTime,
    pub open_count: u32,
}

impl ProjectMemory {
    pub fn new() -> Self {
        Self {
            recent: VecDeque::new(),
        }
    }

    pub fn add(&mut self, path: PathBuf) {
        self.recent.retain(|e| e.path != path);

        if let Some(entry) = self.recent.front_mut() {
            if entry.path == path {
                entry.open_count += 1;
                entry.last_opened = std::time::SystemTime::now();
                return;
            }
        }

        self.recent.push_front(ProjectEntry {
            path,
            last_opened: std::time::SystemTime::now(),
            open_count: 1,
        });

        while self.recent.len() > MAX_RECENT {
            self.recent.pop_back();
        }
    }

    pub fn recent(&self) -> Vec<&ProjectEntry> {
        self.recent.iter().collect()
    }

    pub fn save(&self, path: &PathBuf) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(&self.recent)?;
        write_text_atomic_bounded(path, &json, MAX_SMALL_STATE_BYTES)
    }

    pub fn load(path: &PathBuf) -> std::io::Result<Self> {
        let contents = read_text_bounded(path, MAX_SMALL_STATE_BYTES)?;
        let recent: VecDeque<ProjectEntry> = serde_json::from_str(&contents)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        Ok(Self { recent })
    }
}

impl Default for ProjectMemory {
    fn default() -> Self {
        Self::new()
    }
}
