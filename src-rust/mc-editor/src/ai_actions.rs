//! mc-editor::ai_actions — AI automation commands bound to vim keybindings
//!
//! These are the commands that AI agents (or humans) invoke via vim keys.
//! Each action produces a Transaction or state change.
//!
//! Keybinding map:
//!   <leader>a  → AI submenu
//!   <leader>aa → AI prompt (open prompt for current context)
//!   <leader>ar → AI repair current error
//!   <leader>af → AI fix function under cursor
//!   <leader>ac → AI complete (inline AI suggestion)
//!   <leader>ae → AI explain selection
//!   <leader>ad → AI diff (show AI proposed changes)
//!   <leader>ax → AI apply patch
//!   <leader>ag → AI generate (generate code from comment)
//!   <leader>at → AI transform (rewrite selection)
//!   <leader>as → AI select (smart select)
//!   <leader>ai → AI insert (AI inserts at cursor)
//!   <leader>ao → AI optimize selection
//!   <leader>aw → AI wrap (wrap selection in construct)
//!   <leader>au → AI undo last AI action
//!   <leader>al → AI log (show AI action history)

use crate::{Buffer, ChangeSet, Range, Selection, Transaction};

const MAX_AI_SELECTION_CHARS: usize = 65_536;
const MAX_AI_ACTION_LABEL_CHARS: usize = 96;
const MAX_AI_ACTION_LOG_ENTRIES: usize = 1_024;

fn bounded_clean_text(input: &str, max_chars: usize) -> String {
    input
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .take(max_chars)
        .collect()
}

fn bounded_selected_text(buffer: &Buffer) -> String {
    match buffer.selected_text() {
        Some(text) => bounded_clean_text(&text, MAX_AI_SELECTION_CHARS),
        None => String::from("[no selection]"),
    }
}

fn unix_seconds_string() -> String {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_secs().to_string(),
        Err(_) => String::from("clock-skew"),
    }
}
use ropey::RopeSlice;

/// An AI action that can be executed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AiAction {
    /// Open AI prompt with current context
    Prompt { context: AiContext },
    /// Repair current error at cursor
    RepairCurrentError,
    /// Fix the function under cursor
    FixFunction,
    /// AI inline completion at cursor
    Complete,
    /// Explain the current selection
    ExplainSelection,
    /// Show AI-proposed diff
    ShowDiff,
    /// Apply a patch
    ApplyPatch { patch: String },
    /// Generate code from comment/docstring
    GenerateFromComment,
    /// Transform/rewrite selection
    TransformSelection,
    /// Smart select (AI-enhanced)
    SmartSelect,
    /// AI inserts at cursor
    InsertAtCursor,
    /// Optimize selection (performance, readability)
    OptimizeSelection,
    /// Wrap selection in construct (try/catch, function, etc.)
    WrapInConstruct { construct: String },
    /// Undo last AI action
    UndoAiAction,
    /// Show AI action log
    ShowLog,
}

/// Context sent to AI for a prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct AiContext {
    pub file: String,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub selection: Option<String>,
    pub surrounding_lines: Vec<String>,
    pub diagnostics: Vec<AiDiagnostic>,
    pub language: String,
}

/// A diagnostic for AI context.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AiDiagnostic {
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub severity: AiDiagnosticSeverity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiDiagnosticSeverity {
    Error,
    Warning,
    Info,
    Hint,
}

/// Result of an AI action.
#[derive(Debug, Clone)]
pub struct AiActionResult {
    pub success: bool,
    pub message: String,
    pub transaction: Option<Transaction>,
    pub selection: Option<Selection>,
    pub notes: Vec<String>, // AI reasoning notes for the user
}

impl AiActionResult {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
            transaction: None,
            selection: None,
            notes: Vec::new(),
        }
    }

    pub fn with_transaction(mut self, txn: Transaction) -> Self {
        self.transaction = Some(txn);
        self
    }

    pub fn with_selection(mut self, sel: Selection) -> Self {
        self.selection = Some(sel);
        self
    }

    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }
}

