//! mc-editor::vim_api — AgentEditCommand: 4-level API for AI agents
//!
//! The AI gets four abstraction levels:
//! 1. Transaction — "replace bytes 450-460 with 'new_name'" (fastest, most precise)
//! 2. TextObject/Selection — "select_all, then delete_selection" (structural)
//! 3. Vim macro — "ciw" then type replacement (composable, natural)
//! 4. Editor command — "format document" (highest level)
//!
//! The AI picks the level that matches its confidence.

use crate::movement::{self, Direction, Movement};
use crate::textobject::{self, TextObject};
use crate::{Buffer, Selection, Transaction};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Result of executing an agent edit command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditResult {
    pub success: bool,
    pub message: String,
    pub new_selection: Option<Selection>,
}

/// Capability policy for agent-issued edit commands.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentCommandPolicy {
    pub allow_transaction: bool,
    pub allow_structural: bool,
    pub allow_vim: bool,
    pub allow_editor_commands: bool,
    pub allowed_editor_commands: Vec<String>,
}

impl AgentCommandPolicy {
    pub fn permissive() -> Self {
        Self {
            allow_transaction: true,
            allow_structural: true,
            allow_vim: true,
            allow_editor_commands: true,
            allowed_editor_commands: Vec::new(),
        }
    }

    pub fn read_only() -> Self {
        Self {
            allow_transaction: false,
            allow_structural: false,
            allow_vim: false,
            allow_editor_commands: false,
            allowed_editor_commands: Vec::new(),
        }
    }

    pub fn allows(&self, cmd: &AgentEditCommand) -> bool {
        match cmd {
            AgentEditCommand::Transaction(_) => self.allow_transaction,

            AgentEditCommand::SelectAll
            | AgentEditCommand::DeleteSelection
            | AgentEditCommand::SelectWord
            | AgentEditCommand::SelectInside(_)
            | AgentEditCommand::SelectAround(_)
            | AgentEditCommand::GoToDefinition
            | AgentEditCommand::FormatDocument => self.allow_structural,

            AgentEditCommand::VimInsert(_)
            | AgentEditCommand::VimDeleteSelection
            | AgentEditCommand::VimDeleteWord
            | AgentEditCommand::VimMoveForward(_)
            | AgentEditCommand::VimMoveBackward(_)
            | AgentEditCommand::VimMoveLineEnd
            | AgentEditCommand::VimMoveLineStart
            | AgentEditCommand::VimMoveDocStart
            | AgentEditCommand::VimMoveDocEnd
            | AgentEditCommand::VimNewLineBelow
            | AgentEditCommand::VimNewLineAbove
            | AgentEditCommand::VimUndo
            | AgentEditCommand::VimRedo
            | AgentEditCommand::VimJoinLines => self.allow_vim,

            AgentEditCommand::EditorCommand(id) => {
                if !self.allow_editor_commands {
                    return false;
                }
                if self.allowed_editor_commands.is_empty() {
                    return true;
                }
                let allow: HashSet<&str> = self
                    .allowed_editor_commands
                    .iter()
                    .map(std::string::String::as_str)
                    .collect();
                allow.contains(id.as_str())
            }
        }
    }
}

impl Default for AgentCommandPolicy {
    fn default() -> Self {
        Self::permissive()
    }
}

impl EditResult {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
            new_selection: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: message.into(),
            new_selection: None,
        }
    }

    pub fn with_selection(mut self, sel: Selection) -> Self {
        self.new_selection = Some(sel);
        self
    }
}

/// Commands an AI agent can issue. Four abstraction levels.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "payload")]
pub enum AgentEditCommand {
    /// Level 1: Direct transaction — AI knows exact edit
    Transaction(Transaction),

    /// Level 2: Named structural commands
    SelectAll,
    DeleteSelection,
    SelectWord,
    SelectInside(char),
    SelectAround(char),
    GoToDefinition,
    FormatDocument,

    /// Level 3: Vim-style composed commands (AI generates these)
    /// e.g., "ciw" = change inner word, "dap" = delete around paragraph
    VimInsert(String), // Insert text at cursor
    VimDeleteSelection,     // Delete selected text
    VimDeleteWord,          // Delete word under cursor
    VimMoveForward(usize),  // Move cursor forward N chars
    VimMoveBackward(usize), // Move cursor backward N chars
    VimMoveLineEnd,
    VimMoveLineStart,
    VimMoveDocStart,
    VimMoveDocEnd,
    VimNewLineBelow, // Insert newline below, move to it
    VimNewLineAbove, // Insert newline above, move to it
    VimUndo,
    VimRedo,
    VimJoinLines,

    /// Level 4: Editor command ID (VS Code-style)
    EditorCommand(String),
}

