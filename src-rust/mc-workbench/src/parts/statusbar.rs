//! StatusBar with theme + search match count.

use mc_editor::Theme;
use ratatui::{prelude::*, widgets::Paragraph};

/// Parameters for [`StatusBar::render`], grouped to avoid too many arguments.
pub struct RenderParams<'a> {
    pub cursor_pos: Option<(usize, usize)>,
    pub mode: &'a str,
    pub filename: Option<&'a str>,
    pub theme: &'a Theme,
    pub search_count: usize,
}

pub struct StatusBar {
    pub git_branch: String,
    pub encoding: String,
    pub language: String,
    pub arena_mode: bool,
    pub replay_cursor: usize,
    pub replay_total: usize,
    pub bus_frames: usize,
}

impl Default for StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

impl StatusBar {
    pub fn new() -> Self {
        Self {
            git_branch: "main".into(),
            encoding: "UTF-8".into(),
            language: "Rust".into(),
            arena_mode: false,
            replay_cursor: 0,
            replay_total: 0,
            bus_frames: 0,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, params: RenderParams<'_>) {
        let RenderParams { cursor_pos, mode, filename, theme, search_count } = params;
        let (line, col) = cursor_pos.unwrap_or((0, 0));
        let mode_style = match mode {
            "NORMAL" => theme.get("ui.mode.normal"),
            "INSERT" => theme.get("ui.mode.insert"),
            "VISUAL" => theme.get("ui.mode.visual"),
            _ => theme.get("ui.mode.command"),
        };
        let fname = filename.unwrap_or("[untitled]");
        let search_info = if search_count > 0 {
            format!(" [{} matches]", search_count)
        } else {
            String::new()
        };

        let left = vec![
            Span::styled(format!(" {} ", mode), mode_style),
            Span::raw("  "),
            Span::styled(
                format!("Ln {}, Col {} ", line + 1, col + 1),
                theme.get("ui.text"),
            ),
            Span::styled("│ ", theme.get("comment")),
            Span::styled(&self.encoding, theme.get("ui.text")),
            Span::styled(" │ ", theme.get("comment")),
            Span::styled(&self.language, theme.get("ui.text")),
            Span::styled(&search_info, theme.get("diagnostic.info")),
            Span::styled(" │ ", theme.get("comment")),
            Span::styled(
                format!(
                    "Arena:{} Replay:{}/{} Bus:{}",
                    if self.arena_mode { "on" } else { "off" },
                    self.replay_cursor.saturating_add(1),
                    self.replay_total.max(1),
                    self.bus_frames
                ),
                theme.get("ui.text"),
            ),
        ];

        let right_text = format!(" {}  {} ", fname, self.git_branch);
        let left_len: usize = left.iter().map(|s| s.content.len()).sum();
        let right_len = right_text.len();
        let spacer = if area.width as usize > left_len + right_len {
            " ".repeat(area.width as usize - left_len - right_len)
        } else {
            String::new()
        };

        let mut spans = left;
        spans.push(Span::raw(spacer));
        spans.push(Span::styled(right_text, theme.get("ui.statusline")));

        let para = Paragraph::new(Line::from(spans)).style(theme.get("ui.statusline"));
        frame.render_widget(para, area);
    }
}
