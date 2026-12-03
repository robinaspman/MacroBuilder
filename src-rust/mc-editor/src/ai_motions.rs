//! mc-editor::ai_motions — AI-powered vim motions
//!
//! Navigate to AI-relevant positions:
//!   ]e / [e — next/prev error diagnostic
//!   ]t / [t — next/prev TODO/FIXME
//!   ]f / [f — next/prev function
//!   ]c / [c — next/prev class/struct
//!   ]a / [a — next/prev AI suggestion
//!   ]d / [d — next/prev diff hunk

use ropey::RopeSlice;

const MAX_AI_MOTION_LINES: usize = 16_384;
const MAX_AI_MOTION_CHARS: usize = 512 * 1024;

fn bounded_cursor(text: RopeSlice, cursor: usize) -> usize {
    cursor.min(text.len_chars())
}

fn bounded_line(text: RopeSlice, cursor: usize) -> usize {
    let len_lines = text.len_lines();
    if len_lines == 0 {
        return 0;
    }
    text.char_to_line(bounded_cursor(text, cursor))
        .min(len_lines.saturating_sub(1))
}

fn ai_motion_input_is_bounded(text: RopeSlice) -> bool {
    text.len_chars() <= MAX_AI_MOTION_CHARS && text.len_lines() <= MAX_AI_MOTION_LINES
}

fn safe_line_to_char(text: RopeSlice, line: usize) -> usize {
    let len_lines = text.len_lines();
    if len_lines == 0 {
        return 0;
    }
    text.line_to_char(line.min(len_lines.saturating_sub(1)))
}

/// AI motion types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiMotion {
    NextError,
    PrevError,
    NextTodo,
    PrevTodo,
    NextFunction,
    PrevFunction,
    NextClass,
    PrevClass,
    NextDiffHunk,
    PrevDiffHunk,
}

impl AiMotion {
    pub fn name(self) -> &'static str {
        match self {
            Self::NextError => "next_error",
            Self::PrevError => "prev_error",
            Self::NextTodo => "next_todo",
            Self::PrevTodo => "prev_todo",
            Self::NextFunction => "next_function",
            Self::PrevFunction => "prev_function",
            Self::NextClass => "next_class",
            Self::PrevClass => "prev_class",
            Self::NextDiffHunk => "next_diff_hunk",
            Self::PrevDiffHunk => "prev_diff_hunk",
        }
    }
}

/// Execute an AI motion. Returns the new cursor position.
pub fn ai_motion(text: RopeSlice, cursor: usize, motion: AiMotion) -> usize {
    let cursor = bounded_cursor(text, cursor);
    if !ai_motion_input_is_bounded(text) {
        return cursor;
    }
    match motion {
        AiMotion::NextError => find_next(
            text,
            cursor,
            &["ERROR", "error[E", "panic!", "unreachable!"],
        ),
        AiMotion::PrevError => find_prev(
            text,
            cursor,
            &["ERROR", "error[E", "panic!", "unreachable!"],
        ),
        AiMotion::NextTodo => find_next(text, cursor, &["TODO", "FIXME", "HACK", "XXX"]),
        AiMotion::PrevTodo => find_prev(text, cursor, &["TODO", "FIXME", "HACK", "XXX"]),
        AiMotion::NextFunction => find_next_fn(text, cursor, false),
        AiMotion::PrevFunction => find_next_fn(text, cursor, true),
        AiMotion::NextClass => find_next_keyword(
            text,
            cursor,
            &["struct ", "impl ", "class ", "enum ", "trait "],
            false,
        ),
        AiMotion::PrevClass => find_next_keyword(
            text,
            cursor,
            &["struct ", "impl ", "class ", "enum ", "trait "],
            true,
        ),
        AiMotion::NextDiffHunk => find_next(text, cursor, &["@@", "+", "-"]),
        AiMotion::PrevDiffHunk => find_prev(text, cursor, &["@@"]),
    }
}

/// Find the next occurrence of any pattern.
fn find_next(text: RopeSlice, cursor: usize, patterns: &[&str]) -> usize {
    let cursor_line = bounded_line(text, cursor);
    for i in (cursor_line + 1)..text.len_lines() {
        let line = text.line(i).to_string();
        for pattern in patterns {
            if line.contains(pattern) {
                return safe_line_to_char(text, i);
            }
        }
    }
    cursor
}

