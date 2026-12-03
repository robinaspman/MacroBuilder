//! Sidebar with theme support, real file tree, and chat panel.

use ignore::WalkBuilder;
use mc_editor::Theme;
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarView {
    Explorer,
    Search,
    Git,
    Agents,
}

impl SidebarView {
    pub fn title(self) -> &'static str {
        match self {
            Self::Explorer => "EXPLORER",
            Self::Search => "SEARCH",
            Self::Git => "SOURCE CONTROL",
            Self::Agents => "AGENTS",
        }
    }
}

/// A file tree entry.
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub depth: usize,
    pub icon: String,
    pub expanded: bool,
}

impl FileEntry {
    pub fn icon_for(name: &str, is_dir: bool) -> String {
        if is_dir {
            return " ".into();
        }
        let ext = name.rsplit('.').next().unwrap_or("");
        match ext {
            "rs" => " ".into(),
            "py" => " ".into(),
            "js" | "mjs" => " ".into(),
            "ts" | "tsx" => " ".into(),
            "go" => " ".into(),
            "toml" => "⚙".into(),
            "json" => " ".into(),
            "md" => " ".into(),
            "yml" | "yaml" => " ".into(),
            "lock" => " ".into(),
            "sh" | "bash" => "$".into(),
            "html" => " ".into(),
            "css" => " ".into(),
            "lua" => " ".into(),
            "vim" => " ".into(),
            "gitignore" | "gitmodules" => " ".into(),
            _ => " ".into(),
        }
    }
}

/// Chat message in the Agents panel.
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    pub timestamp: u64, // seconds since epoch
    pub model: Option<String>,
}

impl ChatMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            model: None,
        }
    }

    pub fn assistant(content: impl Into<String>, model: Option<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            model,
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            model: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
    System,
}

/// VSCode-style Chat Input.
#[derive(Debug, Clone)]
pub struct ChatInput {
    pub prompt: String,
    pub is_multiline: bool,
    pub context_lines: Vec<String>,
}

impl ChatInput {
    pub fn new() -> Self {
        Self {
            prompt: String::new(),
            is_multiline: false,
            context_lines: Vec::new(),
        }
    }

    pub fn add_context(&mut self, line: &str) {
        self.context_lines.push(line.to_string());
    }

    pub fn has_context(&self) -> bool {
        !self.context_lines.is_empty()
    }
}

impl Default for ChatInput {
    fn default() -> Self {
        Self::new()
    }
}

/// Chat session (VSCode-style).
#[derive(Debug, Clone)]
pub struct ChatSession {
    pub id: u64,
    pub messages: Vec<ChatMessage>,
    pub input: ChatInput,
    pub streaming: bool,
    pub pending_response: bool,
}

impl ChatSession {
    pub fn new() -> Self {
        Self {
            id: 1,
            messages: Vec::new(),
            input: ChatInput::new(),
            streaming: false,
            pending_response: false,
        }
    }

    pub fn add_user_message(&mut self, content: String) {
        self.messages.push(ChatMessage::user(content));
    }

    pub fn add_assistant_message(&mut self, content: String, model: Option<String>) {
        self.messages.push(ChatMessage::assistant(content, model));
    }

    pub fn stream_token(&mut self, token: &str) {
        if let Some(last) = self.messages.last_mut() {
            if last.role == ChatRole::Assistant {
                last.content.push_str(token);
            }
        }
    }

    pub fn clear_input(&mut self) {
        self.input = ChatInput::new();
    }
}

