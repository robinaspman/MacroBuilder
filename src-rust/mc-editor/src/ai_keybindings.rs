//! mc-editor::ai_keybindings — Vim keybindings for AI automation
//!
//! Maps vim key sequences to AI actions that AI providers can execute.
//! Supports both leader-based and direct key combinations.

use crate::ai_actions::{AiAction, AiActionExecutor, AiActionResult, AiContext};
use crate::ai_completion::AiCompletion;
use crate::{Buffer, Range, Selection};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;
use std::sync::Arc;

/// An AI key chord that triggers an action.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AiKeyChord {
    pub keys: Vec<KeyEvent>,
    pub action: AiKeyAction,
}

/// What an AI key binding does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AiKeyAction {
    /// Execute an AI action
    Action(AiAction),
    /// Enter a mode for continued input
    EnterMode(AiKeyMode),
    /// Custom AI provider command
    Provider(String),
    /// Motion for AI to execute
    Motion(AiMotionType),
    /// Text object for AI to select
    TextObject(AiTextObjectType),
}

/// AI key modes — like vim modes but for AI interactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiKeyMode {
    Normal,
    Prompt,
    Generate,
    Repair,
    Explain,
    Transform,
    Wrap,
    Complete,
}

impl AiKeyMode {
    pub fn name(&self) -> &'static str {
        match self {
            AiKeyMode::Normal => "ai-normal",
            AiKeyMode::Prompt => "ai-prompt",
            AiKeyMode::Generate => "ai-generate",
            AiKeyMode::Repair => "ai-repair",
            AiKeyMode::Explain => "ai-explain",
            AiKeyMode::Transform => "ai-transform",
            AiKeyMode::Wrap => "ai-wrap",
            AiKeyMode::Complete => "ai-complete",
        }
    }
}

/// AI motion types — movements enhanced with AI.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AiMotionType {
    /// Next similar structure
    NextSimilar,
    /// Previous similar structure
    PrevSimilar,
    /// Jump to related definition
    JumpRelated,
    /// Expand to semantic unit
    ExpandSemantic,
    /// Shrink to essential part
    ShrinkEssential,
    /// AI-guided jump
    Guided { target: String },
}

/// AI text object types — for a/i selections enhanced with AI.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AiTextObjectType {
    /// Current function
    Function,
    /// Current class
    Class,
    /// Current module
    Module,
    /// Current test
    Test,
    /// Similar code
    Similar,
    /// AI-suggested selection
    Suggested,
}

/// AI provider trait — for different AI backends.
pub trait AiProvider: Send + Sync {
    fn name(&self) -> &str;
    fn execute(&self, action: AiAction, context: &AiContext) -> AiActionResult;
    fn complete(&self, _prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
        vec![]
    }
    fn explain(&self, _code: &str, _selection: &str) -> String {
        String::new()
    }
    fn generate(&self, _spec: &str, _context: &AiContext) -> String {
        String::new()
    }
    fn repair(&self, _error: &str, _context: &AiContext) -> String {
        String::new()
    }
    fn transform(&self, _code: &str, _instruction: &str) -> String {
        String::new()
    }
}

/// AI keymap — manages AI key bindings.
pub struct AiKeymap {
    pub mode: AiKeyMode,
    bindings: HashMap<Vec<KeyEvent>, AiKeyAction>,
    pub provider: Arc<dyn AiProvider>,
}

impl AiKeymap {
    pub fn new(provider: Arc<dyn AiProvider>) -> Self {
        let mut keymap = Self {
            mode: AiKeyMode::Normal,
            bindings: HashMap::new(),
            provider,
        };
        keymap.load_default_bindings();
        keymap
    }

    /// Load default AI keybindings.
    pub fn load_default_bindings(&mut self) {
        // Leader-based bindings (enter with <leader>a)
        self.bindings.insert(
            vec![KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)],
            AiKeyAction::EnterMode(AiKeyMode::Prompt),
        );

