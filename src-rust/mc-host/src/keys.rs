//! Keys as a terminal program reads them: the bytes an xterm sends for each key, so a hosted editor
//! gets exactly what it would get in a real terminal.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl (only sent when it isn't 1).
fn modifier_param(mods: KeyModifiers) -> u8 {
    1 + u8::from(mods.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(mods.contains(KeyModifiers::ALT))
        + 4 * u8::from(mods.contains(KeyModifiers::CONTROL))
}

/// `ESC [ … letter` for cursor-style keys; `ESC O letter` in application-cursor mode (vim, Helix and
/// most full-screen programs switch it on) when no modifier is held.
fn cursor_key(letter: char, mods: KeyModifiers, application: bool) -> Vec<u8> {
    let param = modifier_param(mods);
    if param > 1 {
        format!("\x1b[1;{param}{letter}").into_bytes()
    } else if application {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// `ESC [ number ~` keys (Insert, Delete, Page Up/Down, F5 and up).
fn tilde_key(number: u8, mods: KeyModifiers) -> Vec<u8> {
    let param = modifier_param(mods);
    if param > 1 {
        format!("\x1b[{number};{param}~").into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

fn control_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        'A'..='Z' => Some(c as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '/' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// The bytes for one key press; empty for a release or a key a terminal has no bytes for.
pub fn encode_key(key: KeyEvent, application_cursor: bool) -> Vec<u8> {
    if key.kind == KeyEventKind::Release {
        return Vec::new();
    }
    let mods = key.modifiers;
    let alt = mods.contains(KeyModifiers::ALT);
    let mut out = match key.code {
        KeyCode::Char(c) if mods.contains(KeyModifiers::CONTROL) => match control_byte(c) {
            Some(byte) => vec![byte],
            None => c.to_string().into_bytes(),
        },
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => vec![if mods.contains(KeyModifiers::CONTROL) { 0x08 } else { 0x7f }],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => return cursor_key('A', mods, application_cursor),
        KeyCode::Down => return cursor_key('B', mods, application_cursor),
        KeyCode::Right => return cursor_key('C', mods, application_cursor),
        KeyCode::Left => return cursor_key('D', mods, application_cursor),
        KeyCode::Home => return cursor_key('H', mods, application_cursor),
        KeyCode::End => return cursor_key('F', mods, application_cursor),
        KeyCode::Insert => return tilde_key(2, mods),
        KeyCode::Delete => return tilde_key(3, mods),
        KeyCode::PageUp => return tilde_key(5, mods),
        KeyCode::PageDown => return tilde_key(6, mods),
        KeyCode::F(n @ 1..=4) => {
            let letter = (b'P' + (n - 1)) as char;
            let param = modifier_param(mods);
            return if param > 1 {
                format!("\x1b[1;{param}{letter}").into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            };
        }
        KeyCode::F(n @ 5..=12) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            return tilde_key(CODES[(n - 5) as usize], mods);
        }
        _ => Vec::new(),
    };
    // Alt is ESC in front (what xterm does with metaSendsEscape, and what vim and Helix expect).
    if alt && !out.is_empty() {
        out.insert(0, 0x1b);
    }
    out
}

/// Pasted text: wrapped in bracketed-paste markers when the program asked for them, so an editor
/// takes it as one paste instead of typed keys (no auto-indent cascade).
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let clean = body.replace("\x1b[201~", "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        body.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn plain_and_control_characters() {
        assert_eq!(encode_key(key(KeyCode::Char('a'), KeyModifiers::NONE), false), b"a");
        assert_eq!(encode_key(key(KeyCode::Char('é'), KeyModifiers::NONE), false), "é".as_bytes());
        assert_eq!(encode_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL), false), [3]);
        assert_eq!(encode_key(key(KeyCode::Char('['), KeyModifiers::CONTROL), false), [0x1b]);
        assert_eq!(encode_key(key(KeyCode::Char(' '), KeyModifiers::CONTROL), false), [0]);
        assert_eq!(encode_key(key(KeyCode::Enter, KeyModifiers::NONE), false), b"\r");
        assert_eq!(encode_key(key(KeyCode::Backspace, KeyModifiers::NONE), false), [0x7f]);
        assert_eq!(encode_key(key(KeyCode::Esc, KeyModifiers::NONE), false), [0x1b]);
    }

    #[test]
    fn alt_is_an_escape_prefix() {
        assert_eq!(encode_key(key(KeyCode::Char('x'), KeyModifiers::ALT), false), b"\x1bx");
        assert_eq!(encode_key(key(KeyCode::Char('w'), KeyModifiers::ALT | KeyModifiers::CONTROL), false), [0x1b, 23]);
    }

    #[test]
    fn cursor_keys_follow_application_mode_and_modifiers() {
        assert_eq!(encode_key(key(KeyCode::Up, KeyModifiers::NONE), false), b"\x1b[A");
        assert_eq!(encode_key(key(KeyCode::Up, KeyModifiers::NONE), true), b"\x1bOA");
        assert_eq!(encode_key(key(KeyCode::Right, KeyModifiers::CONTROL), true), b"\x1b[1;5C");
        assert_eq!(encode_key(key(KeyCode::Left, KeyModifiers::SHIFT), false), b"\x1b[1;2D");
        assert_eq!(encode_key(key(KeyCode::Home, KeyModifiers::NONE), false), b"\x1b[H");
    }

    #[test]
    fn tilde_and_function_keys() {
        assert_eq!(encode_key(key(KeyCode::Delete, KeyModifiers::NONE), false), b"\x1b[3~");
        assert_eq!(encode_key(key(KeyCode::PageDown, KeyModifiers::CONTROL), false), b"\x1b[6;5~");
        assert_eq!(encode_key(key(KeyCode::F(1), KeyModifiers::NONE), false), b"\x1bOP");
        assert_eq!(encode_key(key(KeyCode::F(5), KeyModifiers::NONE), false), b"\x1b[15~");
        assert_eq!(encode_key(key(KeyCode::F(12), KeyModifiers::NONE), false), b"\x1b[24~");
    }

    #[test]
    fn releases_send_nothing() {
        let mut release = key(KeyCode::Char('a'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert!(encode_key(release, false).is_empty());
    }

    #[test]
    fn paste_is_bracketed_when_asked() {
        assert_eq!(encode_paste("a\nb", false), b"a\rb");
        assert_eq!(encode_paste("x", true), b"\x1b[200~x\x1b[201~");
        // A paste can't close the bracket early and inject keys.
        assert_eq!(encode_paste("a\x1b[201~:q!", true), b"\x1b[200~a:q!\x1b[201~");
    }
}