impl Default for ChatSession {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Sidebar {
    pub view: SidebarView,
    pub files: Vec<FileEntry>,
    pub list_state: ListState,
    pub expanded_dirs: std::collections::HashSet<PathBuf>,
    pub root_path: PathBuf,
    pub chat_messages: Vec<ChatMessage>,
    pub agent_status_lines: Vec<String>,
    pub search_query: String,
    pub chat_session: ChatSession,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl Sidebar {
    pub fn new() -> Self {
        let cwd = match std::env::current_dir() {
            Ok(path) => path,
            Err(_) => PathBuf::from("."),
        };
        let mut sidebar = Self {
            view: SidebarView::Explorer,
            files: Vec::new(),
            list_state: ListState::default().with_selected(Some(0)),
            expanded_dirs: std::collections::HashSet::new(),
            root_path: cwd.clone(),
            chat_messages: vec![ChatMessage::system(
                "MacroCoder AI Agents ready. Press <leader>aa to prompt.",
            )],
            agent_status_lines: vec![
                "Arena: off".to_string(),
                "No registered agent lanes yet.".to_string(),
            ],
            search_query: String::new(),
            chat_session: ChatSession::new(),
        };
        sidebar.scan_directory(&cwd);
        sidebar
    }

    /// Add a message to the chat session.
    pub fn chat_append(&mut self, role: ChatRole, content: String, model: Option<String>) {
        match role {
            ChatRole::User => self.chat_session.add_user_message(content),
            ChatRole::Assistant => self.chat_session.add_assistant_message(content, model),
            ChatRole::System => {
                self.chat_messages.push(ChatMessage::system(content));
            }
        }
    }

    /// Stream a token to the last assistant message.
    pub fn chat_stream(&mut self, token: &str) {
        self.chat_session.stream_token(token);
    }

    /// Get all chat messages including session history.
    pub fn chat_history(&self) -> Vec<&ChatMessage> {
        let mut all: Vec<&ChatMessage> = self.chat_messages.iter().collect();
        all.extend(self.chat_session.messages.iter());
        all
    }

    /// Start an AI response (streaming mode).
    pub fn chat_start_response(&mut self) {
        self.chat_session.pending_response = true;
        self.chat_session.streaming = true;
        self.chat_session
            .add_assistant_message(String::new(), Some("ollama".to_string()));
    }

    /// Toggle multiline chat input mode.
    pub fn chat_toggle_multiline(&mut self) {
        self.chat_session.input.is_multiline = !self.chat_session.input.is_multiline;
    }

    /// End the AI response.
    pub fn chat_end_response(&mut self) {
        self.chat_session.pending_response = false;
        self.chat_session.streaming = false;
    }

    pub fn next_view(&mut self) {
        self.view = match self.view {
            SidebarView::Explorer => SidebarView::Search,
            SidebarView::Search => SidebarView::Git,
            SidebarView::Git => SidebarView::Agents,
            SidebarView::Agents => SidebarView::Explorer,
        };
    }

    pub fn set_view(&mut self, view: SidebarView) {
        self.view = view;
    }

    /// Scan a directory and populate the file tree.
    pub fn scan_directory(&mut self, dir: &Path) {
        self.files.clear();
        self.root_path = dir.to_path_buf();

        // Use ignore crate to walk directory respecting .gitignore
        let walker = WalkBuilder::new(dir)
            .standard_filters(true)
            .hidden(true)
            .ignore(true)
            .git_global(true)
            .git_ignore(true)
            .git_exclude(true)
            .parents(true)
            .build();

        for entry in walker.flatten() {
            if entry.path().as_os_str() == dir.as_os_str() {
                continue;
            }
            let depth = entry.depth();
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue; };
            let is_dir = entry.path().is_dir();
            let icon = FileEntry::icon_for(&name, is_dir);

            self.files.push(FileEntry {
                name,
                path: entry.path().to_path_buf(),
                is_dir,
                depth,
                icon,
                expanded: self.expanded_dirs.contains(&entry.path().to_path_buf()),
            });
        }
    }

    /// Toggle directory expansion.
    pub fn toggle_expand(&mut self) {
        if let Some(idx) = self.list_state.selected() {
            if let Some(entry) = self.files.get(idx) {
                if entry.is_dir {
                    if self.expanded_dirs.contains(&entry.path) {
                        self.expanded_dirs.remove(&entry.path);
                    } else {
                        self.expanded_dirs.insert(entry.path.clone());
                    }
                    self.scan_directory(&self.root_path.clone());
                }
            }
        }
    }

    pub fn select_next(&mut self) {
        if self.files.is_empty() {
            self.list_state.select(None);
            return;
        }
        let current = self.list_state.selected().unwrap_or(0);
        let next = (current + 1).min(self.files.len().saturating_sub(1));
        self.list_state.select(Some(next));
    }

    pub fn select_prev(&mut self) {
        if self.files.is_empty() {
            self.list_state.select(None);
            return;
        }
        let current = self.list_state.selected().unwrap_or(0);
        let prev = current.saturating_sub(1);
        self.list_state.select(Some(prev));
    }

    /// Get the selected file path.
    pub fn selected_file(&self) -> Option<&Path> {
        self.list_state
            .selected()
            .and_then(|i| self.files.get(i))
            .map(|e| e.path.as_path())
    }

    /// Set files from external listing (fallback).
    pub fn set_files(&mut self, files: Vec<String>) {
        self.files = files
            .iter()
            .map(|f| {
                let path = self.root_path.join(f.trim());
                FileEntry {
                    name: f.clone(),
                    path: path.clone(),
                    is_dir: f.ends_with('/'),
                    depth: 0,
                    icon: FileEntry::icon_for(f.trim(), f.ends_with('/')),
                    expanded: false,
                }
            })
            .collect();
        self.list_state = ListState::default().with_selected(Some(0));
    }

    /// Add a chat message.
    pub fn add_chat_message(&mut self, role: ChatRole, content: String) {
        let msg = match role {
            ChatRole::User => ChatMessage::user(content),
            ChatRole::Assistant => ChatMessage::assistant(content, None),
            ChatRole::System => ChatMessage::system(content),
        };
        self.chat_messages.push(msg);
    }

    /// Replace AGENTS status telemetry lines.
    pub fn set_agent_status_lines(&mut self, lines: Vec<String>) {
        self.agent_status_lines = lines;
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, focused: bool, theme: &Theme) {
        let border_style = if focused {
            theme.get("ui.quickinput.border")
        } else {
            theme.get("ui.sidebar")
        };
        match self.view {
            SidebarView::Explorer => self.render_explorer(frame, area, border_style, theme),
            SidebarView::Search => self.render_search(frame, area, border_style, theme),
            SidebarView::Git => self.render_git(frame, area, border_style, theme),
            SidebarView::Agents => self.render_chat(frame, area, border_style, theme),
        }
    }

