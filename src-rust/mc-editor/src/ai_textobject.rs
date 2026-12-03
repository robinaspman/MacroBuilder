//! mc-editor::ai_textobject — AI-enhanced text objects
//!
//! Vim text objects enhanced with AI understanding:
//!   iE / aE — inner/around Error (diagnostic range)
//!   iT / aT — inner/around TODO/FIXME/HACK
//!   if / af — inner/around function (smart detection)
//!   im / am — inner/around module
//!   ic / ac — inner/around class/struct/impl
//!   id / ad — inner/around doc comment block

use crate::Range;
use ropey::RopeSlice;

const MAX_AI_TEXTOBJECT_LINES: usize = 16_384;
const MAX_AI_TEXTOBJECT_CHARS: usize = 512 * 1024;

fn bounded_cursor(text: RopeSlice, cursor: usize) -> usize {
    cursor.min(text.len_chars())
}

fn bounded_line(text: RopeSlice, cursor: usize) -> usize {
    let len_lines = text.len_lines();
    if len_lines == 0 {
        return 0;
    }
    let safe_cursor = bounded_cursor(text, cursor);
    text.char_to_line(safe_cursor).min(len_lines.saturating_sub(1))
}

fn bounded_text_string(text: RopeSlice) -> Option<String> {
    if text.len_chars() > MAX_AI_TEXTOBJECT_CHARS || text.len_lines() > MAX_AI_TEXTOBJECT_LINES {
        return None;
    }
    Some(text.to_string())
}

fn safe_line_to_char(text: RopeSlice, line: usize) -> usize {
    let len_lines = text.len_lines();
    if len_lines == 0 {
        return 0;
    }
    text.line_to_char(line.min(len_lines.saturating_sub(1)))
}

fn safe_range(text: RopeSlice, start: usize, end: usize) -> Range {
    let max = text.len_chars();
    let safe_start = start.min(max);
    let safe_end = end.min(max).max(safe_start);
    Range::new(safe_start, safe_end)
}

/// AI-enhanced text object types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTextObject {
    /// Select the error at cursor (diagnostic range)
    Error,
    /// Select TODO/FIXME/HACK block
    Todo,
    /// Select function containing cursor
    Function,
    /// Select module containing cursor
    Module,
    /// Select class/struct/impl containing cursor
    Class,
    /// Select doc comment block
    DocComment,
    /// Select code block (between {})
    CodeBlock,
}

impl AiTextObject {
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Todo => "todo",
            Self::Function => "function",
            Self::Module => "module",
            Self::Class => "class",
            Self::DocComment => "doc_comment",
            Self::CodeBlock => "code_block",
        }
    }
}

/// Execute an AI text object selection.
pub fn ai_textobject(text: RopeSlice, cursor: usize, obj: AiTextObject, around: bool) -> Range {
    let cursor = bounded_cursor(text, cursor);
    if text.len_chars() > MAX_AI_TEXTOBJECT_CHARS || text.len_lines() > MAX_AI_TEXTOBJECT_LINES {
        return Range::point(cursor);
    }
    match obj {
        AiTextObject::Error => select_error(text, cursor, around),
        AiTextObject::Todo => select_todo(text, cursor, around),
        AiTextObject::Function => select_function(text, cursor, around),
        AiTextObject::Module => select_module(text, cursor, around),
        AiTextObject::Class => select_class(text, cursor, around),
        AiTextObject::DocComment => select_doc_comment(text, cursor, around),
        AiTextObject::CodeBlock => select_code_block(text, cursor, around),
    }
}

/// Select the error diagnostic range at cursor.
/// In real impl, this queries LSP. Here we find common error patterns.
fn select_error(text: RopeSlice, cursor: usize, _around: bool) -> Range {
    let line = bounded_line(text, cursor);
    let line_text = text.line(line).to_string();

    // Look for error indicators
    let indicators = [
        "ERROR",
        "error[E",
        "panic!",
        "unreachable!",
        "todo!",
        "unwrap()",
    ];
    for indicator in &indicators {
        if let Some(pos) = line_text.find(indicator) {
            let start = safe_line_to_char(text, line) + pos;
            let end = start + indicator.len();
            return safe_range(text, start, end);
        }
    }

    Range::point(cursor)
}