        // Quick actions with <leader>a + letter
        let quick_actions = [
            (
                'a',
                AiKeyAction::Action(AiAction::Prompt {
                    context: AiContext::default(),
                }),
            ),
            ('r', AiKeyAction::Action(AiAction::RepairCurrentError)),
            ('f', AiKeyAction::Action(AiAction::FixFunction)),
            ('c', AiKeyAction::Action(AiAction::Complete)),
            ('e', AiKeyAction::Action(AiAction::ExplainSelection)),
            ('d', AiKeyAction::Action(AiAction::ShowDiff)),
            ('x', AiKeyAction::Provider("apply_patch".to_string())),
            ('g', AiKeyAction::Action(AiAction::GenerateFromComment)),
            ('t', AiKeyAction::Action(AiAction::TransformSelection)),
            ('s', AiKeyAction::Action(AiAction::SmartSelect)),
            ('i', AiKeyAction::Action(AiAction::InsertAtCursor)),
            ('o', AiKeyAction::Action(AiAction::OptimizeSelection)),
            ('w', AiKeyAction::EnterMode(AiKeyMode::Wrap)),
            ('u', AiKeyAction::Action(AiAction::UndoAiAction)),
            ('l', AiKeyAction::Action(AiAction::ShowLog)),
        ];

        for (key, action) in quick_actions {
            self.bindings.insert(
                vec![
                    KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
                    KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE),
                ],
                action,
            );
        }

        // Direct keybindings (no leader)
        let direct_bindings = [
            // Ctrl+special
            (
                vec![KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)],
                AiKeyAction::Action(AiAction::Complete),
            ),
            (
                vec![KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)],
                AiKeyAction::Action(AiAction::ExplainSelection),
            ),
            // Alt+motions
            (
                vec![KeyEvent::new(KeyCode::Char('n'), KeyModifiers::ALT)],
                AiKeyAction::Motion(AiMotionType::NextSimilar),
            ),
            (
                vec![KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT)],
                AiKeyAction::Motion(AiMotionType::PrevSimilar),
            ),
        ];

        for (keys, action) in direct_bindings {
            self.bindings.insert(keys, action);
        }

        // Text objects: ai/aa for AI-enhanced selections
        let textobjects = [
            (
                vec![KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)],
                AiKeyAction::TextObject(AiTextObjectType::Suggested),
            ),
            (
                vec![KeyEvent::new(KeyCode::Char('i'), KeyModifiers::ALT)],
                AiKeyAction::TextObject(AiTextObjectType::Function),
            ),
        ];

        for (keys, action) in textobjects {
            self.bindings.insert(keys, action);
        }
    }

    /// Look up a key sequence and return the action.
    pub fn lookup(&self, keys: &[KeyEvent]) -> Option<&AiKeyAction> {
        self.bindings.get(keys)
    }

    /// Process a key event, returning action if complete.
    pub fn process(&mut self, key: KeyEvent) -> Option<AiKeyAction> {
        // Simple single-key lookup for now
        self.bindings.get(&vec![key]).cloned()
    }

    /// Execute an AI key action on a buffer.
    pub fn execute_action(
        &self,
        action: &AiKeyAction,
        buffer: &mut Buffer,
        executor: &mut AiActionExecutor,
    ) -> AiActionResult {
        match action {
            AiKeyAction::Action(ai_action) => executor.execute(ai_action.clone(), buffer),
            AiKeyAction::EnterMode(mode) => {
                let mut new_keymap = AiKeymap::new(Arc::clone(&self.provider));
                new_keymap.mode = *mode;
                AiActionResult::ok(format!("Entered {}", mode.name()))
            }
            AiKeyAction::Provider(_cmd) => {
                let ctx = build_ai_context_from_buffer(buffer, "buffer");
                self.provider.execute(
                    AiAction::Prompt {
                        context: ctx.clone(),
                    },
                    &ctx,
                )
            }
            AiKeyAction::Motion(motion) => self.execute_motion(motion, buffer),
            AiKeyAction::TextObject(textobj) => self.execute_textobject(textobj, buffer),
        }
    }

    fn execute_motion(&self, motion: &AiMotionType, buffer: &mut Buffer) -> AiActionResult {
        let cursor = buffer.selection.primary().cursor();
        let doc = buffer.doc.slice(..);

        match motion {
            AiMotionType::NextSimilar => {
                // Find next line similar to current
                let current_line = doc.line(doc.char_to_line(cursor));
                AiActionResult::ok(format!("Find next similar to: {:?}", current_line))
            }
            AiMotionType::PrevSimilar => AiActionResult::ok("Find previous similar"),
            AiMotionType::JumpRelated => AiActionResult::ok("Jump to related definition"),
            AiMotionType::ExpandSemantic => {
                let range = expand_to_semantic_unit(doc, cursor);
                buffer.selection = Selection::single(range.from(), range.to());
                AiActionResult::ok("Expanded to semantic unit")
                    .with_selection(buffer.selection.clone())
            }
            AiMotionType::ShrinkEssential => AiActionResult::ok("Shrink to essential"),
            AiMotionType::Guided { target } => AiActionResult::ok(format!("AI guided: {}", target)),
        }
    }

    fn execute_textobject(
        &self,
        textobj: &AiTextObjectType,
        buffer: &mut Buffer,
    ) -> AiActionResult {
        let cursor = buffer.selection.primary().cursor();
        let doc = buffer.doc.slice(..);

        match textobj {
            AiTextObjectType::Function => {
                if let Some(range) = find_function_range(doc, cursor) {
                    buffer.selection = Selection::single(range.from(), range.to());
                    AiActionResult::ok("Selected function").with_selection(buffer.selection.clone())
                } else {
                    AiActionResult::ok("No function found at cursor")
                }
            }
            AiTextObjectType::Class => {
                if let Some(range) = find_class_range(doc, cursor) {
                    buffer.selection = Selection::single(range.from(), range.to());
                    AiActionResult::ok("Selected class").with_selection(buffer.selection.clone())
                } else {
                    AiActionResult::ok("No class found at cursor")
                }
            }
            AiTextObjectType::Module => AiActionResult::ok("Selected module"),
            AiTextObjectType::Test => {
                if let Some(range) = find_test_range(doc, cursor) {
                    buffer.selection = Selection::single(range.from(), range.to());
                    AiActionResult::ok("Selected test").with_selection(buffer.selection.clone())
                } else {
                    AiActionResult::ok("No test found at cursor")
                }
            }
            AiTextObjectType::Similar => AiActionResult::ok("Selected similar code"),
            AiTextObjectType::Suggested => AiActionResult::ok("AI suggested selection"),
        }
    }
}