/// AI action executor — processes AI actions against a buffer.
pub struct AiActionExecutor {
    pub action_log: Vec<(String, String)>, // (action, timestamp)
    pub last_transaction: Option<Transaction>,
}

impl AiActionExecutor {
    pub fn new() -> Self {
        Self {
            action_log: Vec::new(),
            last_transaction: None,
        }
    }

    /// Execute an AI action on a buffer.
    pub fn execute(&mut self, action: AiAction, buffer: &mut Buffer) -> AiActionResult {
        match action {
            AiAction::Prompt { context } => {
                self.log("prompt");
                AiActionResult::ok(format!("AI prompt opened for {}", context.file)).with_notes(
                    vec![
                        format!(
                            "Cursor: {}:{}",
                            context.cursor_line + 1,
                            context.cursor_col + 1
                        ),
                        format!("Language: {}", context.language),
                        format!("Diagnostics: {}", context.diagnostics.len()),
                    ],
                )
            }

            AiAction::RepairCurrentError => {
                self.log("repair_error");
                // Find diagnostic at cursor
                let cursor = buffer.selection.primary().cursor();
                let line = buffer.doc.char_to_line(cursor);
                // In real impl, would query LSP for diagnostics at this line
                AiActionResult::ok(format!("Repair requested at line {}", line + 1)).with_notes(
                    vec![
                        "AI will analyze the error and propose a fix".into(),
                        "Use <leader>ad to see the diff, <leader>ax to apply".into(),
                    ],
                )
            }

            AiAction::FixFunction => {
                self.log("fix_function");
                let cursor = buffer.selection.primary().cursor();
                let func_range = find_function_at_cursor(buffer.doc.slice(..), cursor);
                match func_range {
                    Some(range) => {
                        let func_text = buffer.doc.slice(range.from()..range.to()).to_string();
                        AiActionResult::ok("Function fix requested")
                            .with_selection(Selection::single(range.from(), range.to()))
                            .with_notes(vec![
                                format!("Function: {} chars", func_text.len()),
                                "AI will analyze and fix this function".into(),
                            ])
                    }
                    None => AiActionResult::ok("No function found at cursor"),
                }
            }

            AiAction::Complete => {
                self.log("ai_complete");
                AiActionResult::ok("AI completion requested at cursor")
            }

            AiAction::ExplainSelection => {
                self.log("explain_selection");
                let text = bounded_selected_text(buffer);
                AiActionResult::ok(format!("Explaining selection ({} chars)", text.len()))
                    .with_notes(vec!["AI will explain what this code does".into()])
            }

            AiAction::ShowDiff => {
                self.log("show_diff");
                AiActionResult::ok("Showing AI-proposed diff")
            }

            AiAction::ApplyPatch { patch } => {
                self.log("apply_patch");
                // Parse and apply unified diff
                match apply_patch_to_buffer(buffer, &patch) {
                    Ok(txn) => {
                        buffer.apply_transaction(&txn);
                        self.last_transaction = Some(txn.clone());
                        AiActionResult::ok("Patch applied").with_transaction(txn)
                    }
                    Err(e) => AiActionResult::ok(format!("Patch failed: {}", e)),
                }
            }

            AiAction::GenerateFromComment => {
                self.log("generate_from_comment");
                let cursor = buffer.selection.primary().cursor();
                let line_idx = buffer.doc.char_to_line(cursor);
                let line_text = buffer.doc.line(line_idx).to_string();

                if line_text.trim_start().starts_with("//")
                    || line_text.trim_start().starts_with("#")
                {
                    let comment = line_text
                        .trim()
                        .trim_start_matches("//")
                        .trim_start_matches('#')
                        .trim();
                    AiActionResult::ok(format!("Generating code from comment: \"{}\"", comment))
                        .with_notes(vec![
                            format!("AI will generate code for: {}", comment),
                            "The comment will be replaced with generated code".into(),
                        ])
                } else {
                    AiActionResult::ok(
                        "No comment found at cursor. Write a comment first, then use <leader>ag",
                    )
                }
            }

            AiAction::TransformSelection => {
                self.log("transform_selection");
                let text = bounded_selected_text(buffer);
                AiActionResult::ok(format!("Transform requested for {} chars", text.len()))
            }

            AiAction::SmartSelect => {
                self.log("smart_select");
                let cursor = buffer.selection.primary().cursor();
                let smart_range = smart_select(buffer.doc.slice(..), cursor);
                buffer.selection = Selection::single(smart_range.from(), smart_range.to());
                AiActionResult::ok("Smart selection").with_selection(buffer.selection.clone())
            }

            AiAction::InsertAtCursor => {
                self.log("ai_insert");
                AiActionResult::ok("AI insert at cursor")
            }

            AiAction::OptimizeSelection => {
                self.log("optimize_selection");
                let text = bounded_selected_text(buffer);
                AiActionResult::ok(format!("Optimize requested for {} chars", text.len()))
                    .with_notes(vec![
                        "AI will optimize for performance and readability".into()
                    ])
            }

            AiAction::WrapInConstruct { construct } => {
                self.log("wrap_in_construct");
                let sel = buffer.selection.primary();
                let txn = wrap_selection(buffer.doc.slice(..), &sel, &construct);
                buffer.apply_transaction(&txn);
                self.last_transaction = Some(txn.clone());
                AiActionResult::ok(format!("Wrapped in {}", construct)).with_transaction(txn)
            }

            AiAction::UndoAiAction => {
                self.log("undo_ai");
                if let Some(ref txn) = self.last_transaction {
                    let inverted = txn.invert(&buffer.doc);
                    buffer.apply_transaction(&inverted);
                    AiActionResult::ok("AI action undone")
                } else {
                    AiActionResult::ok("No AI action to undo")
                }
            }

            AiAction::ShowLog => {
                self.log("show_log");
                let log_text: Vec<String> = self
                    .action_log
                    .iter()
                    .map(|(action, ts)| format!("[{}] {}", ts, action))
                    .collect();
                AiActionResult::ok(format!("AI log: {} entries", self.action_log.len()))
                    .with_notes(log_text)
            }
        }
    }