/// Select TODO/FIXME/HACK block.
fn select_todo(text: RopeSlice, cursor: usize, around: bool) -> Range {
    let line = bounded_line(text, cursor);
    let line_text = text.line(line).to_string();

    let markers = ["TODO", "FIXME", "HACK", "XXX", "OPTIMIZE", "REFACTOR"];
    for marker in &markers {
        if let Some(pos) = line_text.find(marker) {
            let start = safe_line_to_char(text, line) + pos;
            if around {
                // Select the whole line
                let line_start = safe_line_to_char(text, line);
                let line_end = if line + 1 < text.len_lines() {
                    safe_line_to_char(text, line + 1)
                } else {
                    text.len_chars()
                };
                return safe_range(text, line_start, line_end);
            } else {
                // Select just the marker
                let end = start + marker.len();
                return safe_range(text, start, end);
            }
        }
    }

    Range::point(cursor)
}

/// Select function containing cursor.
fn select_function(text: RopeSlice, cursor: usize, around: bool) -> Range {
    let Some(text_str) = bounded_text_string(text) else {
        return Range::point(cursor);
    };
    let lines: Vec<&str> = text_str.lines().collect();
    if lines.is_empty() {
        return Range::point(cursor);
    }
    let cursor_line = bounded_line(text, cursor).min(lines.len().saturating_sub(1));

    // Find function start (backward search)
    let mut func_start_line = None;
    for i in (0..=cursor_line).rev() {
        let trimmed = lines[i].trim_start();
        if trimmed.starts_with("fn ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("function ")
            || trimmed.starts_with("def ")
            || trimmed.starts_with("func ")
        {
            func_start_line = Some(i);
            break;
        }
    }

    let Some(start_line) = func_start_line else {
        return Range::point(cursor);
    };

    // Find function end
    let start_indent = lines[start_line]
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let mut end_line = start_line + 1;
    for i in (start_line + 1)..lines.len() {
        let line = lines[i];
        if line.trim().is_empty() && i + 1 < lines.len() {
            let next_indent = lines[i + 1]
                .chars()
                .take_while(|c| c.is_whitespace())
                .count();
            if next_indent <= start_indent {
                end_line = i;
                break;
            }
        }
    }

    if around {
        let start = safe_line_to_char(text, start_line);
        let end = if end_line < text.len_lines() {
            safe_line_to_char(text, end_line)
        } else {
            text.len_chars()
        };
        safe_range(text, start, end)
    } else {
        // Inner: skip the signature line, select the body
        let body_start = if start_line + 1 < text.len_lines() {
            safe_line_to_char(text, start_line + 1)
        } else {
            safe_line_to_char(text, start_line)
        };
        let body_end = if end_line < text.len_lines() {
            safe_line_to_char(text, end_line)
        } else {
            text.len_chars()
        };
        safe_range(text, body_start, body_end)
    }
}

/// Select module containing cursor.
fn select_module(text: RopeSlice, cursor: usize, _around: bool) -> Range {
    let Some(text_str) = bounded_text_string(text) else {
        return Range::point(cursor);
    };
    let lines: Vec<&str> = text_str.lines().collect();
    if lines.is_empty() {
        return Range::point(cursor);
    }
    let cursor_line = bounded_line(text, cursor).min(lines.len().saturating_sub(1));

    for i in (0..=cursor_line).rev() {
        let trimmed = lines[i].trim_start();
        if trimmed.starts_with("mod ") || trimmed.starts_with("pub mod ") {
            let start = safe_line_to_char(text, i);
            let end = text.len_chars();
            return safe_range(text, start, end);
        }
    }

    Range::point(cursor)
}

/// Select class/struct/impl containing cursor.
fn select_class(text: RopeSlice, cursor: usize, _around: bool) -> Range {
    let Some(text_str) = bounded_text_string(text) else {
        return Range::point(cursor);
    };
    let lines: Vec<&str> = text_str.lines().collect();
    if lines.is_empty() {
        return Range::point(cursor);
    }
    let cursor_line = bounded_line(text, cursor).min(lines.len().saturating_sub(1));

    let keywords = ["struct ", "impl ", "class ", "enum ", "trait ", "type "];
    for i in (0..=cursor_line).rev() {
        let trimmed = lines[i].trim_start();
        for kw in &keywords {
            if trimmed.starts_with(kw) || trimmed.starts_with(&format!("pub {}", kw)) {
                let start = safe_line_to_char(text, i);
                let end = find_block_end(&lines, i, text);
                return safe_range(text, start, end);
            }
        }
    }

    Range::point(cursor)
}

/// Select doc comment block.
fn select_doc_comment(text: RopeSlice, cursor: usize, around: bool) -> Range {
    let Some(text_str) = bounded_text_string(text) else {
        return Range::point(cursor);
    };
    let lines: Vec<&str> = text_str.lines().collect();
    if lines.is_empty() {
        return Range::point(cursor);
    }
    let cursor_line = bounded_line(text, cursor).min(lines.len().saturating_sub(1));

    // Check if cursor is in a doc comment
    let is_doc = |line: &str| -> bool {
        let t = line.trim_start();
        t.starts_with("///") || t.starts_with("//!") || t.starts_with("/**") || t.starts_with("*")
    };

    if cursor_line >= lines.len() || !is_doc(lines[cursor_line]) {
        return Range::point(cursor);
    }

    // Find start
    let mut start_line = cursor_line;
    for i in (0..cursor_line).rev() {
        if is_doc(lines[i]) {
            start_line = i;
        } else {
            break;
        }
    }

    // Find end
    let mut end_line = cursor_line;
    for (i, _line) in lines.iter().enumerate().skip(cursor_line + 1) {
        if is_doc(lines[i]) {
            end_line = i;
        } else {
            break;
        }
    }

    if around {
        safe_range(
            text,
            safe_line_to_char(text, start_line),
            safe_line_to_char(text, end_line + 1).min(text.len_chars()),
        )
    } else {
        // Inner: skip comment markers
        let inner_start = safe_line_to_char(text, start_line)
            + lines[start_line]
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(0);
        let inner_end = safe_line_to_char(text, end_line) + lines[end_line].trim_end().len();
        safe_range(text, inner_start, inner_end)
    }
}

/// Select code block (between matching {}).
fn select_code_block(text: RopeSlice, cursor: usize, _around: bool) -> Range {
    // Find opening { backward
    let mut depth = 0;
    let mut open_pos = None;
    for i in (0..cursor.min(text.len_chars())).rev() {
        let c = text.char(i);
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                open_pos = Some(i);
                break;
            }
            depth -= 1;
        }
    }

    // Find closing } forward
    let mut close_pos = None;
    if open_pos.is_some() {
        depth = 0;
        for i in cursor..text.len_chars() {
            let c = text.char(i);
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                if depth == 0 {
                    close_pos = Some(i + 1);
                    break;
                }
                depth -= 1;
            }
        }
    }

    match (open_pos, close_pos) {
        (Some(open), Some(close)) => safe_range(text, open.saturating_add(1), close.saturating_sub(1)),
        _ => Range::point(cursor),
    }
}

