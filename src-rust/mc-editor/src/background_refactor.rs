//! Silent background refactoring engine

use crate::Buffer;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Silent background refactoring engine
pub struct BackgroundRefactorEngine {
    tx: mpsc::Sender<String>,
    last_edit: Instant,
    idle_threshold: Duration,
    active: bool,
}

impl BackgroundRefactorEngine {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<String>();

        // Background refactor worker
        thread::spawn(move || {
            while let Ok(_buffer_text) = rx.recv() {
                // Run silent lint, formatting, refactoring
                thread::sleep(Duration::from_millis(200));
            }
        });

        Self {
            tx,
            last_edit: Instant::now(),
            idle_threshold: Duration::from_millis(700),
            active: true,
        }
    }

    /// Notify engine of user edit activity
    pub fn notify_edit(&mut self) {
        self.last_edit = Instant::now();
    }

    /// Check if user is idle and trigger background refactor
    pub fn poll_idle(&mut self, buffer: &Buffer) {
        if !self.active {
            return;
        }

        if self.last_edit.elapsed() >= self.idle_threshold {
            if let Err(err) = self.tx.send(buffer.text()) {
                log::warn!("background refactor worker unavailable: {}", err);
                self.active = false;
            }
        }
    }

    /// Enable / disable background refactoring
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }
}

impl Default for BackgroundRefactorEngine {
    fn default() -> Self {
        Self::new()
    }
}
