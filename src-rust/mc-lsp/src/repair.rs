//! mc-repair — Closed-loop AI repair orchestration
//!
//! Implements the full repair cycle:
//! 1. Get diagnostics from LSP
//! 2. Send to AI for analysis
//! 3. Get repair suggestion
//! 4. Apply and verify
//! 5. Repeat until convergence or max retries

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Repair status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairStatus {
    Idle,
    Pending,
    Analyzing,
    Applying,
    Verifying,
    Converged,
    Failed,
    MaxRetries,
}

/// A diagnostic to repair.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepairTarget {
    pub range: (usize, usize), // (start, end) character positions
    pub message: String,
    pub severity: RepairSeverity,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairSeverity {
    Error,
    Warning,
    Info,
    Hint,
}

/// The repair orchestration state.
#[derive(Debug, Clone)]
pub struct RepairOrchestrator {
    pub status: RepairStatus,
    pub targets: Vec<RepairTarget>,
    pub current_index: usize,
    pub iteration: u32,
    pub max_iterations: u32,
    pub last_error: Option<String>,
    pub diagnostics_hash: u64,
}

impl Default for RepairOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

impl RepairOrchestrator {
    pub fn new() -> Self {
        Self {
            status: RepairStatus::Idle,
            targets: Vec::new(),
            current_index: 0,
            iteration: 0,
            max_iterations: 5,
            last_error: None,
            diagnostics_hash: 0,
        }
    }

    /// Start a repair cycle.
    pub fn start(&mut self, diagnostics: Vec<RepairTarget>) {
        self.targets = diagnostics;
        self.current_index = 0;
        self.iteration = 0;
        self.status = if self.targets.is_empty() {
            RepairStatus::Converged
        } else {
            RepairStatus::Pending
        };
    }

    /// Get current target.
    pub fn current_target(&self) -> Option<&RepairTarget> {
        self.targets.get(self.current_index)
    }

    /// Move to next target.
    pub fn next(&mut self) {
        self.current_index += 1;
        if self.current_index >= self.targets.len() {
            self.current_index = 0;
            self.iteration += 1;
        }
    }

    /// Check if repair is complete.
    pub fn is_complete(&self) -> bool {
        self.status == RepairStatus::Converged
            || self.status == RepairStatus::Failed
            || self.status == RepairStatus::MaxRetries
    }

    /// Mark as converged (no more errors).
    pub fn converge(&mut self) {
        self.status = RepairStatus::Converged;
        self.targets.clear();
    }

    /// Mark as failed.
    pub fn fail(&mut self, error: String) {
        self.status = RepairStatus::Failed;
        self.last_error = Some(error);
    }

    /// Check if we've exceeded max iterations.
    pub fn exceeded_max(&self) -> bool {
        self.iteration >= self.max_iterations
    }

    /// Update diagnostics and check for convergence.
    pub fn update_diagnostics(&mut self, new_diagnostics: &[RepairTarget]) -> bool {
        let old_count = self.targets.len();
        self.targets = new_diagnostics.to_vec();
        self.current_index = 0;

        // Check for convergence: no errors remaining
        let has_errors = self
            .targets
            .iter()
            .any(|d| d.severity == RepairSeverity::Error);

        if !has_errors && old_count == 0 {
            self.converge();
            true
        } else if self.exceeded_max() {
            self.status = RepairStatus::MaxRetries;
            false
        } else {
            false
        }
    }
}

/// LSP diagnostics to repair targets.
pub fn lsp_diagnostics_to_repair_targets(
    _uri: &str,
    diagnostics: &[serde_json::Value],
) -> Vec<RepairTarget> {
    diagnostics
        .iter()
        .filter_map(|diag| {
            let range = diag.get("range")?;
            let start = range.get("start")?;
            let end = range.get("end")?;

            let line = start.get("line")?.as_u64()? as usize;
            let start_col = start.get("character")?.as_u64()? as usize;
            let end_col = end.get("character")?.as_u64()? as usize;

            let message = diag.get("message")?.as_str()?.to_string();

            let severity = match diag.get("severity")?.as_u64()? {
                1 => RepairSeverity::Error,
                2 => RepairSeverity::Warning,
                3 => RepairSeverity::Info,
                _ => RepairSeverity::Hint,
            };

            Some(RepairTarget {
                range: (line * 1000 + start_col, line * 1000 + end_col),
                message,
                severity,
                source: "lsp".to_string(),
            })
        })
        .collect()
}

/// Repair result from AI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AIRepairResult {
    pub patch: String,
    pub explanation: String,
    pub confidence: f32,
    pub needs_user_confirmation: bool,
}