/// Find the end of a block starting at start_line.
fn find_block_end(lines: &[&str], start_line: usize, text: RopeSlice) -> usize {
    let mut brace_depth: i32 = 0;
    for (i, line) in lines.iter().enumerate().skip(start_line) {
        for ch in line.chars() {
            if ch == '{' {
                brace_depth = brace_depth.saturating_add(1);
            } else if ch == '}' {
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth <= 0 {
                    return if i + 1 < text.len_lines() {
                        safe_line_to_char(text, i + 1)
                    } else {
                        text.len_chars()
                    };
                }
            }
        }
    }
    text.len_chars()
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_select_todo() {
        let text = Rope::from("let x = 1; // TODO: fix this\nlet y = 2;");
        let line_start = text.line_to_char(0);
        let cursor = line_start + 15; // on "TODO"
        let range = ai_textobject(text.slice(..), cursor, AiTextObject::Todo, true);
        assert!(range.from() < range.to());
    }

    #[test]
    fn test_select_function() {
        let text = Rope::from("fn main() {\n  let x = 1;\n}\nfn other() {}");
        let cursor = 5; // inside "main"
        let range = ai_textobject(text.slice(..), cursor, AiTextObject::Function, true);
        assert!(range.from() == 0); // should start at fn main
    }

    #[test]
    fn test_select_code_block() {
        let text = Rope::from("fn main() {\n  let x = 1;\n}");
        let cursor = 15; // inside braces
        let range = ai_textobject(text.slice(..), cursor, AiTextObject::CodeBlock, false);
        assert!(range.from() < range.to());
    }
}