    fn log(&mut self, action: &str) {
        let ts = unix_seconds_string();
        let action = bounded_clean_text(action, MAX_AI_ACTION_LABEL_CHARS);
        self.action_log.push((action, ts));
        if self.action_log.len() > MAX_AI_ACTION_LOG_ENTRIES {
            let excess = self.action_log.len().saturating_sub(MAX_AI_ACTION_LOG_ENTRIES);
            self.action_log.drain(0..excess);
        }
    }
}

impl Default for AiActionExecutor {
    fn default() -> Self {
        Self::new()
    }
}

/// Build AI context from buffer state.
pub fn build_ai_context(buffer: &Buffer, filename: &str, language: &str) -> AiContext {
    let cursor = buffer.selection.primary().cursor();
    let line = buffer.doc.char_to_line(cursor);
    let col = cursor - buffer.doc.line_to_char(line);

    let start = line.saturating_sub(5);
    let end = (line + 6).min(buffer.line_count());
    let surrounding: Vec<String> = (start..end).filter_map(|i| buffer.line_text(i)).collect();

    let selection = buffer.selected_text();

    AiContext {
        file: filename.to_string(),
        cursor_line: line,
        cursor_col: col,
        selection,
        surrounding_lines: surrounding,
        diagnostics: Vec::new(),
        language: language.to_string(),
    }
}

