//! Drawing hosted programs: each one's terminal screen, cell by cell, into a ratatui buffer, inside
//! a frame with its name; tabs over the area when one shows at a time, a grid when tiled.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Widget};

use crate::{HostLayout, HostManager, HostedSession};

fn color(value: vt100::Color) -> Color {
    match value {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

/// One hosted program's screen into ``area``; returns where its cursor is (when it shows one).
pub fn draw_screen(screen: &vt100::Screen, area: Rect, buf: &mut Buffer) -> Option<Position> {
    let (rows, cols) = screen.size();
    for row in 0..rows.min(area.height) {
        for col in 0..cols.min(area.width) {
            let Some(cell) = screen.cell(row, col) else { continue };
            if cell.is_wide_continuation() {
                continue; // the wide character before it covers this column
            }
            let mut modifier = Modifier::empty();
            if cell.bold() {
                modifier |= Modifier::BOLD;
            }
            if cell.dim() {
                modifier |= Modifier::DIM;
            }
            if cell.italic() {
                modifier |= Modifier::ITALIC;
            }
            if cell.underline() {
                modifier |= Modifier::UNDERLINED;
            }
            if cell.inverse() {
                modifier |= Modifier::REVERSED;
            }
            let style = Style::default().fg(color(cell.fgcolor())).bg(color(cell.bgcolor())).add_modifier(modifier);
            if let Some(target) = buf.cell_mut((area.x + col, area.y + row)) {
                let text = cell.contents();
                target.set_symbol(if text.is_empty() { " " } else { text });
                target.set_style(style);
            }
        }
    }
    if screen.hide_cursor() {
        return None;
    }
    let (row, col) = screen.cursor_position();
    (row < area.height && col < area.width).then(|| Position::new(area.x + col, area.y + row))
}

fn frame_title(session: &mut HostedSession, focused: bool) -> String {
    let state = match session.exit_code() {
        None => String::new(),
        Some(code) => format!(" · exited {code} (Ctrl-\\ x closes)"),
    };
    let marker = if focused { "▶ " } else { "" };
    format!(" {marker}{}{state} ", session.title)
}

/// One pane: a frame with the program's name, its screen inside, sized to fit (the program is told).
fn draw_pane(session: &mut HostedSession, area: Rect, buf: &mut Buffer, focused: bool, keys_here: bool) -> Option<Position> {
    let accent = if focused { Color::Cyan } else { Color::DarkGray };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(if focused { BorderType::Thick } else { BorderType::Rounded })
        .border_style(Style::default().fg(accent))
        .title(frame_title(session, focused));
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.width == 0 || inner.height == 0 {
        return None;
    }
    session.resize(inner.height, inner.width);
    let cursor = draw_screen(session.screen(), inner, buf);
    if keys_here { cursor } else { None }
}

/// Every hosted program into ``area``. ``keys_here``: the hosts have the keyboard (the active pane
/// shows its cursor). Returns the cursor position to show, if any.
pub fn draw_hosts(manager: &mut HostManager, area: Rect, buf: &mut Buffer, keys_here: bool) -> Option<Position> {
    if manager.is_empty() || area.height < 3 {
        return None;
    }
    let active = manager.active_index();
    match manager.layout {
        HostLayout::Tabs => {
            let tabs = Rect::new(area.x, area.y, area.width, 1);
            let mut x = tabs.x;
            for (index, session) in manager.sessions().iter().enumerate() {
                let label = format!(" {} {} ", index + 1, session.title);
                let style = if index == active {
                    Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray).bg(Color::Black)
                };
                let room = (tabs.x + tabs.width).saturating_sub(x);
                if room == 0 {
                    break;
                }
                buf.set_stringn(x, tabs.y, &label, room as usize, style);
                x += (label.chars().count() as u16).min(room);
            }
            let hint = " Ctrl-\\ then: n back · ] [ switch · t tile · x close ";
            let hint_len = hint.chars().count() as u16;
            if x + hint_len < tabs.x + tabs.width {
                buf.set_string(tabs.x + tabs.width - hint_len, tabs.y, hint, Style::default().fg(Color::DarkGray));
            }
            let body = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
            let session = manager.active_mut()?;
            draw_pane(session, body, buf, keys_here, keys_here)
        }
        HostLayout::Tiled => {
            let count = manager.len() as u16;
            // Columns first (editors want height); a second row once there are more than three.
            let rows_n = if count > 3 { 2 } else { 1 };
            let cols_n = count.div_ceil(rows_n);
            let mut cursor = None;
            for (index, session) in manager.sessions_mut().iter_mut().enumerate() {
                let index = index as u16;
                let (r, c) = (index / cols_n, index % cols_n);
                let in_row = if r == rows_n - 1 { count - r * cols_n } else { cols_n };
                let w = area.width / in_row.max(1);
                let h = area.height / rows_n;
                let x = area.x + c * w;
                let y = area.y + r * h;
                let w = if c == in_row - 1 { area.x + area.width - x } else { w };
                let h = if r == rows_n - 1 { area.y + area.height - y } else { h };
                let focused = usize::from(index) == active;
                if let Some(at) = draw_pane(session, Rect::new(x, y, w, h), buf, focused, keys_here && focused) {
                    cursor = Some(at);
                }
            }
            cursor
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_drawn_with_its_colors_and_cursor() {
        let mut parser = vt100::Parser::new(4, 20, 0);
        parser.process(b"plain \x1b[1;31mred\x1b[0m\r\nsecond\x1b[2;3H");
        let area = Rect::new(2, 1, 20, 4);
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 6));
        let cursor = draw_screen(parser.screen(), area, &mut buf);
        let line: String = (2..13).map(|x| buf[(x, 1)].symbol().to_string()).collect();
        assert_eq!(line, "plain red  ");
        assert_eq!(buf[(8, 1)].fg, Color::Indexed(1));
        assert!(buf[(8, 1)].modifier.contains(Modifier::BOLD));
        assert_eq!(cursor, Some(Position::new(4, 2)), "row 2, column 3 (1-based) inside the area");
    }

    #[test]
    fn a_hidden_cursor_stays_hidden_and_wide_characters_take_two_columns() {
        let mut parser = vt100::Parser::new(2, 10, 0);
        parser.process("界x\x1b[?25l".as_bytes());
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        assert_eq!(draw_screen(parser.screen(), Rect::new(0, 0, 10, 2), &mut buf), None);
        assert_eq!(buf[(0, 0)].symbol(), "界");
        assert_eq!(buf[(2, 0)].symbol(), "x");
    }
}
