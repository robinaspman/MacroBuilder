//! mc-editor::movement — Cursor movement primitives (ported from helix-core/src/movement.rs)

use crate::Range;
use ropey::RopeSlice;

/// Direction of movement.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

/// Whether to move or extend the selection.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Movement {
    Extend,
    Move,
}

/// Move cursor horizontally by count graphemes.
pub fn move_horizontally(
    slice: RopeSlice,
    range: Range,
    dir: Direction,
    count: usize,
    behaviour: Movement,
) -> Range {
    let pos = range.cursor();
    let new_pos = match dir {
        Direction::Forward => {
            let mut chars = slice.chars_at(pos);
            let mut p = pos;
            for _ in 0..count {
                if chars.next().is_some() {
                    p += 1;
                }
            }
            p
        }
        Direction::Backward => pos.saturating_sub(count),
    };

    if behaviour == Movement::Extend {
        Range::new(range.anchor, new_pos)
    } else {
        Range::point(new_pos)
    }
}

/// Move cursor vertically by count lines.
pub fn move_vertically(
    slice: RopeSlice,
    range: Range,
    dir: Direction,
    count: usize,
    behaviour: Movement,
) -> Range {
    let pos = range.cursor();
    let line_idx = slice.char_to_line(pos);
    let col = pos - slice.line_to_char(line_idx);

    let new_line_idx = match dir {
        Direction::Forward => (line_idx + count).min(slice.len_lines().saturating_sub(1)),
        Direction::Backward => line_idx.saturating_sub(count),
    };

    let new_line_start = slice.line_to_char(new_line_idx);
    let new_line_len = slice.line(new_line_idx).len_chars();
    let new_pos = new_line_start + col.min(new_line_len);

    if behaviour == Movement::Extend {
        Range::new(range.anchor, new_pos)
    } else {
        Range::point(new_pos)
    }
}

/// Move to next word start.
pub fn move_next_word_start(slice: RopeSlice, range: Range, count: usize) -> Range {
    let pos = range.cursor();
    let mut chars = slice.chars_at(pos).enumerate();
    let mut result = pos;
    let mut found = 0;

    // Skip non-word chars first
    for (i, c) in chars.by_ref() {
        if c.is_alphanumeric() || c == '_' {
            result = pos + i;
            break;
        }
    }

    // Now find word boundary
    for (i, c) in chars {
        if !c.is_alphanumeric() && c != '_' {
            found += 1;
            if found >= count {
                result = pos + i;
                break;
            }
        }
    }

    Range::new(range.anchor, result)
}

/// Move to previous word start.
pub fn move_prev_word_start(slice: RopeSlice, range: Range, count: usize) -> Range {
    let pos = range.cursor();
    if pos == 0 {
        return range;
    }

    let mut p = pos;
    let mut found = 0;

    while p > 0 {
        p -= 1;
        let c = slice.char(p);
        if c.is_alphanumeric() || c == '_' {
            // Found word start, skip back to find the start of this word
            while p > 0 {
                let prev = slice.char(p - 1);
                if !prev.is_alphanumeric() && prev != '_' {
                    break;
                }
                p -= 1;
            }
            found += 1;
            if found >= count {
                break;
            }
        }
    }

    Range::new(range.anchor, p)
}

/// Move to next word end.
pub fn move_next_word_end(slice: RopeSlice, range: Range, count: usize) -> Range {
    let pos = range.cursor();
    let len = slice.len_chars();
    if pos >= len {
        return range;
    }

    let chars = slice.chars_at(pos).enumerate();
    let mut result = pos;
    let mut found = 0;

    // Find word end
    for (i, c) in chars {
        if c.is_alphanumeric() || c == '_' {
            result = pos + i;
            // Continue until we hit a non-word character
            for (j, c2) in slice.chars_at(pos + i + 1).enumerate() {
                if !c2.is_alphanumeric() && c2 != '_' {
                    result = pos + i + j;
                    found += 1;
                    break;
                }
            }
            if found >= count {
                break;
            }
        }
    }

    Range::new(range.anchor, result)
}

/// Move to end of line.
pub fn move_line_end(slice: RopeSlice, range: Range, _behaviour: Movement) -> Range {
    let pos = range.cursor();
    let line_idx = slice.char_to_line(pos);
    let line_start = slice.line_to_char(line_idx);
    let line_len = slice.line(line_idx).len_chars();
    // Position at the last character (before newline)
    let end = line_start + line_len.saturating_sub(1).max(0);
    Range::new(range.anchor, end)
}

/// Move to start of line.
pub fn move_line_start(_slice: RopeSlice, range: Range, _behaviour: Movement) -> Range {
    // Simplified: go to line start
    Range::new(range.anchor, range.anchor) // Placeholder
}

/// Move to start of document.
pub fn move_doc_start(_slice: RopeSlice, range: Range) -> Range {
    Range::new(range.anchor, 0)
}

/// Move to end of document.
pub fn move_doc_end(slice: RopeSlice, range: Range) -> Range {
    Range::new(range.anchor, slice.len_chars())
}

/// Move to paragraph forward (blank line).
pub fn move_next_paragraph(slice: RopeSlice, range: Range, count: usize) -> Range {
    let pos = range.cursor();
    let line = slice.char_to_line(pos);
    let mut blank_found = 0;

    for i in (line + 1)..slice.len_lines() {
        let line_text = slice.line(i);
        let is_blank = line_text.to_string().trim().is_empty();
        if is_blank {
            blank_found += 1;
            if blank_found >= count {
                return Range::new(range.anchor, slice.line_to_char(i));
            }
        }
    }

    Range::new(range.anchor, slice.len_chars())
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_move_horizontally_forward() {
        let text = Rope::from("hello");
        let slice = text.slice(..);
        let range = Range::point(0);
        let moved = move_horizontally(slice, range, Direction::Forward, 3, Movement::Move);
        assert_eq!(moved.head, 3);
    }

    #[test]
    fn test_move_horizontally_backward() {
        let text = Rope::from("hello");
        let slice = text.slice(..);
        let range = Range::point(5);
        let moved = move_horizontally(slice, range, Direction::Backward, 2, Movement::Move);
        assert_eq!(moved.head, 3);
    }

    #[test]
    fn test_move_vertically() {
        let text = Rope::from("line1\nline2\nline3");
        let slice = text.slice(..);
        let range = Range::point(2);
        let moved = move_vertically(slice, range, Direction::Forward, 1, Movement::Move);
        assert_eq!(moved.head, 8); // col 2 on line 2
    }

    #[test]
    fn test_move_doc_start_end() {
        let text = Rope::from("hello world");
        let slice = text.slice(..);
        let range = Range::point(5);

        let start = move_doc_start(slice, range);
        assert_eq!(start.head, 0);

        let end = move_doc_end(slice, range);
        assert_eq!(end.head, 11);
    }
}