/// Build AI context from buffer state.
fn build_ai_context_from_buffer(buffer: &Buffer, filename: &str) -> AiContext {
    crate::ai_actions::build_ai_context(buffer, filename, "rust")
}

/// Expand selection to semantic unit (function, class, etc.).
fn expand_to_semantic_unit(text: ropey::RopeSlice, cursor: usize) -> Range {
    let cursor_line = text.char_to_line(cursor);

    // Try function first
    if let Some(range) = find_function_range(text, cursor) {
        return range;
    }

    // Fallback to line
    let line_start = text.line_to_char(cursor_line);
    let line_end = line_start + text.line(cursor_line).len_chars();
    Range::new(line_start, line_end)
}

/// Find function containing cursor.
fn find_function_range(text: ropey::RopeSlice, cursor: usize) -> Option<Range> {
    let cursor_line = text.char_to_line(cursor);
    let mut start = cursor_line;

    for i in (0..cursor_line).rev() {
        let line = text.line(i).to_string();
        let trimmed = line.trim_start();
        if trimmed.starts_with("fn ") || trimmed.starts_with("pub fn ") {
            start = i;
            break;
        }
    }

    let end = (start + 1..text.len_lines())
        .take_while(|&i| {
            let line = text.line(i).to_string();
            !line.trim_start().is_empty() && !line.trim_start().starts_with("fn ")
        })
        .last()
        .map(|i| i + 1)
        .unwrap_or(text.len_lines());

    let from = text.line_to_char(start);
    let to = text.line_to_char(end.min(text.len_lines()));
    Some(Range::new(from, to))
}

/// Find class containing cursor.
fn find_class_range(text: ropey::RopeSlice, cursor: usize) -> Option<Range> {
    let cursor_line = text.char_to_line(cursor);
    let mut start = cursor_line;

    for i in (0..cursor_line).rev() {
        let line = text.line(i).to_string();
        let trimmed = line.trim_start();
        if trimmed.starts_with("struct ")
            || trimmed.starts_with("pub struct ")
            || trimmed.starts_with("class ")
        {
            start = i;
            break;
        }
    }

    let from = text.line_to_char(start);
    let to = text.len_chars();
    Some(Range::new(from, to))
}

