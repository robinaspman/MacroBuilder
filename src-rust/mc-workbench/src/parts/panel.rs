//! Panel with theme support.

use mc_editor::Theme;
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, List, ListItem, Tabs},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTab {
    Terminal,
    Output,
    Problems,
    Arena,
    Replay,
}
impl PanelTab {
    pub fn title(self) -> &'static str {
        match self {
            Self::Terminal => "TERMINAL",
            Self::Output => "OUTPUT",
            Self::Problems => "PROBLEMS",
            Self::Arena => "ARENA",
            Self::Replay => "REPLAY",
        }
    }
    pub fn all() -> [PanelTab; 5] {
        [
            PanelTab::Terminal,
            PanelTab::Output,
            PanelTab::Problems,
            PanelTab::Arena,
            PanelTab::Replay,
        ]
    }
}

pub struct Panel {
    pub active_tab: PanelTab,
    pub terminal_lines: Vec<String>,
    pub output_lines: Vec<String>,
    pub problems_lines: Vec<String>,
    pub arena_lines: Vec<String>,
    pub replay_lines: Vec<String>,
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    pub fn new() -> Self {
        Self {
            active_tab: PanelTab::Terminal,
            terminal_lines: vec![
                "$ cargo check --workspace".into(),
                "   Compiling mc-editor v0.1.0".into(),
                "   Finished dev [unoptimized + debuginfo]".into(),
                "$ _".into(),
            ],
            output_lines: vec!["[Info] MacroCoder IDE started".into()],
            problems_lines: vec!["No problems detected.".into()],
            arena_lines: vec![
                "Arena mode inactive.".into(),
                "Use Macrostack/AI commands to register agent lanes.".into(),
                "Ctrl+[ / Ctrl+] cycles arena lanes.".into(),
            ],
            replay_lines: vec![
                "No replay timeline yet.".into(),
                "Recorded edits will appear here.".into(),
                "Ctrl+Left/Right step; PgUp/PgDn jump; Home/End bounds.".into(),
            ],
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, focused: bool, theme: &Theme) {
        let border_style = if focused {
            theme.get("ui.quickinput.border")
        } else {
            theme.get("ui.panel")
        };
        let tab_titles: Vec<Line> = PanelTab::all()
            .iter()
            .map(|tab| {
                let style = if *tab == self.active_tab {
                    theme.get("ui.panel.tab.active")
                } else {
                    theme.get("ui.panel.tab")
                };
                Line::from(Span::styled(format!(" {} ", tab.title()), style))
            })
            .collect();
        let tabs = Tabs::new(tab_titles)
            .select(
                PanelTab::all()
                    .iter()
                    .position(|t| *t == self.active_tab)
                    .unwrap_or(0),
            )
            .style(theme.get("ui.background"))
            .divider("│");
        let tab_h = 1u16;
        let content_area = Rect::new(
            area.x,
            area.y + tab_h,
            area.width,
            area.height.saturating_sub(tab_h),
        );
        frame.render_widget(tabs, Rect::new(area.x, area.y, area.width, tab_h));
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(border_style);

        let lines = match self.active_tab {
            PanelTab::Terminal => &self.terminal_lines,
            PanelTab::Output => &self.output_lines,
            PanelTab::Problems => &self.problems_lines,
            PanelTab::Arena => &self.arena_lines,
            PanelTab::Replay => &self.replay_lines,
        };
        let items: Vec<ListItem> = lines
            .iter()
            .map(|l| {
                let style = if self.active_tab == PanelTab::Problems {
                    if l.starts_with("E ") {
                        theme.get("diagnostic.error")
                    } else if l.starts_with("W ") {
                        theme.get("diagnostic.warning")
                    } else if l.starts_with("I ") {
                        theme.get("diagnostic.info")
                    } else {
                        theme.get("diagnostic.hint")
                    }
                } else if self.active_tab == PanelTab::Arena {
                    if l.starts_with("agent#") {
                        theme.get("ui.text.focus")
                    } else {
                        theme.get("ui.text")
                    }
                } else if self.active_tab == PanelTab::Replay {
                    if l.starts_with('>') {
                        theme.get("ui.text.focus")
                    } else {
                        theme.get("ui.text")
                    }
                } else {
                    theme.get("ui.text")
                };
                ListItem::new(l.as_str()).style(style)
            })
            .collect();
        let list = List::new(items).block(block);
        frame.render_widget(list, content_area);
    }
}