/// Find the previous occurrence of any pattern.
fn find_prev(text: RopeSlice, cursor: usize, patterns: &[&str]) -> usize {
    let cursor_line = bounded_line(text, cursor);
    for i in (0..cursor_line).rev() {
        let line = text.line(i).to_string();
        for pattern in patterns {
            if line.contains(pattern) {
                return safe_line_to_char(text, i);
            }
        }
    }
    cursor
}

/// Find next/prev function definition.
fn find_next_fn(text: RopeSlice, cursor: usize, backward: bool) -> usize {
    let cursor_line = bounded_line(text, cursor);
    let fn_markers = ["fn ", "pub fn ", "function ", "def ", "func "];

    if backward {
        for i in (0..cursor_line).rev() {
            let line = text.line(i).to_string();
            let trimmed = line.trim_start();
            for marker in &fn_markers {
                if trimmed.starts_with(marker) {
                    return safe_line_to_char(text, i);
                }
            }
        }
    } else {
        for i in (cursor_line + 1)..text.len_lines() {
            let line = text.line(i).to_string();
            let trimmed = line.trim_start();
            for marker in &fn_markers {
                if trimmed.starts_with(marker) {
                    return safe_line_to_char(text, i);
                }
            }
        }
    }
    cursor
}

/// Find next/prev keyword.
fn find_next_keyword(text: RopeSlice, cursor: usize, keywords: &[&str], backward: bool) -> usize {
    let cursor_line = bounded_line(text, cursor);

    if backward {
        for i in (0..cursor_line).rev() {
            let line = text.line(i).to_string();
            let trimmed = line.trim_start();
            for kw in keywords {
                if trimmed.starts_with(kw) || trimmed.starts_with(&format!("pub {}", kw)) {
                    return safe_line_to_char(text, i);
                }
            }
        }
    } else {
        for i in (cursor_line + 1)..text.len_lines() {
            let line = text.line(i).to_string();
            let trimmed = line.trim_start();
            for kw in keywords {
                if trimmed.starts_with(kw) || trimmed.starts_with(&format!("pub {}", kw)) {
                    return safe_line_to_char(text, i);
                }
            }
        }
    }
    cursor
}

/// Default AI motion keybindings.
pub fn ai_motion_keybindings() -> Vec<(&'static str, &'static str, AiMotion)> {
    vec![
        ("]e", "Next error diagnostic", AiMotion::NextError),
        ("[e", "Prev error diagnostic", AiMotion::PrevError),
        ("]t", "Next TODO/FIXME", AiMotion::NextTodo),
        ("[t", "Prev TODO/FIXME", AiMotion::PrevTodo),
        ("]f", "Next function", AiMotion::NextFunction),
        ("[f", "Prev function", AiMotion::PrevFunction),
        ("]c", "Next class/struct", AiMotion::NextClass),
        ("[c", "Prev class/struct", AiMotion::PrevClass),
        ("]d", "Next diff hunk", AiMotion::NextDiffHunk),
        ("[d", "Prev diff hunk", AiMotion::PrevDiffHunk),
    ]
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_next_error() {
        let text = Rope::from("let x = 1;\nERROR: something\nlet y = 2;");
        let pos = ai_motion(text.slice(..), 0, AiMotion::NextError);
        assert_eq!(pos, text.line_to_char(1));
    }

    #[test]
    fn test_next_todo() {
        let text = Rope::from("line1\nline2\nTODO: fix this\nline4");
        let pos = ai_motion(text.slice(..), 0, AiMotion::NextTodo);
        assert_eq!(pos, text.line_to_char(2));
    }

    #[test]
    fn test_next_function() {
        let text = Rope::from("let x = 1;\nfn hello() {}\nfn world() {}");
        let pos = ai_motion(text.slice(..), 0, AiMotion::NextFunction);
        assert_eq!(pos, text.line_to_char(1));
    }

    #[test]
    fn test_prev_function() {
        let text = Rope::from("fn first() {}\nlet x = 1;\nfn second() {}");
        let cursor = text.line_to_char(2); // on fn second
        let pos = ai_motion(text.slice(..), cursor, AiMotion::PrevFunction);
        assert_eq!(pos, text.line_to_char(0));
    }

    #[test]
    fn test_motion_keybindings() {
        let bindings = ai_motion_keybindings();
        assert_eq!(bindings.len(), 10);
    }
}