impl AIRepairResult {
    /// Apply a patch to content.
    /// Handles unified diff format or simple replacement text.
    pub fn apply(&self, content: &str) -> anyhow::Result<String> {
        if !(self.patch.contains("@@") && self.patch.contains("---") && self.patch.contains("+++"))
        {
            return Ok(self.patch.clone());
        }

        let mut output_lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        let patch_lines: Vec<&str> = self.patch.lines().collect();
        let mut i = 0usize;
        let mut line_offset: isize = 0;

        while i < patch_lines.len() {
            let line = patch_lines[i];
            if !line.starts_with("@@") {
                i += 1;
                continue;
            }

            let header = line;
            let old_start = parse_old_start_line(header)
                .ok_or_else(|| anyhow::anyhow!("invalid unified diff header: {}", header))?;
            let mut replace_at = old_start.saturating_sub(1) as isize + line_offset;
            if replace_at < 0 {
                replace_at = 0;
            }
            let mut remove_count = 0usize;
            let mut insert_lines: Vec<String> = Vec::new();

            i += 1;
            while i < patch_lines.len() && !patch_lines[i].starts_with("@@") {
                let hunk_line = patch_lines[i];
                if hunk_line.starts_with("--- ") || hunk_line.starts_with("+++ ") {
                    i += 1;
                    continue;
                }
                if hunk_line.strip_prefix('-').is_some() {
                    remove_count += 1;
                } else if let Some(rest) = hunk_line.strip_prefix('+') {
                    insert_lines.push(rest.to_string());
                } else if let Some(rest) = hunk_line.strip_prefix(' ') {
                    insert_lines.push(rest.to_string());
                } else if hunk_line.starts_with("\\ No newline at end of file") {
                    // ignore metadata
                } else {
                    insert_lines.push(hunk_line.to_string());
                }
                i += 1;
            }

            let start = replace_at as usize;
            let end = (start + remove_count).min(output_lines.len());
            if start > output_lines.len() {
                anyhow::bail!("hunk start out of bounds: {}", start);
            }
            output_lines.splice(start..end, insert_lines.clone());
            line_offset += insert_lines.len() as isize - remove_count as isize;
        }

        Ok(output_lines.join("\n"))
    }
}

fn parse_old_start_line(header: &str) -> Option<usize> {
    // @@ -12,3 +12,4 @@
    let mut parts = header.split_whitespace();
    let marker = parts.next()?; // @@
    if marker != "@@" {
        return None;
    }
    let old = parts.next()?; // -12,3
    let old = old.strip_prefix('-')?;
    let line = old.split(',').next()?.parse::<usize>().ok()?;
    Some(line)
}

/// Repair loop driver.
pub struct RepairLoop {
    orchestrator: RepairOrchestrator,
    started_at: Option<Instant>,
}

impl Default for RepairLoop {
    fn default() -> Self {
        Self::new()
    }
}

impl RepairLoop {
    pub fn new() -> Self {
        Self {
            orchestrator: RepairOrchestrator::new(),
            started_at: None,
        }
    }

    /// Start repair from diagnostics.
    pub fn start(&mut self, targets: Vec<RepairTarget>) {
        self.orchestrator.start(targets);
        self.started_at = Some(Instant::now());
    }

    /// Step the repair loop.
    pub fn step(&mut self) -> Option<RepairTarget> {
        if self.orchestrator.is_complete() {
            return None;
        }

        self.orchestrator.status = RepairStatus::Analyzing;
        self.orchestrator.current_target().cloned()
    }

    /// Apply repair result.
    pub fn apply_result(&mut self, _result: &AIRepairResult) {
        self.orchestrator.status = RepairStatus::Applying;
        self.orchestrator.next();
    }

    /// Verify after applying.
    pub fn verify(&mut self) {
        self.orchestrator.status = RepairStatus::Verifying;
    }

    /// Check timeout.
    pub fn is_timeout(&self, max: Duration) -> bool {
        self.started_at.map(|s| s.elapsed() > max).unwrap_or(false)
    }

    /// Get status.
    pub fn status(&self) -> RepairStatus {
        self.orchestrator.status
    }

    /// Get iteration count.
    pub fn iteration(&self) -> u32 {
        self.orchestrator.iteration
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_orchestrator_empty_start()  -> Result<(), Box<dyn std::error::Error>> {
        let mut orch = RepairOrchestrator::new();
        orch.start(vec![]);
        assert_eq!(orch.status, RepairStatus::Converged);
    
        Ok(())}

    #[test]
    fn test_orchestrator_max_retries()  -> Result<(), Box<dyn std::error::Error>> {
        let mut orch = RepairOrchestrator::new();
        orch.max_iterations = 2;
        orch.start(vec![RepairTarget {
            range: (0, 10),
            message: "error".into(),
            severity: RepairSeverity::Error,
            source: "test".into(),
        }]);

        for _ in 0..5 {
            orch.next();
        }

        assert!(orch.exceeded_max());
    
        Ok(())}

    #[test]
    fn test_apply_unified_diff_patch()  -> Result<(), Box<dyn std::error::Error>> {
        let result = AIRepairResult {
            patch: r#"--- a/main.rs
+++ b/main.rs
@@ -1,2 +1,2 @@
-fn main() {
+fn main() -> anyhow::Result<()> {
 println!("hi");
"#
            .to_string(),
            explanation: "test".to_string(),
            confidence: 0.9,
            needs_user_confirmation: false,
        };

        let original = "fn main() {\nprintln!(\"hi\");";
        let patched = result.apply(original)?;
        assert!(patched.contains("fn main() -> anyhow::Result<()> {"));
    
        Ok(())}

    #[test]
    fn test_repair_loop_deterministic_progression()  -> Result<(), Box<dyn std::error::Error>> {
        let mut loop_driver = RepairLoop::new();
        loop_driver.start(vec![RepairTarget {
            range: (0, 1),
            message: "x".to_string(),
            severity: RepairSeverity::Error,
            source: "test".to_string(),
        }]);

        let target = loop_driver.step();
        assert!(target.is_some());
        loop_driver.apply_result(&AIRepairResult {
            patch: "replacement".to_string(),
            explanation: "ok".to_string(),
            confidence: 0.5,
            needs_user_confirmation: false,
        });
        loop_driver.verify();
        assert_eq!(loop_driver.status(), RepairStatus::Verifying);
    
        Ok(())}
}
