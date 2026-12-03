//! mc-editor::textobject — Structural text objects (ported from helix-core/src/textobject.rs)
//!
//! Word, paragraph, and pair-surround text objects.

use crate::movement::Direction;
use crate::Range;
use ropey::RopeSlice;

/// The type of text object selection.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum TextObject {
    Around,
    Inside,
    Movement,
}

impl std::fmt::Display for TextObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Around => "around",
            Self::Inside => "inside",
            Self::Movement => "movement",
        })
    }
}

/// Find the word boundary in a direction.
fn find_word_boundary(slice: RopeSlice, pos: usize, direction: Direction, long: bool) -> usize {
    let is_word_char = |c: char| long || c.is_alphanumeric() || c == '_';

    match direction {
        Direction::Forward => {
            let mut p = pos;
            let chars = slice.chars_at(pos);
            let prev_is_word = if p > 0 {
                is_word_char(slice.char(p - 1))
            } else {
                false
            };

            for c in chars {
                let cur_is_word = is_word_char(c);
                if c.is_whitespace() {
                    return p;
                }
                if !long && prev_is_word != cur_is_word && p > pos {
                    return p;
                }
                p += 1;
            }
            p
        }
        Direction::Backward => {
            if pos == 0 {
                return 0;
            }
            let mut p = pos;
            let mut chars = slice.chars_at(pos);
            chars.reverse();

            // Move past current position
            chars.next();

            for c in chars {
                if c.is_whitespace() {
                    return p;
                }
                p -= 1;
            }
            0
        }
    }
}

/// Word text object. Select the word under cursor.
pub fn textobject_word(
    slice: RopeSlice,
    range: Range,
    textobject: TextObject,
    _count: usize,
    long: bool,
) -> Range {
    let pos = range.cursor();

    let word_start = find_word_boundary(slice, pos, Direction::Backward, long);
    let word_end = match slice.get_char(pos) {
        None => pos,
        Some(c) if c.is_whitespace() => pos,
        _ => find_word_boundary(slice, pos + 1, Direction::Forward, long),
    };

    if word_start == word_end {
        return Range::new(word_start, word_end);
    }

    match textobject {
        TextObject::Inside => Range::new(word_start, word_end),
        TextObject::Around => {
            let ws_right = slice
                .chars_at(word_end)
                .take_while(|c| c.is_whitespace())
                .count();
            if ws_right > 0 {
                Range::new(word_start, word_end + ws_right)
            } else {
                let mut back_iter = slice.chars_at(word_start);
                back_iter.reverse();
                let ws_left = back_iter.take_while(|c| c.is_whitespace()).count();
                Range::new(word_start - ws_left, word_end)
            }
        }
        TextObject::Movement => range,
    }
}

/// Paragraph text object.
pub fn textobject_paragraph(
    slice: RopeSlice,
    range: Range,
    textobject: TextObject,
    count: usize,
) -> Range {
    let pos = range.cursor();
    let mut line = slice.char_to_line(pos);

    // Go back to find paragraph start
    while line > 0 {
        let prev = slice.line(line - 1);
        if prev.to_string().trim().is_empty() {
            break;
        }
        line -= 1;
    }
    let start_line = line;

    // Go forward to find paragraph end
    let mut end_line = start_line;
    let mut blank_count = 0;
    for i in start_line..slice.len_lines() {
        let l = slice.line(i);
        if l.to_string().trim().is_empty() {
            blank_count += 1;
            if blank_count >= count {
                break;
            }
        } else {
            end_line = i;
            blank_count = 0;
        }
    }

    if matches!(textobject, TextObject::Movement) {
        return range;
    }

    let anchor = slice.line_to_char(start_line);
    let head_line = match textobject {
        TextObject::Inside => end_line,
        TextObject::Around => end_line + 1,
        TextObject::Movement => return range,
    };
    let head = if head_line < slice.len_lines() {
        slice.line_to_char(head_line + 1).min(slice.len_chars())
    } else {
        slice.len_chars()
    };

    Range::new(anchor, head)
}

/// Pair surround text object — select inside/around matching brackets/quotes.
pub fn textobject_pair_surround(
    slice: RopeSlice,
    range: Range,
    textobject: TextObject,
    ch: char,
    _count: usize,
) -> Range {
    let pos = range.cursor();
    let (open_char, close_char) = match ch {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        '{' => ('{', '}'),
        '<' => ('<', '>'),
        '\'' => ('\'', '\''),
        '"' => ('"', '"'),
        '`' => ('`', '`'),
        _ => return range,
    };

    // Find opening char backwards
    let mut open_pos = None;
    let mut depth = 0;
    for i in (0..=pos).rev() {
        let c = slice.char(i);
        if c == close_char {
            depth += 1;
        } else if c == open_char {
            if depth == 0 {
                open_pos = Some(i);
                break;
            }
            depth -= 1;
        }
    }

    // Find closing char forward
    let mut close_pos = None;
    let mut depth = 0;
    for i in pos..slice.len_chars() {
        let c = slice.char(i);
        if c == open_char {
            depth += 1;
        } else if c == close_char {
            if depth == 0 {
                close_pos = Some(i + 1);
                break;
            }
            depth -= 1;
        }
    }

    match (open_pos, close_pos) {
        (Some(open), Some(close)) => match textobject {
            TextObject::Inside => Range::new(open + 1, close - 1),
            TextObject::Around => Range::new(open, close),
            TextObject::Movement => range,
        },
        _ => range,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use ropey::Rope;

    #[test]
    fn test_word_inside() {
        let text = Rope::from("hello world");
        let slice = text.slice(..);
        let range = Range::new(2, 3); // cursor in "hello"
        let result = textobject_word(slice, range, TextObject::Inside, 1, false);
        assert_eq!(result, (0, 5).into());
    }

    #[test]
    fn test_word_around() {
        let text = Rope::from("hello world");
        let slice = text.slice(..);
        let range = Range::new(2, 3);
        let result = textobject_word(slice, range, TextObject::Around, 1, false);
        assert_eq!(result, (0, 6).into());
    }

    #[test]
    fn test_pair_surround_inside() {
        let text = Rope::from("hello (world) end");
        let slice = text.slice(..);
        let range = Range::point(8); // cursor in "world"
        let result = textobject_pair_surround(slice, range, TextObject::Inside, '(', 1);
        assert_eq!(result, (7, 12).into());
    }

    #[test]
    fn test_pair_surround_around() {
        let text = Rope::from("hello (world) end");
        let slice = text.slice(..);
        let range = Range::point(8);
        let result = textobject_pair_surround(slice, range, TextObject::Around, '(', 1);
        assert_eq!(result, (6, 13).into());
    }
}
