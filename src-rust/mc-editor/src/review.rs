//! mc-editor::review — AI-powered code review

const MAX_REVIEW_FILE_LEN: usize = 512;
const MAX_REVIEW_CONTENT_BYTES: usize = 512 * 1024;
const MAX_REVIEW_FINDINGS: usize = 512;
const MAX_REVIEW_MESSAGE_LEN: usize = 512;
const MAX_REVIEW_SUGGESTION_LEN: usize = 512;

fn bounded_review_text(value: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if out.len().saturating_add(ch.len_utf8()) > max {
            break;
        }
        if ch == '\n' || ch == '\r' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

fn bounded_review_file(value: &str) -> String {
    let compact = bounded_review_text(value, MAX_REVIEW_FILE_LEN);
    if compact.trim().is_empty() {
        "unknown-file".to_string()
    } else {
        compact
    }
}

fn bounded_review_message(value: impl Into<String>) -> String {
    bounded_review_text(&value.into(), MAX_REVIEW_MESSAGE_LEN)
}

fn bounded_review_suggestion(value: impl Into<String>) -> String {
    bounded_review_text(&value.into(), MAX_REVIEW_SUGGESTION_LEN)
}

fn bounded_review_content(value: &str) -> String {
    bounded_review_text(value, MAX_REVIEW_CONTENT_BYTES)
}

/// Severity level for review findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewSeverity {
    Error,
    Warning,
    Info,
    Hint,
}

impl ReviewSeverity {
    pub fn symbol(&self) -> &'static str {
        match self {
            Self::Error => "❌",
            Self::Warning => "⚠️",
            Self::Info => "ℹ️",
            Self::Hint => "💡",
        }
    }
}

/// A single review finding.
#[derive(Debug, Clone)]
pub struct ReviewFinding {
    pub severity: ReviewSeverity,
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub suggestion: Option<String>,
    pub category: ReviewCategory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewCategory {
    Performance,
    Security,
    Readability,
    Correctness,
    Style,
    Documentation,
}

impl ReviewCategory {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Performance => "Performance",
            Self::Security => "Security",
            Self::Readability => "Readability",
            Self::Correctness => "Correctness",
            Self::Style => "Style",
            Self::Documentation => "Documentation",
        }
    }
}

/// Review result for a file.
#[derive(Debug, Clone)]
pub struct ReviewResult {
    pub file: String,
    pub findings: Vec<ReviewFinding>,
    pub summary: String,
}

impl ReviewResult {
    pub fn new(file: &str) -> Self {
        Self {
            file: bounded_review_file(file),
            findings: Vec::new(),
            summary: String::new(),
        }
    }

    pub fn add(&mut self, finding: ReviewFinding) {
        if self.findings.len() >= MAX_REVIEW_FINDINGS {
            return;
        }
        let mut finding = finding;
        finding.message = bounded_review_message(finding.message);
        finding.suggestion = finding.suggestion.map(bounded_review_suggestion);
        self.findings.push(finding);
    }

    pub fn errors(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == ReviewSeverity::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == ReviewSeverity::Warning)
            .count()
    }

    pub fn infos(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == ReviewSeverity::Info)
            .count()
    }

    pub fn by_category(&self, category: ReviewCategory) -> Vec<&ReviewFinding> {
        self.findings
            .iter()
            .filter(|f| f.category == category)
            .collect()
    }

    pub fn by_severity(&self, severity: ReviewSeverity) -> Vec<&ReviewFinding> {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .collect()
    }

    pub fn summary_text(&self) -> String {
        format!(
            "{} errors, {} warnings, {} infos",
            self.errors(),
            self.warnings(),
            self.infos()
        )
    }
}

/// AI code review engine.
pub struct ReviewEngine {
    findings: Vec<ReviewResult>,
}

impl ReviewEngine {
    pub fn new() -> Self {
        Self {
            findings: Vec::new(),
        }
    }

    pub fn review(&mut self, file: &str, content: &str) -> ReviewResult {
        let mut result = ReviewResult::new(file);
        let bounded_content = bounded_review_content(content);

        // Basic static analysis
        for (i, line) in bounded_content.lines().enumerate() {
            if result.findings.len() >= MAX_REVIEW_FINDINGS {
                break;
            }
            let line_num = i + 1;

            // Check for TODO/FIXME
            if line.contains("TODO") || line.contains("FIXME") {
                result.add(ReviewFinding {
                    severity: ReviewSeverity::Info,
                    line: line_num,
                    col: line
                        .find("TODO")
                        .or_else(|| line.find("FIXME"))
                        .unwrap_or(0),
                    message: bounded_review_message("TODO/FIXME found"),
                    suggestion: None,
                    category: ReviewCategory::Documentation,
                });
            }

            // Check for unwrap() without expect
            if line.contains("unwrap()") && !line.contains("expect(") {
                result.add(ReviewFinding {
                    severity: ReviewSeverity::Warning,
                    line: line_num,
                    col: line.find("unwrap()").unwrap_or(0),
                    message: bounded_review_message("unwrap() without expect() may cause unclear panics"),
                    suggestion: Some(
                        bounded_review_suggestion("Prefer explicit error propagation with context instead of a crash helper"),
                    ),
                    category: ReviewCategory::Correctness,
                });
            }

            // Check for long lines
            if line.len() > 100 {
                result.add(ReviewFinding {
                    severity: ReviewSeverity::Hint,
                    line: line_num,
                    col: 100,
                    message: bounded_review_message(format!("Line too long ({} > 100 chars)", line.len())),
                    suggestion: Some(bounded_review_suggestion("Consider breaking into multiple lines")),
                    category: ReviewCategory::Readability,
                });
            }

            // Check for println! in production code
            if line.contains("println!") && !line.contains("debug") {
                result.add(ReviewFinding {
                    severity: ReviewSeverity::Warning,
                    line: line_num,
                    col: line.find("println!").unwrap_or(0),
                    message: bounded_review_message("println! in production code"),
                    suggestion: Some(bounded_review_suggestion("Use tracing or log macros instead")),
                    category: ReviewCategory::Style,
                });
            }

            // Check for unsafe without comment
            if line.contains("unsafe") && !line.contains("// SAFETY:") {
                result.add(ReviewFinding {
                    severity: ReviewSeverity::Warning,
                    line: line_num,
                    col: line.find("unsafe").unwrap_or(0),
                    message: bounded_review_message("unsafe block without safety comment"),
                    suggestion: Some(
                        bounded_review_suggestion("Add // SAFETY: comment explaining why this is safe"),
                    ),
                    category: ReviewCategory::Correctness,
                });
            }
        }

        result.summary = result.summary_text();
        self.findings.push(result.clone());
        result
    }

    pub fn results(&self) -> &[ReviewResult] {
        &self.findings
    }

    pub fn clear(&mut self) {
        self.findings.clear();
    }
}

impl Default for ReviewEngine {
    fn default() -> Self {
        Self::new()
    }
}