impl AgentEditCommand {
    /// Execute this command against a buffer.
    pub fn execute(&self, buffer: &mut Buffer) -> EditResult {
        self.execute_with_dispatch(buffer, &|_id| {
            Err(anyhow::anyhow!(
                "editor command dispatch not configured in this context"
            ))
        })
    }

    /// Execute this command against a buffer with an editor-command dispatcher.
    pub fn execute_with_dispatch<F>(&self, buffer: &mut Buffer, dispatch: &F) -> EditResult
    where
        F: Fn(&str) -> Result<Value>,
    {
        self.execute_with_policy_and_dispatch(buffer, &AgentCommandPolicy::permissive(), dispatch)
    }

    /// Execute this command with a capability policy guard and dispatcher.
    pub fn execute_with_policy_and_dispatch<F>(
        &self,
        buffer: &mut Buffer,
        policy: &AgentCommandPolicy,
        dispatch: &F,
    ) -> EditResult
    where
        F: Fn(&str) -> Result<Value>,
    {
        if !policy.allows(self) {
            return EditResult::err("command blocked by capability policy");
        }

        match self {
            // Level 1: Direct transaction
            Self::Transaction(txn) => {
                let ok = buffer.apply_transaction(txn);
                if ok {
                    EditResult::ok("transaction applied")
                } else {
                    EditResult::err("transaction failed: document length mismatch")
                }
            }

            // Level 2: Structural commands
            Self::SelectAll => {
                let sel = Selection::single(0, buffer.char_count());
                buffer.selection = sel;
                EditResult::ok("selected all")
            }

            Self::DeleteSelection => {
                if buffer.delete_selection() {
                    EditResult::ok("deleted selection")
                } else {
                    EditResult::err("nothing to delete")
                }
            }

            Self::SelectWord => {
                let primary = buffer.selection.primary();
                let result = textobject::textobject_word(
                    buffer.doc.slice(..),
                    primary,
                    TextObject::Around,
                    1,
                    false,
                );
                buffer.selection = Selection::single(result.from(), result.to());
                EditResult::ok("selected word")
            }

            Self::SelectInside(ch) => {
                let primary = buffer.selection.primary();
                let result = textobject::textobject_pair_surround(
                    buffer.doc.slice(..),
                    primary,
                    TextObject::Inside,
                    *ch,
                    1,
                );
                buffer.selection = Selection::single(result.from(), result.to());
                EditResult::ok("selected inside")
            }

            Self::SelectAround(ch) => {
                let primary = buffer.selection.primary();
                let result = textobject::textobject_pair_surround(
                    buffer.doc.slice(..),
                    primary,
                    TextObject::Around,
                    *ch,
                    1,
                );
                buffer.selection = Selection::single(result.from(), result.to());
                EditResult::ok("selected around")
            }

            Self::GoToDefinition => {
                // Placeholder — Phase 3 wires in LSP
                EditResult::ok("go to definition requested")
            }

            Self::FormatDocument => {
                // Placeholder — actual formatting requires language support
                EditResult::ok("format requested")
            }

            // Level 3: Vim-style commands
            Self::VimInsert(text) => {
                buffer.insert(text);
                EditResult::ok(format!("inserted: {}", text))
            }

            Self::VimDeleteSelection => {
                if buffer.delete_selection() {
                    EditResult::ok("deleted selection")
                } else {
                    EditResult::err("nothing to delete")
                }
            }

            Self::VimDeleteWord => {
                let primary = buffer.selection.primary();
                let word_range = textobject::textobject_word(
                    buffer.doc.slice(..),
                    primary,
                    TextObject::Around,
                    1,
                    false,
                );
                buffer.selection = Selection::single(word_range.from(), word_range.to());
                buffer.delete_selection();
                EditResult::ok("deleted word")
            }

            Self::VimMoveForward(count) => {
                let primary = buffer.selection.primary();
                let moved = movement::move_horizontally(
                    buffer.doc.slice(..),
                    primary,
                    Direction::Forward,
                    *count,
                    Movement::Move,
                );
                buffer.selection = Selection::point(moved.head);
                EditResult::ok(format!("moved forward {}", count))
            }

            Self::VimMoveBackward(count) => {
                let primary = buffer.selection.primary();
                let moved = movement::move_horizontally(
                    buffer.doc.slice(..),
                    primary,
                    Direction::Backward,
                    *count,
                    Movement::Move,
                );
                buffer.selection = Selection::point(moved.head);
                EditResult::ok(format!("moved backward {}", count))
            }

            Self::VimMoveLineEnd => {
                let primary = buffer.selection.primary();
                let moved = movement::move_line_end(buffer.doc.slice(..), primary, Movement::Move);
                buffer.selection = Selection::point(moved.head);
                EditResult::ok("moved to line end")
            }

            Self::VimMoveLineStart => {
                let primary = buffer.selection.primary();
                let moved =
                    movement::move_line_start(buffer.doc.slice(..), primary, Movement::Move);
                buffer.selection = Selection::point(moved.head);
                EditResult::ok("moved to line start")
            }

            Self::VimMoveDocStart => {
                buffer.selection = Selection::point(0);
                EditResult::ok("moved to document start")
            }

            Self::VimMoveDocEnd => {
                buffer.selection = Selection::point(buffer.char_count());
                EditResult::ok("moved to document end")
            }

            Self::VimNewLineBelow => {
                let pos = buffer.selection.primary().cursor();
                let line_idx = buffer.doc.char_to_line(pos);
                let line_end = if line_idx + 1 < buffer.doc.len_lines() {
                    buffer.doc.line_to_char(line_idx + 1)
                } else {
                    buffer.doc.len_chars()
                };

                let txn = Transaction::change(
                    &buffer.doc,
                    std::iter::once((line_end, line_end, Some("\n".into()))),
                )
                .with_selection(Selection::point(line_end + 1));
                buffer.apply_transaction(&txn);
                EditResult::ok("inserted newline below")
            }

            Self::VimNewLineAbove => {
                let pos = buffer.selection.primary().cursor();
                let line_idx = buffer.doc.char_to_line(pos);
                let line_start = buffer.doc.line_to_char(line_idx);

                let txn = Transaction::change(
                    &buffer.doc,
                    std::iter::once((line_start, line_start, Some("\n".into()))),
                )
                .with_selection(Selection::point(line_start));
                buffer.apply_transaction(&txn);
                EditResult::ok("inserted newline above")
            }

            Self::VimUndo => {
                if buffer.undo() {
                    EditResult::ok("undone")
                } else {
                    EditResult::err("nothing to undo")
                }
            }

            Self::VimRedo => {
                if buffer.redo() {
                    EditResult::ok("redone")
                } else {
                    EditResult::err("nothing to redo")
                }
            }

            Self::VimJoinLines => {
                let pos = buffer.selection.primary().cursor();
                let line_idx = buffer.doc.char_to_line(pos);
                if line_idx + 1 >= buffer.doc.len_lines() {
                    return EditResult::err("no next line to join");
                }
                let newline_pos = buffer.doc.line_to_char(line_idx + 1) - 1;

                // Replace the newline with a space
                let txn = Transaction::change(
                    &buffer.doc,
                    std::iter::once((newline_pos, newline_pos + 1, Some(" ".into()))),
                );
                buffer.apply_transaction(&txn);
                EditResult::ok("joined lines")
            }

            // Level 4: Editor command IDs
            Self::EditorCommand(id) => match dispatch(id) {
                Ok(v) => EditResult::ok(format!("editor command executed: {} => {}", id, v)),
                Err(err) => EditResult::err(format!("editor command failed: {} ({})", id, err)),
            },
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::{Buffer, Range};

    #[test]
    fn test_insert_command() {
        let mut buf = Buffer::new("hello");
        buf.selection = Selection::point(5); // cursor at end
        let result = AgentEditCommand::VimInsert(" world".into()).execute(&mut buf);
        assert!(result.success);
        assert_eq!(buf.text(), "hello world");
    }

    #[test]
    fn test_select_all_command() {
        let mut buf = Buffer::new("hello world");
        let result = AgentEditCommand::SelectAll.execute(&mut buf);
        assert!(result.success);
        assert_eq!(buf.selection.primary(), Range::new(0, 11));
    }

    #[test]
    fn test_delete_selection_command() {
        let mut buf = Buffer::new("hello world");
        buf.selection = Selection::single(0, 6);
        let result = AgentEditCommand::DeleteSelection.execute(&mut buf);
        assert!(result.success);
        assert_eq!(buf.text(), "world");
    }

    #[test]
    fn test_select_word_command() {
        let mut buf = Buffer::new("hello world");
        buf.selection = Selection::point(2);
        let result = AgentEditCommand::SelectWord.execute(&mut buf);
        assert!(result.success);
        // "hello" is selected (with trailing space from Around textobject)
        assert_eq!(buf.selection.primary().from(), 0);
        assert!(buf.selection.primary().to() >= 5);
    }

    #[test]
    fn test_vim_undo_redo() {
        let mut buf = Buffer::new("");
        AgentEditCommand::VimInsert("hello".into()).execute(&mut buf);
        assert_eq!(buf.text(), "hello");

        AgentEditCommand::VimUndo.execute(&mut buf);
        assert_eq!(buf.text(), "");

        AgentEditCommand::VimRedo.execute(&mut buf);
        assert_eq!(buf.text(), "hello");
    }

    #[test]
    fn test_direct_transaction() {
        let mut buf = Buffer::new("hello world");
        let txn = Transaction::change(&buf.doc, vec![(5, 11, Some(" rust".into()))].into_iter());
        let result = AgentEditCommand::Transaction(txn).execute(&mut buf);
        assert!(result.success);
        assert_eq!(buf.text(), "hello rust");
    }

    #[test]
    fn test_select_inside_brackets() {
        let mut buf = Buffer::new("hello (world) end");
        buf.selection = Selection::point(8);
        let result = AgentEditCommand::SelectInside('(').execute(&mut buf);
        assert!(result.success);
        assert_eq!(buf.selection.primary(), Range::new(7, 12));
    }

    #[test]
    fn test_vim_delete_word() {
        let mut buf = Buffer::new("hello world");
        buf.selection = Selection::point(2);
        let result = AgentEditCommand::VimDeleteWord.execute(&mut buf);
        assert!(result.success);
        // "hello " is deleted (with trailing space from Around textobject)
        assert!(buf.text().starts_with("world"));
    }

    #[test]
    fn test_vim_move_commands() {
        let mut buf = Buffer::new("hello world");
        buf.selection = Selection::point(0);

        AgentEditCommand::VimMoveForward(5).execute(&mut buf);
        assert_eq!(buf.selection.primary().cursor(), 5);

        AgentEditCommand::VimMoveBackward(2).execute(&mut buf);
        assert_eq!(buf.selection.primary().cursor(), 3);
    }

    #[test]
    fn test_vim_new_line_below() {
        let mut buf = Buffer::new("hello");
        buf.selection = Selection::point(2);
        AgentEditCommand::VimNewLineBelow.execute(&mut buf);
        assert!(buf.text().contains('\n'));
    }

    #[test]
    fn test_golden_agent_command_transcript() {
        let mut buf = Buffer::new("fn main() {\nprintln!(\"x\");\n}\n");
        let transcript = vec![
            AgentEditCommand::VimMoveDocStart,
            AgentEditCommand::VimMoveForward(3),
            AgentEditCommand::VimInsert(" async".to_string()),
            AgentEditCommand::VimMoveDocEnd,
            AgentEditCommand::VimMoveBackward(2),
            AgentEditCommand::VimInsert("// done".to_string()),
        ];

        for cmd in transcript {
            let res = cmd.execute(&mut buf);
            assert!(res.success, "command failed: {}", res.message);
        }

        assert!(buf.text().contains("fn async main()"));
        assert!(buf.text().contains("// done"));
    }

    #[test]
    fn test_policy_blocks_vim_command() {
        let mut buf = Buffer::new("hello");
        let policy = AgentCommandPolicy {
            allow_transaction: true,
            allow_structural: true,
            allow_vim: false,
            allow_editor_commands: true,
            allowed_editor_commands: Vec::new(),
        };

        let result = AgentEditCommand::VimInsert(" world".to_string())
            .execute_with_policy_and_dispatch(&mut buf, &policy, &|_| Ok(serde_json::Value::Null));
        assert!(!result.success);
        assert_eq!(buf.text(), "hello");
    }

    #[test]
    fn test_policy_editor_command_allowlist() {
        let mut buf = Buffer::new("hello");
        let policy = AgentCommandPolicy {
            allow_transaction: true,
            allow_structural: true,
            allow_vim: true,
            allow_editor_commands: true,
            allowed_editor_commands: vec!["saveFile".to_string()],
        };

        let denied = AgentEditCommand::EditorCommand("formatDocument".to_string())
            .execute_with_policy_and_dispatch(&mut buf, &policy, &|_| Ok(serde_json::Value::Null));
        assert!(!denied.success);

        let allowed = AgentEditCommand::EditorCommand("saveFile".to_string())
            .execute_with_policy_and_dispatch(&mut buf, &policy, &|_| Ok(serde_json::Value::Null));
        assert!(allowed.success);
    }
}


/// v157 AgentPatchMethodV157 describes the preferred AI patching order:
/// 1. Neovim API buffer patching
/// 2. Headless Neovim + RPC
/// 3. Quickfix + :cdo / :cfdo
/// 4. Range replacement
/// 5. Diff-mode patch bay
/// 6. Ex scripts
/// 7. Macros / normal-mode commands
///
/// MacroCoder IDE should expose these as command ids, not raw keystroke injection.
pub const AGENT_PATCH_METHOD_V157_ORDER: [&str; 7] = [
    "ide.patch.nvim.api_buffer_apply",
    "ide.patch.nvim.headless_rpc",
    "ide.patch.quickfix.cdo_cfdo",
    "ide.patch.range.replace",
    "ide.patch.diff_bay.preview",
    "ide.patch.ex_script.apply",
    "ide.patch.macro.normal_mode",
];
