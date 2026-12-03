//! Workbench layout — VS Code's layout.ts reimplemented for TUI
//!
//! Manages the 7 VS Code parts + Helix components:
//! TITLEBAR, ACTIVITYBAR, SIDEBAR, EDITOR, PANEL, STATUSBAR, QUICKINPUT
//! + Tree (splits), Registers, Search, Keymap, Theme, Gutter

use mc_commands::CommandRegistry;
use mc_editor::{
    inline::InlineCompletion, AutoPairs, Buffer, Gutter, Keymap, KeymapMode, Registers,
    SearchEngine, Theme,
};

use crate::safe_io::{read_text_bounded, validate_shell_command, write_text_atomic_bounded, MAX_TEXT_PREVIEW_BYTES};
use crate::parts::{
    activity_bar::ActivityBar,
    editor_area::{EditorArea, EditorRenderContext},
    panel::{Panel, PanelTab},
    quickinput::QuickInput,
    sidebar::{Sidebar, SidebarView},
    statusbar::{RenderParams as StatusBarRenderParams, StatusBar},
};

/// Which part of the workbench has focus (mirrors VS Code's focus management).
fn safe_context_filename(path: Option<&std::path::PathBuf>) -> String {
    let raw = match path {
        Some(path) => path.display().to_string(),
        None => String::from("[unsaved-buffer]"),
    };
    raw.chars()
        .filter(|ch| !ch.is_control())
        .take(512)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedPart {
    Editor,
    Sidebar,
    Panel,
    ActivityBar,
    QuickInput,
    /// A hosted IDE (Neovim, Helix, a coding agent…) has the keyboard: keys go to it, Ctrl-\ is ours.
    Host,
}

/// VS Code-style workbench state with Helix integration.
pub struct WorkbenchLayout {
    // VS Code parts
    pub activity_bar: ActivityBar,
    pub sidebar: Sidebar,
    pub editor_area: EditorArea,
    pub panel: Panel,
    pub statusbar: StatusBar,
    pub quickinput: QuickInput,

    // Helix components
    pub command_registry: CommandRegistry,
    pub keymaps: std::collections::HashMap<KeymapMode, Keymap>,
    pub registers: Registers,
    pub search: SearchEngine,
    pub auto_pairs: AutoPairs,
    pub gutter: Gutter,
    pub theme: Theme,

    // State
    pub sidebar_visible: bool,
    pub panel_visible: bool,
    pub focused: FocusedPart,
    pub should_quit: bool,
    pub mode: KeymapMode,
    pub arena_mode: bool,

    // MacroCoder Terminal/IDE dual-pane dock state (v155)
    pub terminal_host_focus_requested: bool,
    pub ide_sidecar_visible: bool,
    pub ide_sidecar_collapsed: bool,
    pub ide_sidecar_animation: String,

    // Agent lane registry for arena mode
    pub agent_lanes: std::collections::HashMap<u64, AgentLaneState>,
    pub active_lane: Option<u64>,

    // Inline completion state
    pub inline: InlineCompletion,

    // Other IDEs running inside MacroBuilder (mc-host): shown in the editor area while host_view.
    pub hosts: mc_host::HostManager,
    pub host_view: bool,
    /// Where the editor area was last drawn: a newly hosted program starts at that size.
    pub editor_rect: ratatui::layout::Rect,
    /// Vibe coding: the editor (following the AIs' edits) beside the hosted agents.
    pub vibe_split: bool,
    /// The AIs' vim edits (mc-host's journal): each one opens the file at the changed lines.
    pub ai_journal: mc_host::vimedit::JournalFollower,
}

/// Agent lane state for arena mode
#[derive(Debug, Clone)]
pub struct AgentLaneState {
    pub agent_id: u64,
    pub name: String,
    pub color: [f32; 3],
    pub active: bool,
    pub ops_processed: u64,
    pub tokens_generated: u64,
}

impl WorkbenchLayout {
    pub fn new(command_registry: CommandRegistry) -> Self {
        let mut layout = Self {
            activity_bar: ActivityBar::new(),
            sidebar: Sidebar::new(),
            editor_area: EditorArea::new(),
            panel: Panel::new(),
            statusbar: StatusBar::new(),
            quickinput: QuickInput::new(),

            command_registry,
            keymaps: std::collections::HashMap::from([
                (
                    KeymapMode::Normal,
                    mc_editor::keymap::default_normal_keymap(),
                ),
                (
                    KeymapMode::Insert,
                    mc_editor::keymap::default_insert_keymap(),
                ),
                (
                    KeymapMode::Select,
                    mc_editor::keymap::default_select_keymap(),
                ),
                (
                    KeymapMode::Block,
                    mc_editor::keymap::default_select_keymap(),
                ),
            ]),
            registers: Registers::new(),
            search: SearchEngine::new(),
            auto_pairs: AutoPairs::default(),
            gutter: Gutter::new(),
            theme: Theme::default_dark(),

            sidebar_visible: true,
            panel_visible: false,
            focused: FocusedPart::Editor,
            should_quit: false,
            mode: KeymapMode::Normal,
            arena_mode: false,
            terminal_host_focus_requested: false,
            ide_sidecar_visible: true,
            ide_sidecar_collapsed: false,
            ide_sidecar_animation: "outward-right-default".to_string(),
            agent_lanes: std::collections::HashMap::new(),
            active_lane: None,
            inline: InlineCompletion::new(),
            hosts: mc_host::HostManager::new(),
            host_view: false,
            editor_rect: ratatui::layout::Rect::new(0, 0, 100, 30),
            vibe_split: true,
            ai_journal: mc_host::vimedit::JournalFollower::new(),
        };

        // Seed with a welcome buffer
        layout
            .editor_area
            .open_buffer(None, Buffer::new(WELCOME_TEXT));

        layout
    }

    /// Open a file in the editor area.
    pub fn open_file(&mut self, path: std::path::PathBuf) -> anyhow::Result<()> {
        let content = read_text_bounded(&path, MAX_TEXT_PREVIEW_BYTES)?;
        let buf = Buffer::from_file(path.clone(), &content);
        self.editor_area.open_buffer(Some(path), buf);
        self.focused = FocusedPart::Editor;
        Ok(())
    }

    /// Save the active buffer to its file.
    pub fn save_active_buffer(&mut self) -> anyhow::Result<()> {
        if let Some(tab) = self.editor_area.tabs.get(self.editor_area.active_tab) {
            if let Some(ref path) = tab.path {
                write_text_atomic_bounded(path, &tab.buffer.text(), MAX_TEXT_PREVIEW_BYTES)?;
                return Ok(());
            }
        }
        anyhow::bail!("No file to save")
    }

    /// Toggle command palette (VS Code Ctrl+Shift+P).
    pub fn toggle_command_palette(&mut self) {
        self.quickinput.visible = !self.quickinput.visible;
        if self.quickinput.visible {
            self.quickinput.query.clear();
            self.quickinput.update_completions(&self.command_registry);
            self.focused = FocusedPart::QuickInput;
        } else {
            self.focused = FocusedPart::Editor;
        }
    }

    /// Toggle sidebar (VS Code Ctrl+B).
    pub fn toggle_sidebar(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
    }

    /// Toggle panel (VS Code Ctrl+J).
    pub fn toggle_panel(&mut self) {
        self.panel_visible = !self.panel_visible;
    }

    /// v155: Request focus back to MacroCoder Terminal without destroying IDE state.
    pub fn focus_macrocoder_terminal(&mut self) {
        self.terminal_host_focus_requested = true;
        self.ide_sidecar_animation = "focus-terminal".to_string();
    }

    /// v155: Focus MacroBuilder on the right side, restoring it if needed.
    pub fn focus_macrocoder_ide(&mut self) {
        self.terminal_host_focus_requested = false;
        self.ide_sidecar_visible = true;
        self.ide_sidecar_collapsed = false;
        self.ide_sidecar_animation = "expand-outward".to_string();
        self.focused = FocusedPart::Editor;
    }

    /// v155: Collapse the IDE inward toward MacroCoder Terminal.
    pub fn collapse_ide_inward(&mut self) {
        self.ide_sidecar_visible = false;
        self.ide_sidecar_collapsed = true;
        self.ide_sidecar_animation = "collapse-inward".to_string();
        self.terminal_host_focus_requested = true;
    }

    /// v155: Expand the IDE outward from MacroCoder Terminal.
    pub fn expand_ide_outward(&mut self) {
        self.ide_sidecar_visible = true;
        self.ide_sidecar_collapsed = false;
        self.ide_sidecar_animation = "expand-outward".to_string();
        self.terminal_host_focus_requested = false;
        self.focused = FocusedPart::Editor;
    }

    /// Run a terminal command and show output.
    pub fn run_terminal_command(&mut self, cmd: &str) {
        self.panel_visible = true;
        self.panel.active_tab = PanelTab::Terminal;
        self.panel.terminal_lines.clear();
        self.panel.terminal_lines.push(format!("$ {}", cmd));
        self.panel.terminal_lines.push("[Running...]".to_string());

        let output = validate_shell_command(cmd, 4096).and_then(|_| {
            let mut command = std::process::Command::new("sh");
            command
                .arg("-c")
                .arg(cmd)
                .stdin(std::process::Stdio::null())
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("LC_ALL", "C")
                .env("NO_COLOR", "1");
            command.output()
        });

        match output {
            Ok(out) => {
                let stdout = utf8_or_escaped_v64(&out.stdout);
                let stderr = utf8_or_escaped_v64(&out.stderr);
                for line in stdout.lines().take(50) {
                    self.panel.terminal_lines.push(line.to_string());
                }
                if !stderr.is_empty() {
                    for line in stderr.lines().take(10) {
                        self.panel.terminal_lines.push(format!("[stderr] {}", line));
                    }
                }
                if out.status.success() {
                    self.panel.terminal_lines.push("[Done]".to_string());
                } else {
                    self.panel
                        .terminal_lines
                        .push(format!("[Exit code: {:?}]", out.status.code()));
                }
            }
            Err(e) => {
                self.panel.terminal_lines.push(format!("[Error] {}", e));
            }
        }
    }

    /// Cycle sidebar view.
    pub fn next_sidebar_view(&mut self) {
        self.sidebar.next_view();
    }

    /// Open search panel with query.
    pub fn open_search(&mut self) {
        self.quickinput.visible = true;
        self.quickinput.query.clear();
        self.quickinput.prompt = Some("/".into());
        self.focused = FocusedPart::QuickInput;
    }

    /// Execute search on current buffer.
    pub fn execute_search(&mut self) {
        if let Some(buf) = self.editor_area.active_buffer() {
            let text = buf.doc.slice(..);
            // search needs mut borrow, so clone and reapply
            let mut search = SearchEngine::new();
            search.query = self.quickinput.query.clone();
            search.search(text);

            if let Some(m) = search.find_next(0) {
                if let Some(buf) = self.editor_area.active_buffer_mut() {
                    buf.selection = mc_editor::Selection::point(m.start);
                }
            }
            self.search = search;
        }
        self.quickinput.visible = false;
        self.focused = FocusedPart::Editor;
    }

    /// Search next match.
    pub fn search_next(&mut self) {
        if let Some(buf) = self.editor_area.active_buffer() {
            let cursor = buf.selection.primary().cursor();
            let text = buf.doc.slice(..);
            let mut search = self.search.clone();
            search.search(text);
            if let Some(m) = search.find_next(cursor + 1) {
                if let Some(buf) = self.editor_area.active_buffer_mut() {
                    buf.selection = mc_editor::Selection::point(m.start);
                }
            }
            self.search = search;
        }
    }

    /// Search previous match.
    pub fn search_prev(&mut self) {
        if let Some(buf) = self.editor_area.active_buffer() {
            let cursor = buf.selection.primary().cursor();
            let text = buf.doc.slice(..);
            let mut search = self.search.clone();
            search.search(text);
            if let Some(m) = search.find_prev(cursor) {
                if let Some(buf) = self.editor_area.active_buffer_mut() {
                    buf.selection = mc_editor::Selection::point(m.start);
                }
            }
            self.search = search;
        }
    }

    /// Yank current selection to register.
    pub fn yank_selection(&mut self) {
        if let Some(buf) = self.editor_area.active_buffer() {
            if let Some(text) = buf.selected_text() {
                self.registers.write('"', vec![text]);
            }
        }
    }

    /// Paste from register.
    pub fn paste_after(&mut self) {
        if let Some(text) = self.registers.last_yank() {
            if let Some(buf) = self.editor_area.active_buffer_mut() {
                buf.insert(text);
            }
        }
    }

    /// Split editor horizontally.
    pub fn split_horizontal(&mut self) {
        if let Some(buf) = self.editor_area.active_buffer() {
            let content = buf.text();
            let path = buf.path.clone();
            self.editor_area.open_buffer(path, Buffer::new(&content));
        }
    }

    /// Split editor vertically (opens same file in new tab for now).
    pub fn split_vertical(&mut self) {
        self.split_horizontal();
    }

    /// Trigger AI inline completion.
    pub fn trigger_inline_completion(
        &mut self,
        provider: &dyn mc_editor::ai_keybindings::AiProvider,
    ) {
        if let Some(buf) = self.editor_area.active_buffer() {
            let cursor = buf.selection.primary().cursor();
            let line_idx = buf.doc.char_to_line(cursor);
            let line_start = buf.doc.line_to_char(line_idx);
            let prefix = buf.doc.slice(line_start..cursor).to_string();

            if prefix.len() >= 2 {
                let filename = safe_context_filename(buf.path.as_ref());
                let context = mc_ai::build_editor_context(
                    &filename,
                    "rust",
                    line_idx,
                    cursor - line_start,
                    None,
                    vec![],
                );
                let completions = provider.complete(&prefix, &context);

                if !completions.is_empty() {
                    let suggestions = completions
                        .into_iter()
                        .map(|c| mc_editor::inline::InlineSuggestion {
                            text: c.insert_text,
                            label: c.label,
                            detail: Some(c.detail),
                            source: mc_editor::inline::InlineSource::AI,
                            confidence: c.confidence,
                            replace_range: None,
                        })
                        .collect();
                    self.inline.show(suggestions, (line_start, cursor));
                }
            }
        }
    }

    /// Accept inline completion.
    pub fn accept_inline_completion(&mut self) -> bool {
        if let Some(text) = self.inline.accept() {
            if let Some(buf) = self.editor_area.active_buffer_mut() {
                buf.insert(&text);
                return true;
            }
        }
        false
    }

    /// Cycle inline completion.
    pub fn cycle_inline_completion(&mut self, next: bool) {
        if next {
            self.inline.next();
        } else {
            self.inline.prev();
        }
    }

    /// Check if inline completion is visible.
    pub fn is_inline_visible(&self) -> bool {
        self.inline.state.is_visible()
    }

    /// Enable Arena mode boiling room layout
    pub fn enable_arena_mode(&mut self, agent_count: usize) {
        self.arena_mode = true;
        self.sidebar_visible = true;
        self.panel_visible = true;
        self.sidebar.set_view(SidebarView::Agents);
        self.panel.active_tab = PanelTab::Arena;
        let palette: [[f32; 3]; 6] = [
            [0.22, 0.52, 0.96],
            [0.17, 0.72, 0.52],
            [0.95, 0.56, 0.12],
            [0.71, 0.36, 0.95],
            [0.93, 0.23, 0.43],
            [0.13, 0.74, 0.81],
        ];
        self.editor_area.highlight_stack.clear_ai_lanes();
        for idx in 0..agent_count.max(1) {
            let agent_id = (idx as u64) + 1;
            let tint = palette[idx % palette.len()];
            self.editor_area.register_agent_lane(agent_id, tint);
        }
        while self.editor_area.tabs.len() < agent_count.max(2) {
            self.split_horizontal();
        }
        for (idx, tab) in self
            .editor_area
            .tabs
            .iter_mut()
            .take(agent_count.max(2))
            .enumerate()
        {
            if tab.path.is_none() {
                tab.title = format!("Lane-{}", idx + 1);
            }
        }
        self.editor_area.active_tab = 0;
        self.panel.arena_lines = vec![
            format!("Arena mode enabled with {} agent lanes", agent_count),
            "Live lane and edit metrics are shown here.".to_string(),
        ];
    }

    pub fn cycle_arena_lane(&mut self, forward: bool) {
        if !self.arena_mode || self.editor_area.tabs.is_empty() {
            return;
        }
        if forward {
            self.editor_area.next_tab();
        } else {
            self.editor_area.prev_tab();
        }
        self.panel_visible = true;
        self.panel.active_tab = PanelTab::Arena;
        self.focused = FocusedPart::Editor;
    }

    /// Render the full workbench with theme.
    pub fn render(&mut self, frame: &mut ratatui::Frame) {
        let area = frame.area();

        // Compute layout regions (VS Code's layout calculation)
        let titlebar_h = 1u16;
        let statusbar_h = 1u16;
        let activitybar_w = 1u16;
        let sidebar_w: u16 = if self.sidebar_visible {
            if self.arena_mode {
                38
            } else {
                30
            }
        } else {
            0
        };
        let panel_h: u16 = if self.panel_visible {
            if self.arena_mode {
                16
            } else {
                12
            }
        } else {
            0
        };
        let quickinput_h: u16 = if self.quickinput.visible { 8 } else { 0 };

        let content_h = area
            .height
            .saturating_sub(titlebar_h)
            .saturating_sub(statusbar_h)
            .saturating_sub(quickinput_h);

        let editor_h = content_h.saturating_sub(panel_h);

        // ── TitleBar ──────────────────────────────────────────
        let titlebar_rect = ratatui::layout::Rect::new(0, 0, area.width, titlebar_h);
        render_titlebar(frame, titlebar_rect, &self.theme, self.hosts.len());

        // ── ActivityBar + Sidebar + Editor ────────────────────
        let y_main = titlebar_h;
        self.editor_area.inline_state = self.inline.state;
        self.editor_area.inline_ghost_text = self.inline.ghost_text().map(ToString::to_string);
        if self.sidebar_visible {
            let ab_rect = ratatui::layout::Rect::new(0, y_main, activitybar_w, editor_h);
            self.activity_bar.render(
                frame,
                ab_rect,
                self.focused == FocusedPart::ActivityBar,
                &self.theme,
            );

            let sb_rect = ratatui::layout::Rect::new(activitybar_w, y_main, sidebar_w, editor_h);
            self.sidebar.render(
                frame,
                sb_rect,
                self.focused == FocusedPart::Sidebar,
                &self.theme,
            );

            let ea_x = activitybar_w + sidebar_w;
            let ea_w = area.width.saturating_sub(ea_x);
            let ea_rect = ratatui::layout::Rect::new(ea_x, y_main, ea_w, editor_h);
            self.render_editor_or_hosts(frame, ea_rect);
        } else {
            let ea_rect = ratatui::layout::Rect::new(
                activitybar_w,
                y_main,
                area.width.saturating_sub(activitybar_w),
                editor_h,
            );
            self.activity_bar.render(
                frame,
                ratatui::layout::Rect::new(0, y_main, activitybar_w, editor_h),
                self.focused == FocusedPart::ActivityBar,
                &self.theme,
            );
            self.render_editor_or_hosts(frame, ea_rect);
        }

        // ── Command Palette / Search ──────────────────────────
        if self.quickinput.visible {
            let qi_rect = ratatui::layout::Rect::new(
                area.width / 4,
                titlebar_h,
                area.width / 2,
                quickinput_h,
            );
            self.quickinput.render(frame, qi_rect, &self.theme);
        }

        // ── Panel ────────────────────────────────────────────
        if self.panel_visible {
            let panel_y = titlebar_h + editor_h;
            let panel_rect = ratatui::layout::Rect::new(0, panel_y, area.width, panel_h);
            self.panel.render(
                frame,
                panel_rect,
                self.focused == FocusedPart::Panel,
                &self.theme,
            );
        }

        // ── StatusBar ────────────────────────────────────────
        let sb_rect = ratatui::layout::Rect::new(
            0,
            area.height.saturating_sub(statusbar_h),
            area.width,
            statusbar_h,
        );
        let primary = self.editor_area.active_buffer().map(|b| {
            let sel = b.selection.primary();
            let line = b.doc.char_to_line(sel.cursor());
            let col = sel.cursor() - b.doc.line_to_char(line);
            (line, col)
        });
        let mode_str = if self.focused == FocusedPart::Host {
            "HOSTED"
        } else { match self.mode {
            KeymapMode::Normal => "NORMAL",
            KeymapMode::Insert => "INSERT",
            KeymapMode::Select => "VISUAL",
            KeymapMode::Block => "V-BLOCK",
        } };
        self.statusbar.render(
            frame,
            sb_rect,
            StatusBarRenderParams {
                cursor_pos: primary,
                mode: mode_str,
                filename: self.editor_area.active_tab_title().as_deref(),
                theme: &self.theme,
                search_count: self.search.match_count(),
            },
        );
    }
}

const WELCOME_TEXT: &str = "\
// ┌──────────────────────────────────────────────────────────┐
// │  MacroCoder IDE — AI-Native Code Editor                  │
// │                                                          │
// │  Architecture:                                           │
// │    VS Code services  → Rust traits (mc-services)         │
// │    Helix editor      → Rust crates (mc-editor)           │
// │    Lapce networking  → Rust crates (mc-rpc, mc-proxy)    │
// │                                                          │
// │  Keybindings:                                            │
// │    Ctrl+P        Command Palette                         │
// │    Ctrl+/        Search                                  │
// │    Ctrl+B        Toggle Sidebar                          │
// │    Ctrl+J        Toggle Terminal Panel                   │
// │    Ctrl+M        Open Problems Panel                     │
// │    Ctrl+Shift+A  Enable Arena Mode                       │
// │    Ctrl+R        Open Replay Panel                        │
// │    Ctrl+Space    Async AI Inline Completion               │
// │    Ctrl+Tab      Switch Sidebar View                     │
// │    Ctrl+W        Split Editor                            │
// │    Ctrl+\\        Hosted IDEs: Neovim, Helix, agents…     │
// │    Ctrl+\\ then n  back · ] [ switch · t tile · x close   │
// │    Left/Right   Focus Terminal / IDE                    │
// │    Left×2/Right×2 Hide / show IDE right dock             │
// │    Ctrl+Q        Quit                                    │
// │    Escape        Normal mode                             │
// │    i            Insert mode                              │
// │    v            Visual mode                              │
// │    Ctrl+Q        Quit                                    │
// └──────────────────────────────────────────────────────────┘
";

impl WorkbenchLayout {
    /// The editor area shows the editor, or the hosted IDEs while host view is on.
    fn render_editor_or_hosts(&mut self, frame: &mut ratatui::Frame, rect: ratatui::layout::Rect) {
        if self.host_view && !self.hosts.is_empty() {
            let keys_here = self.focused == FocusedPart::Host && !self.quickinput.visible;
            // Vibe split: the code the AIs are editing on the left, the agents on the right.
            let (code, hosts) = if self.vibe_split && rect.width >= 90 {
                let left = rect.width * 2 / 5;
                (
                    Some(ratatui::layout::Rect::new(rect.x, rect.y, left, rect.height)),
                    ratatui::layout::Rect::new(rect.x + left, rect.y, rect.width - left, rect.height),
                )
            } else {
                (None, rect)
            };
            self.editor_rect = hosts;
            if let Some(code) = code {
                self.editor_area.render(
                    frame,
                    code,
                    self.focused == FocusedPart::Editor,
                    EditorRenderContext { mode: self.mode, theme: &self.theme, gutter: &self.gutter, search: &self.search },
                );
            }
            let cursor = mc_host::render::draw_hosts(&mut self.hosts, hosts, frame.buffer_mut(), keys_here);
            if let Some(at) = cursor {
                frame.set_cursor_position(at);
            }
            return;
        }
        self.editor_rect = rect;
        self.editor_area.render(
            frame,
            rect,
            self.focused == FocusedPart::Editor,
            EditorRenderContext { mode: self.mode, theme: &self.theme, gutter: &self.gutter, search: &self.search },
        );
    }
}

/// Render the title bar with theme.
fn render_titlebar(frame: &mut ratatui::Frame, area: ratatui::layout::Rect, theme: &Theme, hosted: usize) {
    use ratatui::{prelude::*, widgets::Paragraph};
    let theme_info = format!("[{}] ", theme.name);
    let hosted_info = match hosted {
        0 => String::new(),
        1 => "· 1 IDE hosted (Ctrl-\\) ".to_string(),
        n => format!("· {n} IDEs hosted (Ctrl-\\) "),
    };
    let title = Paragraph::new(Line::from(vec![
        Span::styled(" MacroCoder ", theme.get("ui.titlebar.title")),
        Span::styled("IDE ", theme.get("ui.text")),
        Span::styled(theme_info, theme.get("comment")),
        Span::styled(hosted_info, theme.get("ui.text")),
    ]))
    .style(theme.get("ui.titlebar"));
    frame.render_widget(title, area);
}


fn utf8_or_escaped_v64(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(value) => value.to_string(),
        Err(_) => bytes
            .iter()
            .flat_map(|byte| std::ascii::escape_default(*byte))
            .map(char::from)
            .collect(),
    }
}