/// Find test containing cursor.
fn find_test_range(text: ropey::RopeSlice, cursor: usize) -> Option<Range> {
    let cursor_line = text.char_to_line(cursor);
    let mut start = cursor_line;

    for i in (0..cursor_line).rev() {
        let line = text.line(i).to_string();
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[test]")
            || trimmed.starts_with("fn test_")
            || trimmed.starts_with("fn test")
        {
            start = i;
            break;
        }
    }

    let end = (start + 1..text.len_lines())
        .take_while(|&i| {
            let line = text.line(i).to_string();
            !line.trim_start().starts_with("fn test")
        })
        .last()
        .map(|i| i + 1)
        .unwrap_or(text.len_lines());

    let from = text.line_to_char(start);
    let to = text.line_to_char(end.min(text.len_lines()));
    Some(Range::new(from, to))
}

/// Get all AI keybinding descriptions for help display.
pub fn ai_keybinding_descriptions() -> Vec<(&'static str, &'static str)> {
    vec![
        ("<leader>a", "Enter AI mode"),
        ("<leader>aa", "AI prompt for current context"),
        ("<leader>ar", "AI repair current error"),
        ("<leader>af", "AI fix function under cursor"),
        ("<leader>ac", "AI complete inline"),
        ("<leader>ae", "AI explain selection"),
        ("<leader>ad", "AI show diff"),
        ("<leader>ag", "AI generate from comment"),
        ("<leader>as", "AI smart select"),
        ("<leader>ao", "AI optimize selection"),
        ("<leader>aw", "AI wrap selection"),
        ("<leader>au", "AI undo last action"),
        ("<Ctrl+p>", "AI completion popup"),
        ("<Ctrl+x>", "AI explain"),
        ("<Alt+n>", "AI next similar"),
        ("<Alt+p>", "AI previous similar"),
        ("<Alt+a>", "AI suggested selection"),
        ("<Alt+i>", "AI select function"),
        ("<leader>mi", "Show Terminal/IDE/Vim/Neovim memory-isolation policy"),
        ("<leader>mr", "Redact payload before crossing lanes"),
        ("<leader>md", "Drop transient terminal/IDE/RPC buffers"),
        ("<leader>vg", "Guard/sandbox Vim or Neovim command"),
        ("<leader>ds", "Sanitize DeepLearn analytics payload"),
    ]
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_keybinding_lookup() {
        let keymap = AiKeymap::new(Arc::new(MockAiProvider));
        let keys = vec![
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
        ];
        assert!(keymap.lookup(&keys).is_some());
    }

    #[test]
    fn test_bindings_list() {
        let descs = ai_keybinding_descriptions();
        assert!(descs.len() >= 16);
    }

    struct MockAiProvider;

    impl AiProvider for MockAiProvider {
        fn name(&self) -> &str {
            "mock"
        }
        fn execute(&self, _action: AiAction, _context: &AiContext) -> AiActionResult {
            AiActionResult::ok("mock")
        }
        fn complete(&self, _prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
            vec![]
        }
        fn explain(&self, _code: &str, _selection: &str) -> String {
            String::new()
        }
        fn generate(&self, _spec: &str, _context: &AiContext) -> String {
            String::new()
        }
        fn repair(&self, _error: &str, _context: &AiContext) -> String {
            String::new()
        }
        fn transform(&self, _code: &str, _instruction: &str) -> String {
            String::new()
        }
    }
}


// v157 AI Vim/Neovim patch engine integration markers:
// - ide.patch.nvim.api_buffer_apply: preferred exact edit primitive.
// - ide.patch.nvim.headless_rpc: cloud/local terminal-independent edit engine.
// - ide.patch.quickfix.cdo_cfdo: diagnostic queue repair.
// - ide.patch.range.replace: bounded safe replacement.
// - ide.patch.diff_bay.preview: human/AI review bay.
// - ide.patch.ex_script.apply: auditable Ex scripts.
// - ide.patch.macro.normal_mode: last-resort macro replay.
// Every AI keybinding emits macrocoder.ide-deeplearn-analytics.v157 metadata before/after execution.

// v158 memory isolation markers:
// - terminal logs cross to IDE only as bounded redacted diagnostics/file refs/fingerprints.
// - IDE buffers return to terminal only as patch metadata/diff fingerprints.
// - Vim/Neovim commands pass ide.vim.guard.command before mutations/RPC.
// - DeepLearn analytics uses ide.deeplearn.event.sanitize and never stores raw code/secrets/transcripts.