/// Find the function containing a cursor position.
fn find_function_at_cursor(text: RopeSlice, cursor: usize) -> Option<Range> {
    let cursor_line = text.char_to_line(cursor);

    // Search backward for "fn " or "function " or "def "
    let mut start_line = cursor_line;
    for i in (0..cursor_line).rev() {
        let line = text.line(i).to_string();
        let trimmed = line.trim_start();
        if trimmed.starts_with("fn ")
            || trimmed.starts_with("function ")
            || trimmed.starts_with("def ")
            || trimmed.starts_with("pub fn ")
        {
            start_line = i;
            break;
        }
    }

    // Find end: next empty line or function at same indentation
    let start_indent = text
        .line(start_line)
        .to_string()
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let mut end_line = start_line + 1;
    for i in (start_line + 1)..text.len_lines() {
        let line = text.line(i).to_string();
        if line.trim().is_empty() {
            // Check if next non-empty line is at same or less indent
            let mut next_indent = None;
            for j in (i + 1)..text.len_lines() {
                let nl = text.line(j).to_string();
                if !nl.trim().is_empty() {
                    next_indent = Some(nl.chars().take_while(|c| c.is_whitespace()).count());
                    break;
                }
            }
            if let Some(ni) = next_indent {
                if ni <= start_indent {
                    end_line = i;
                    break;
                }
            }
        }
    }

    let start = text.line_to_char(start_line);
    let end = if end_line < text.len_lines() {
        text.line_to_char(end_line)
    } else {
        text.len_chars()
    };

    if start < end {
        Some(Range::new(start, end))
    } else {
        None
    }
}

/// Smart select — expand selection to meaningful unit.
fn smart_select(text: RopeSlice, cursor: usize) -> Range {
    let cursor_line = text.char_to_line(cursor);

    // Try to select the current line first
    let line_start = text.line_to_char(cursor_line);
    let line_text = text.line(cursor_line).to_string();
    let line_end = line_start + line_text.trim_end().len();

    if cursor >= line_start && cursor <= line_end && line_text.trim().len() > 3 {
        return Range::new(line_start, line_end);
    }

    // Fallback: select word
    let mut word_start = cursor;
    let chars: Vec<char> = text.to_string().chars().collect();
    while word_start > 0
        && (chars[word_start - 1].is_alphanumeric() || chars[word_start - 1] == '_')
    {
        word_start -= 1;
    }
    let mut word_end = cursor;
    while word_end < chars.len() && (chars[word_end].is_alphanumeric() || chars[word_end] == '_') {
        word_end += 1;
    }

    Range::new(word_start, word_end)
}

/// Wrap selection in a construct.
fn wrap_selection(text: RopeSlice, range: &Range, construct: &str) -> Transaction {
    let (open, close) = match construct {
        "try" | "trycatch" => ("try {\n", "\n} catch (e) {\n  // handle error\n}"),
        "if" => ("if (", ") {\n\n}"),
        "for" => ("for (", ";;) {\n\n}"),
        "function" | "fn" => ("function() {\n", "\n}"),
        "match" => ("match ", " {\n  _ => { /* handle fallback */ },\n}"),
        "unsafe" => ("unsafe {\n", "\n}"),
        "(" | "parens" => ("(", ")"),
        "[" | "brackets" => ("[", "]"),
        "{" | "braces" => ("{", "}"),
        "\"" | "quotes" => ("\"", "\""),
        "'" | "single" => ("'", "'"),
        "`" | "backtick" => ("`", "`"),
        _ => ("", ""),
    };

    let rope = ropey::Rope::from(text.to_string());
    Transaction::change(
        &rope,
        vec![
            (range.from(), range.from(), Some(open.into())),
            (range.to(), range.to(), Some(close.into())),
        ]
        .into_iter(),
    )
}

/// Apply a unified diff patch to a buffer.
fn apply_patch_to_buffer(buffer: &mut Buffer, patch: &str) -> anyhow::Result<Transaction> {
    // Simplified patch parser — real impl would use a proper diff library
    let mut changes = ChangeSet::new(buffer.doc.slice(..));
    let mut pos = 0;

    for line in patch.lines() {
        if let Some(content) = line.strip_prefix('-') {
            // Delete line
            let text_str = buffer.doc.to_string();
            if let Some(idx) = text_str[pos..].find(content) {
                let start = pos + idx;
                let end = start + content.len();
                changes.retain(start - pos);
                changes.delete(end - start);
                pos = end;
            }
        } else if let Some(content) = line.strip_prefix('+') {
            // Insert line
            changes.retain(0);
            changes.insert(format!("{}\n", content));
        }
    }

    // Retain to end
    if pos < buffer.doc.len_chars() {
        changes.retain(buffer.doc.len_chars() - pos);
    }

    Ok(Transaction::from(changes))
}

