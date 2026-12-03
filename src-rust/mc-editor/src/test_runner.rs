//! mc-editor::test_runner — Inline test runner with live results

use std::time::Instant;

/// Test result status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestStatus {
    Passed,
    Failed,
    Ignored,
    Error,
}

impl TestStatus {
    pub fn symbol(&self) -> &'static str {
        match self {
            Self::Passed => "✓",
            Self::Failed => "✗",
            Self::Ignored => "○",
            Self::Error => "!",
        }
    }

    pub fn color(&self) -> &'static str {
        match self {
            Self::Passed => "green",
            Self::Failed => "red",
            Self::Ignored => "yellow",
            Self::Error => "red",
        }
    }
}

/// A single test result.
#[derive(Debug, Clone)]
pub struct TestResult {
    pub name: String,
    pub status: TestStatus,
    pub duration_ms: u64,
    pub message: Option<String>,
    pub line: usize,
}

impl TestResult {
    pub fn passed(name: &str, line: usize, duration_ms: u64) -> Self {
        Self {
            name: name.to_string(),
            status: TestStatus::Passed,
            duration_ms,
            message: None,
            line,
        }
    }

    pub fn failed(name: &str, line: usize, message: &str) -> Self {
        Self {
            name: name.to_string(),
            status: TestStatus::Failed,
            duration_ms: 0,
            message: Some(message.to_string()),
            line,
        }
    }

    pub fn ignored(name: &str, line: usize) -> Self {
        Self {
            name: name.to_string(),
            status: TestStatus::Ignored,
            duration_ms: 0,
            message: None,
            line,
        }
    }
}

/// Test suite results.
#[derive(Debug, Clone)]
pub struct TestSuite {
    pub name: String,
    pub tests: Vec<TestResult>,
    pub duration_ms: u64,
}

impl TestSuite {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            tests: Vec::new(),
            duration_ms: 0,
        }
    }

    pub fn add(&mut self, result: TestResult) {
        self.tests.push(result);
    }

    pub fn passed(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == TestStatus::Passed)
            .count()
    }

    pub fn failed(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == TestStatus::Failed)
            .count()
    }

    pub fn ignored(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == TestStatus::Ignored)
            .count()
    }

    pub fn total(&self) -> usize {
        self.tests.len()
    }

    pub fn summary(&self) -> String {
        format!(
            "{} passed, {} failed, {} ignored (total: {})",
            self.passed(),
            self.failed(),
            self.ignored(),
            self.total()
        )
    }
}

/// Test runner for inline tests.
pub struct TestRunner {
    suites: Vec<TestSuite>,
    current: Option<TestSuite>,
}

impl TestRunner {
    pub fn new() -> Self {
        Self {
            suites: Vec::new(),
            current: None,
        }
    }

    pub fn start_suite(&mut self, name: &str) {
        self.current = Some(TestSuite::new(name));
    }

    pub fn run_test(
        &mut self,
        name: &str,
        line: usize,
        test_fn: impl FnOnce() -> Result<(), String>,
    ) {
        let start = Instant::now();
        let result = test_fn();
        let duration = start.elapsed().as_millis() as u64;

        let test_result = match result {
            Ok(_) => TestResult::passed(name, line, duration),
            Err(msg) => TestResult::failed(name, line, &msg),
        };

        if let Some(ref mut suite) = self.current {
            suite.add(test_result);
        }
    }

    pub fn end_suite(&mut self) -> Option<TestSuite> {
        if let Some(mut suite) = self.current.take() {
            suite.duration_ms = 0;
            self.suites.push(suite.clone());
            Some(suite)
        } else {
            None
        }
    }

    pub fn suites(&self) -> &[TestSuite] {
        &self.suites
    }

    pub fn total_passed(&self) -> usize {
        self.suites.iter().map(|s| s.passed()).sum()
    }

    pub fn total_failed(&self) -> usize {
        self.suites.iter().map(|s| s.failed()).sum()
    }

    pub fn summary(&self) -> String {
        format!(
            "Total: {} passed, {} failed",
            self.total_passed(),
            self.total_failed()
        )
    }

    pub fn clear(&mut self) {
        self.suites.clear();
        self.current = None;
    }
}

impl Default for TestRunner {
    fn default() -> Self {
        Self::new()
    }
}
