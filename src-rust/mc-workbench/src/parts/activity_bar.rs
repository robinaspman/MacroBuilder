//! ActivityBar — VS Code's activitybar/part with theme support.

use mc_editor::Theme;
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityIcon {
    Explorer,
    Search,
    Git,
    Agents,
}

impl ActivityIcon {
    pub fn all() -> [ActivityIcon; 4] {
        [
            ActivityIcon::Explorer,
            ActivityIcon::Search,
            ActivityIcon::Git,
            ActivityIcon::Agents,
        ]
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Explorer => " E",
            Self::Search => " S",
            Self::Git => " G",
            Self::Agents => " A",
        }
    }
}

pub struct ActivityBar {
    pub active: ActivityIcon,
}

impl Default for ActivityBar {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityBar {
    pub fn new() -> Self {
        Self {
            active: ActivityIcon::Explorer,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, focused: bool, theme: &Theme) {
        let border_style = if focused {
            theme.get("ui.quickinput.border")
        } else {
            theme.get("ui.activitybar")
        };
        let block = Block::default()
            .borders(Borders::RIGHT)
            .border_style(border_style);

        let mut spans = Vec::new();
        for icon in ActivityIcon::all() {
            let style = if icon == self.active {
                theme.get("ui.activitybar.active")
            } else {
                theme.get("ui.activitybar")
            };
            spans.push(Span::styled(icon.symbol(), style));
            spans.push(Span::raw("\n"));
        }
        let para = Paragraph::new(Text::from_iter(spans))
            .block(block)
            .alignment(Alignment::Center);
        frame.render_widget(para, area);
    }
}