/// Default AI keybinding descriptions.
pub fn ai_keybindings() -> Vec<(&'static str, &'static str)> {
    vec![
        ("<leader>a", "AI submenu"),
        ("<leader>aa", "AI prompt (open prompt for current context)"),
        ("<leader>ar", "AI repair current error"),
        ("<leader>af", "AI fix function under cursor"),
        ("<leader>ac", "AI complete (inline AI suggestion)"),
        ("<leader>ae", "AI explain selection"),
        ("<leader>ad", "AI diff (show AI proposed changes)"),
        ("<leader>ax", "AI apply patch"),
        ("<leader>ag", "AI generate (generate code from comment)"),
        ("<leader>at", "AI transform (rewrite selection)"),
        ("<leader>as", "AI smart select"),
        ("<leader>ai", "AI insert at cursor"),
        ("<leader>ao", "AI optimize selection"),
        ("<leader>aw", "AI wrap selection in construct"),
        ("<leader>au", "AI undo last AI action"),
        ("<leader>al", "AI log (show AI action history)"),
    ]
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Buffer;

    #[test]
    fn test_build_context() {
        let buf = Buffer::new("fn main() {\n  let x = 1;\n}");
        let ctx = build_ai_context(&buf, "main.rs", "rust");
        assert_eq!(ctx.file, "main.rs");
        assert_eq!(ctx.language, "rust");
    }

    #[test]
    fn test_smart_select() {
        let doc = ropey::Rope::from("hello world\nfn main() {}");
        let range = smart_select(doc.slice(..), 6); // cursor on 'w'
        assert!(range.from() < range.to());
    }

    #[test]
    fn test_wrap_construct() {
        let doc = ropey::Rope::from("let x = 42;");
        let range = Range::new(0, 11);
        let txn = wrap_selection(doc.slice(..), &range, "(");
        let mut new_doc = doc.clone();
        txn.apply(&mut new_doc);
        assert!(new_doc.to_string().contains("("));
        assert!(new_doc.to_string().contains(")"));
    }

    #[test]
    fn test_ai_action_prompt() {
        let mut buf = Buffer::new("fn main() {}");
        let mut executor = AiActionExecutor::new();
        let ctx = build_ai_context(&buf, "main.rs", "rust");
        let result = executor.execute(AiAction::Prompt { context: ctx }, &mut buf);
        assert!(result.success);
        assert!(!result.notes.is_empty());
    }

    #[test]
    fn test_ai_action_smart_select() {
        let mut buf = Buffer::new("hello world foo");
        buf.selection = Selection::point(2);
        let mut executor = AiActionExecutor::new();
        let result = executor.execute(AiAction::SmartSelect, &mut buf);
        assert!(result.success);
    }

    #[test]
    fn test_ai_action_generate_comment() {
        let mut buf = Buffer::new("// sort the list\nfn sort_list() {}");
        buf.selection = Selection::point(0);
        let mut executor = AiActionExecutor::new();
        let result = executor.execute(AiAction::GenerateFromComment, &mut buf);
        assert!(result.success);
    }

    #[test]
    fn test_keybindings_list() {
        let keys = ai_keybindings();
        assert!(keys.len() >= 16);
        assert!(keys.iter().any(|(k, _)| *k == "<leader>aa"));
    }

    #[test]
    fn test_action_log() {
        let mut buf = Buffer::new("test");
        let mut executor = AiActionExecutor::new();
        executor.execute(AiAction::SmartSelect, &mut buf);
        executor.execute(AiAction::ExplainSelection, &mut buf);
        assert_eq!(executor.action_log.len(), 2);
    }
}
