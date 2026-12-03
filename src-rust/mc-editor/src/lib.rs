//! mc-editor — Helix editing engine ported as Rust crates
//!
//! Ported from helix-core:
//! - transaction.rs → composable edit operations
//! - selection.rs → multi-cursor selections
//! - movement.rs → cursor movement primitives
//! - textobject.rs → structural text objects (word, function, block)
//! - history.rs → undo/redo tree
//! - vim_api.rs → AgentEditCommand (4-level API for AI agents)

pub mod ai_actions;
pub mod ai_completion;
pub mod ai_motions;
pub mod ai_textobject;
pub mod auto_pairs;
pub mod bookmarks;
pub mod buffer;
pub mod completion;
pub mod concept_overlay;
pub mod crdt_buffer;
pub mod background_refactor;
pub mod cursor_intent;
pub mod debugger;
pub mod delta_render;
pub mod diff_view;
pub mod edit_prefetch;
pub mod gutter;
pub mod highlight;
pub mod highlight_stack;
pub mod history;
pub mod inline;
pub mod keymap;
pub mod macros;
pub mod marks;
pub mod mmap_buffer;
pub mod movement;
pub mod predictive_cursor;
pub mod preview;
pub mod registers;
pub mod repl;
pub mod review;
pub mod scratch;
pub mod search;
pub mod session_recorder;
pub mod selection;
pub mod snippets;
pub mod surround;
pub mod test_runner;
pub mod textobject;
pub mod theme;
pub mod transaction;
pub mod tree;
pub mod view;
pub mod vim_api;
pub mod voice;

pub use ai_actions::{ai_keybindings, AiAction, AiActionExecutor, AiActionResult, AiContext};
pub use ai_completion::{AiCompletion, AiCompletionEngine, AiCompletionSource};
pub use ai_motions::{ai_motion, ai_motion_keybindings, AiMotion};
pub use ai_textobject::{ai_textobject, AiTextObject};
pub use auto_pairs::{AutoPairs, Pair};
pub use bookmarks::{Bookmark, BookmarkCategory, Bookmarks};
pub use buffer::Buffer;
pub use completion::{CompletionItem, CompletionKind, CompletionState};
pub use concept_overlay::{overlay_from_envelope, overlay_from_json, ConceptDiagnostic, ConceptOverlayView, ConceptStatusBadge, IdeConceptDecoration, MissionConceptEnvelopeForIde};
pub use debugger::{Breakpoint, DebugState, Debugger, EvalResult, StackFrame};
pub use diff_view::{DiffFile, DiffHunk, DiffLine, DiffLineKind, DiffView};
pub use gutter::{DiffType, Gutter, GutterType};
pub use highlight::{highlight_line, highlight_line_to_spans, HighlightSpan, Language};
pub use highlight_stack::{Highlight, HighlightLayer, HighlightRange, HighlightStack};
pub use history::{History, State, UndoKind};
pub use inline::{
    InlineCompletion, InlineEvent, InlineRenderer, InlineSource, InlineState, InlineSuggestion,
    StreamingCompletion,
};
pub use keymap::{KeyBinding, KeyTrie, KeyTrieNode, Keymap, Mode as KeymapMode};
pub use macros::MacroEngine;
pub use marks::Marks;
pub use preview::PreviewContent;
pub use registers::Registers;
pub use repl::{ReplEntry, ReplLang, ReplSession};
pub use review::{ReviewCategory, ReviewEngine, ReviewFinding, ReviewResult, ReviewSeverity};
pub use ropey::{Rope, RopeSlice};
pub use scratch::ScratchBuffer;
pub use search::{SearchDirection, SearchEngine, SearchMatch};
pub use session_recorder::{SessionRecord, SessionRecorder};
pub use selection::{Range, Selection};
pub use snippets::SnippetVars;
pub use surround::{add_surround, change_surround, delete_surround, find_surround_pair};
pub use test_runner::{TestResult, TestRunner, TestStatus, TestSuite};
pub use theme::Theme;
pub use transaction::{Assoc, Change, ChangeSet, Deletion, Operation, Transaction};
pub use tree::{Direction as SplitDirection, Layout as SplitLayout, Tree};
pub use view::{JumpList, View, ViewId, ViewPosition};
pub use vim_api::{AgentCommandPolicy, AgentEditCommand, EditResult};
pub use voice::{VoiceCommand, VoiceEngine};

pub mod ai_keybindings;
pub use ai_keybindings::{
    ai_keybinding_descriptions, AiKeyAction, AiKeyChord, AiKeyMode, AiKeymap, AiMotionType,
    AiProvider, AiTextObjectType,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}