    fn render_explorer(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        border_style: Style,
        theme: &Theme,
    ) {
        let block = Block::default()
            .title(format!(" {} ", SidebarView::Explorer.title()))
            .borders(Borders::RIGHT)
            .border_style(border_style);

        let items: Vec<ListItem> = self
            .files
            .iter()
            .map(|entry| {
                let indent = "  ".repeat(entry.depth);
                let arrow = if entry.is_dir {
                    if entry.expanded {
                        "▼ "
                    } else {
                        "▶ "
                    }
                } else {
                    "  "
                };
                let display = format!("{}{}{} {}", indent, arrow, entry.icon, entry.name);

                let style = if entry.is_dir {
                    theme.get("ui.sidebar.directory")
                } else {
                    // Color by extension
                    let ext = entry.name.rsplit('.').next().unwrap_or("");
                    match ext {
                        "rs" => theme.get("ui.icon.rust"),
                        "py" => theme.get("ui.icon.python"),
                        "js" => theme.get("ui.icon.js"),
                        "ts" => theme.get("ui.icon.ts"),
                        "toml" => theme.get("ui.icon.toml"),
                        "json" => theme.get("ui.icon.json"),
                        "md" => theme.get("ui.icon.md"),
                        _ => theme.get("ui.sidebar.file"),
                    }
                };
                ListItem::new(display).style(style)
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_style(theme.get("ui.sidebar.selected"))
            .highlight_symbol(" ");
        frame.render_stateful_widget(list, area, &mut self.list_state);
    }

    fn render_search(&self, frame: &mut Frame, area: Rect, border_style: Style, theme: &Theme) {
        let block = Block::default()
            .title(" SEARCH ")
            .borders(Borders::RIGHT)
            .border_style(border_style);

        let mut lines = vec![
            Line::from(Span::styled(
                format!("> {}█", self.search_query),
                theme.get("ui.text"),
            )),
            Line::raw(""),
        ];

        if self.search_query.is_empty() {
            lines.push(Line::from(Span::styled(
                "Type to search files...",
                theme.get("comment"),
            )));
        } else {
            let q = self.search_query.to_lowercase();
            for entry in &self.files {
                if entry.name.to_lowercase().contains(&q) {
                    lines.push(Line::from(Span::styled(
                        format!("  {} {}", entry.icon, entry.name),
                        theme.get("ui.text"),
                    )));
                }
            }
            if lines.len() == 2 {
                lines.push(Line::from(Span::styled(
                    "No results found.",
                    theme.get("comment"),
                )));
            }
        }

        let para = Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false });
        frame.render_widget(para, area);
    }

    fn render_git(&self, frame: &mut Frame, area: Rect, border_style: Style, theme: &Theme) {
        let block = Block::default()
            .title(" SOURCE CONTROL ")
            .borders(Borders::RIGHT)
            .border_style(border_style);

        let lines = vec![
            Line::from(vec![Span::styled(
                "Changes (0)",
                theme.get("ui.text.focus"),
            )]),
            Line::raw(""),
            Line::from(Span::styled("No changes detected.", theme.get("comment"))),
            Line::raw(""),
            Line::from(vec![
                Span::styled("Branch: ", theme.get("comment")),
                Span::styled("main", theme.get("ui.text")),
            ]),
        ];

        let para = Paragraph::new(lines).block(block);
        frame.render_widget(para, area);
    }

    fn render_chat(&self, frame: &mut Frame, area: Rect, border_style: Style, theme: &Theme) {
        let block = Block::default()
            .title(" AGENTS ")
            .borders(Borders::RIGHT)
            .border_style(border_style);

        let mut lines = Vec::new();
        if !self.agent_status_lines.is_empty() {
            lines.push(Line::from(Span::styled(
                "Agent Telemetry",
                theme.get("ui.text.focus"),
            )));
            for status in &self.agent_status_lines {
                lines.push(Line::from(Span::styled(
                    format!("  {}", status),
                    theme.get("comment"),
                )));
            }
            lines.push(Line::raw(""));
        }
        for msg in &self.chat_messages {
            let (role_style, role_label, content_style) = match msg.role {
                ChatRole::User => (theme.get("ui.chat.user"), "You", theme.get("ui.text")),
                ChatRole::Assistant => (theme.get("ui.chat.assistant"), "AI", theme.get("ui.text")),
                ChatRole::System => (theme.get("ui.chat.system"), "System", theme.get("comment")),
            };

            lines.push(Line::from(vec![Span::styled(
                format!("{}: ", role_label),
                role_style,
            )]));

            // Word-wrap content
            for content_line in msg.content.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  {}", content_line),
                    content_style,
                )));
            }
            lines.push(Line::raw(""));
        }

        lines.push(Line::from(Span::styled(
            "── <leader>aa: prompt | <leader>ar: repair | <leader>af: fix fn ──",
            theme.get("comment"),
        )));

        let para = Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false });
        frame.render_widget(para, area);
    }
}
