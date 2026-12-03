//! Questions a program asks its terminal, answered the way a terminal would.
//!
//! Full-screen programs ask at startup what terminal they run in (device attributes), where the
//! cursor is, and what the background color is (to pick a light or dark theme). A program that gets
//! no answer waits, and keys typed meanwhile can be eaten as a malformed answer: Helix ignored
//! `:q!` that way. The emulator draws the screen; this answers its questions.

/// One question found in a program's output, and where it ends in that output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    /// `ESC [ c` / `ESC [ 0 c`: primary device attributes.
    PrimaryAttributes,
    /// `ESC [ > c` / `ESC [ > 0 c`: secondary device attributes.
    SecondaryAttributes,
    /// `ESC [ 5 n`: are you OK?
    Status,
    /// `ESC [ 6 n`: where is the cursor?
    CursorPosition,
    /// `ESC [ > q` / `ESC [ > 0 q`: which terminal and version (XTVERSION).
    Version,
    /// `ESC ] 10 ; ? BEL|ST`: the default foreground color.
    Foreground,
    /// `ESC ] 11 ; ? BEL|ST`: the default background color.
    Background,
}

const ESC: u8 = 0x1b;

/// Every question in ``bytes``, each with the index just after it (in order).
pub fn find(bytes: &[u8]) -> Vec<(usize, Query)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i + 2 < bytes.len() + 1 {
        if bytes[i] != ESC || i + 1 >= bytes.len() {
            i += 1;
            continue;
        }
        match bytes[i + 1] {
            b'[' => {
                // CSI: parameters (digits, ';', '>', '?') then one final byte.
                let mut j = i + 2;
                while j < bytes.len() && matches!(bytes[j], b'0'..=b'9' | b';' | b'>' | b'?' | b'=') {
                    j += 1;
                }
                if j >= bytes.len() {
                    break;
                }
                let params = &bytes[i + 2..j];
                let query = match (params, bytes[j]) {
                    (b"" | b"0", b'c') => Some(Query::PrimaryAttributes),
                    (b">" | b">0", b'c') => Some(Query::SecondaryAttributes),
                    (b"5", b'n') => Some(Query::Status),
                    (b"6", b'n') => Some(Query::CursorPosition),
                    (b">" | b">0", b'q') => Some(Query::Version),
                    _ => None,
                };
                if let Some(query) = query {
                    found.push((j + 1, query));
                }
                i = j + 1;
            }
            b']' => {
                // OSC: up to BEL or ST (ESC \).
                let mut j = i + 2;
                while j < bytes.len() && bytes[j] != 0x07 && !(bytes[j] == ESC && bytes.get(j + 1) == Some(&b'\\')) {
                    j += 1;
                }
                if j >= bytes.len() {
                    break;
                }
                let end = if bytes[j] == 0x07 { j + 1 } else { j + 2 };
                match &bytes[i + 2..j] {
                    b"10;?" => found.push((end, Query::Foreground)),
                    b"11;?" => found.push((end, Query::Background)),
                    _ => {}
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    found
}

/// The answer to ``query``; ``cursor`` is (row, col), 0-based, at the moment it was asked.
pub fn answer(query: Query, cursor: (u16, u16)) -> Vec<u8> {
    match query {
        // A VT220-class terminal with ANSI color: what xterm-compatible programs expect.
        Query::PrimaryAttributes => b"\x1b[?62;22c".to_vec(),
        Query::SecondaryAttributes => b"\x1b[>1;10;0c".to_vec(),
        Query::Status => b"\x1b[0n".to_vec(),
        Query::CursorPosition => format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1).into_bytes(),
        Query::Version => format!("\x1bP>|MacroBuilder {}\x1b\\", env!("CARGO_PKG_VERSION")).into_bytes(),
        // The workbench draws on a dark background with light text.
        Query::Foreground => b"\x1b]10;rgb:d8d8/dede/e9e9\x1b\\".to_vec(),
        Query::Background => b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\".to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_questions_programs_ask_at_startup() {
        let out = b"hello\x1b[?u\x1b[c more \x1b[6n\x1b]11;?\x07\x1b[>0q\x1b[1;31m";
        let found: Vec<Query> = find(out).into_iter().map(|(_, q)| q).collect();
        assert_eq!(
            found,
            [Query::PrimaryAttributes, Query::CursorPosition, Query::Background, Query::Version],
            "the kitty-keyboard query (?u) goes unanswered: programs then rely on the attributes reply"
        );
    }

    #[test]
    fn positions_point_just_past_each_question() {
        let out = b"ab\x1b[6ncd";
        assert_eq!(find(out), [(6, Query::CursorPosition)]);
        assert_eq!(&out[6..], b"cd");
    }

    #[test]
    fn osc_questions_end_with_bel_or_st_and_colors_are_not_questions() {
        assert_eq!(find(b"\x1b]10;?\x1b\\"), [(8, Query::Foreground)]);
        assert!(find(b"\x1b]11;rgb:0000/0000/0000\x07").is_empty());
        assert!(find(b"\x1b[").is_empty(), "a sequence cut off at the end is left alone");
    }

    #[test]
    fn answers_are_what_a_terminal_sends() {
        assert_eq!(answer(Query::CursorPosition, (4, 9)), b"\x1b[5;10R");
        assert_eq!(answer(Query::Status, (0, 0)), b"\x1b[0n");
        assert!(answer(Query::PrimaryAttributes, (0, 0)).starts_with(b"\x1b[?62"));
    }
}
