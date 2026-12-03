//! EditorArea — VS Code's editor/part with Helix Gutter + Search + Theme

use mc_editor::{
    delta_render::{DeltaRenderer, RenderDelta},
    highlight_line_to_spans, Buffer, Gutter, Highlight, HighlightRange, HighlightStack,
    InlineState, KeymapMode, Language, SearchEngine,
    Theme,
};

const MAX_RENDER_LINE_CHARS: usize = 8_192;

fn bounded_render_line(buffer: &Buffer, line_idx: usize) -> String {
    match buffer.line_text(line_idx) {
        Some(line) => line.chars().take(MAX_RENDER_LINE_CHARS).collect(),
        None => String::new(),
    }
}
use ratatui::{
    prelude::*,
    style::Modifier,
    widgets::{Block, Borders, Paragraph, Tabs},
};

/// Context passed to [`EditorArea::render`] to avoid too many arguments.
pub struct EditorRenderContext<'a> {
    pub mode: KeymapMode,
    pub theme: &'a Theme,
    pub gutter: &'a Gutter,
    pub search: &'a SearchEngine,
}

pub struct EditorTab {
    pub title: String,
    pub path: Option<std::path::PathBuf>,
    pub buffer: Buffer,
    pub language: Language,
}

pub struct EditorArea {
    pub tabs: Vec<EditorTab>,
    pub active_tab: usize,
    pub delta_renderer: DeltaRenderer,
    pub highlight_stack: HighlightStack,
    pub inline_state: InlineState,
    pub inline_ghost_text: Option<String>,
    pub diagnostics: Vec<DiagnosticOverlay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverityTone {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Debug, Clone)]
pub struct DiagnosticOverlay {
    pub line: usize,
    pub start_col: usize,
    pub end_col: usize,
    pub severity: DiagnosticSeverityTone,
    pub message: String,
}

fn char_to_byte_index(input: &str, char_idx: usize) -> usize {
    input.char_indices().nth(char_idx).map(|(idx, _)| idx).unwrap_or_else(|| input.len())
}

impl Default for EditorArea {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorArea {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: 0,
            delta_renderer: DeltaRenderer::new(),
            highlight_stack: HighlightStack::new(),
            inline_state: InlineState::Hidden,
            inline_ghost_text: None,
            diagnostics: Vec::new(),
        }
    }

    pub fn open_buffer(&mut self, path: Option<std::path::PathBuf>, buffer: Buffer) {
        if let Some(ref p) = path {
            for (i, tab) in self.tabs.iter().enumerate() {
                if tab.path.as_ref() == Some(p) {
                    self.active_tab = i;
                    return;
                }
            }
        }
        let title = path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Untitled-{}", self.tabs.len() + 1));
        let language = path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(Language::from_filename)
            .unwrap_or(Language::Unknown);
        self.tabs.push(EditorTab {
            title,
            path,
            buffer,
            language,
        });
        self.active_tab = self.tabs.len() - 1;
    }

    pub fn close_active_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.tabs.remove(self.active_tab);
            if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            }
        }
    }
    pub fn active_buffer_mut(&mut self) -> Option<&mut Buffer> {
        self.tabs.get_mut(self.active_tab).map(|t| &mut t.buffer)
    }
    pub fn active_buffer(&self) -> Option<&Buffer> {
        self.tabs.get(self.active_tab).map(|t| &t.buffer)
    }
    pub fn active_tab_title(&self) -> Option<String> {
        self.tabs.get(self.active_tab).map(|t| t.title.clone())
    }
    pub fn next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab = (self.active_tab + 1) % self.tabs.len();
        }
    }
    pub fn prev_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab = if self.active_tab == 0 {
                self.tabs.len() - 1
            } else {
                self.active_tab - 1
            };
        }
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        focused: bool,
        ctx: EditorRenderContext<'_>,
    ) {
        let EditorRenderContext { mode, theme, gutter, search } = ctx;
        if self.tabs.is_empty() {
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(if focused {
                    theme.get("ui.quickinput.border")
                } else {
                    theme.get("ui.background")
                });
            let para = Paragraph::new("No files open. Use Ctrl+P to open a file.")
                .block(block)
                .alignment(Alignment::Center)
                .style(theme.get("ui.text"));
            frame.render_widget(para, area);
            return;
        }

        let tab_h = 1u16;
        let editor_area = Rect::new(
            area.x,
            area.y + tab_h,
            area.width,
            area.height.saturating_sub(tab_h),
        );

        // Tab bar
        let titles: Vec<Line> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let modified = if tab.buffer.modified { " ●" } else { "" };
                let style = if i == self.active_tab {
                    theme.get("ui.text.focus")
                } else {
                    theme.get("ui.text")
                };
                Line::from(Span::styled(format!(" {}{} ", tab.title, modified), style))
            })
            .collect();
        let tabs = Tabs::new(titles)
            .select(self.active_tab)
            .style(theme.get("ui.background"))
            .highlight_style(theme.get("ui.text.focus"))
            .divider("│");
        frame.render_widget(tabs, Rect::new(area.x, area.y, area.width, tab_h));

        // Editor view
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let border_style = if focused {
                theme.cursor_style(&mode)
            } else {
                theme.get("ui.background")
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(border_style);
            let inner = block.inner(editor_area);
            frame.render_widget(block, editor_area);

            // Calculate incremental render delta
            let delta = self
                .delta_renderer
                .calculate_delta(&tab.buffer, &tab.buffer);

            render_buffer(frame, inner, &tab.buffer, BufferRenderContext {
                focused,
                mode,
                theme,
                gutter,
                search,
                language: tab.language,
                _delta: &delta,
                inline_state: &self.inline_state,
                inline_ghost_text: self.inline_ghost_text.as_deref(),
                diagnostics: &self.diagnostics,
                highlight_stack: &self.highlight_stack,
            });
        }
    }

    pub fn register_agent_lane(&mut self, agent_id: u64, tint: [f32; 3]) {
        self.highlight_stack.register_ai_lane(agent_id, tint);
    }

    pub fn mark_agent_edit(&mut self, agent_id: u64, start_line: usize, end_line: usize) {
        let h = Highlight {
            range: HighlightRange::new(start_line, 0, end_line, usize::MAX),
            color: 0x66A3FF,
            opacity: 0.25,
            priority: 120,
            agent_id: Some(agent_id),
            tint: None,
        };
        self.highlight_stack.add_ai_agent_highlight(agent_id, h);
    }

    pub fn set_diagnostic_overlays(&mut self, diagnostics: Vec<DiagnosticOverlay>) {
        self.diagnostics = diagnostics;
    }

    pub fn agent_lane_ids(&self) -> Vec<u64> {
        self.highlight_stack.ai_lane_ids()
    }

    pub fn agent_lanes(&self) -> Vec<(u64, [f32; 3])> {
        self.highlight_stack.ai_lane_entries()
    }
}

/// Render a Helix Buffer with Syntax Highlighting + Gutter + Search + Theme.
struct BufferRenderContext<'a> {
    focused: bool,
    mode: KeymapMode,
    theme: &'a Theme,
    gutter: &'a Gutter,
    search: &'a SearchEngine,
    language: Language,
    _delta: &'a RenderDelta,
    inline_state: &'a InlineState,
    inline_ghost_text: Option<&'a str>,
    diagnostics: &'a [DiagnosticOverlay],
    highlight_stack: &'a HighlightStack,
}

fn render_buffer(frame: &mut Frame, area: Rect, buffer: &Buffer, ctx: BufferRenderContext<'_>) {
    let BufferRenderContext { focused, mode, theme, gutter, search, language, _delta, inline_state, inline_ghost_text, diagnostics, highlight_stack } = ctx;
    let cursor = buffer.selection.primary().cursor();
    let cursor_line = buffer.doc.char_to_line(cursor);
    let cursor_col = cursor - buffer.doc.line_to_char(cursor_line);

    let start_line = cursor_line.saturating_sub(area.height as usize / 2);
    let gutter_w = gutter.width(buffer.line_count());

    let mut lines = Vec::new();
    for i in 0..area.height as usize {
        let line_idx = start_line + i;
        if line_idx >= buffer.line_count() {
            lines.push(Line::raw(""));
            continue;
        }

        let line_text = bounded_render_line(buffer, line_idx);
        let display = if line_text.ends_with('\n') {
            &line_text[..line_text.len() - 1]
        } else {
            &line_text
        };
        let is_cursor_line = line_idx == cursor_line && focused;

        // Gutter
        let gutter_text = gutter.render_line(line_idx, cursor_line, buffer);
        let gutter_style = if is_cursor_line {
            theme.get("ui.linenr.selected")
        } else {
            theme.get("ui.linenr")
        };

        let mut spans = vec![Span::styled(gutter_text, gutter_style)];

        // ── Syntax-highlighted content ───────────────────────
        if is_cursor_line {
            // Cursor line: syntax highlight + cursor overlay
            let highlighted = highlight_line_to_spans(display, language, theme);
            let mut char_count = 0;
            let mut before_spans = Vec::new();
            let mut cursor_span: Option<Span> = None;
            let mut after_spans = Vec::new();

            for span in highlighted {
                let span_len = span.content.chars().count();
                let span_end = char_count + span_len;

                if cursor_span.is_none() && span_end > cursor_col {
                    // This span contains the cursor. Use char-aware byte offsets:
                    // UTF-8 glyphs in comments/icons must never be sliced at a
                    // raw byte index.
                    let style = span.style;
                    let content = span.content.as_ref();
                    let cursor_char_idx = cursor_col.saturating_sub(char_count).min(span_len);
                    let before_end = char_to_byte_index(content, cursor_char_idx);
                    let after_start = char_to_byte_index(content, cursor_char_idx.saturating_add(1));
                    let before_text = &content[..before_end];
                    let cursor_char = content.chars().nth(cursor_char_idx).unwrap_or(' ');
                    let after_text = if cursor_char_idx < span_len { &content[after_start..] } else { "" };

                    if !before_text.is_empty() {
                        before_spans.push(Span::styled(before_text.to_string(), style));
                    }
                    cursor_span = Some(Span::styled(
                        cursor_char.to_string(),
                        theme.cursor_style(&mode),
                    ));
                    if !after_text.is_empty() {
                        after_spans.push(Span::styled(after_text.to_string(), style));
                    }
                } else if cursor_span.is_none() {
                    before_spans.push(span);
                } else {
                    after_spans.push(span);
                }
                char_count = span_end;
            }

            spans.extend(before_spans);
            if let Some(cs) = cursor_span {
                spans.push(cs);
            } else {
                // Cursor at end of line
                spans.push(Span::styled(" ", theme.cursor_style(&mode)));
            }
            spans.extend(after_spans);
        } else {
            // Non-cursor line: syntax highlight + search match overlay
            let line_char_start = buffer.doc.line_to_char(line_idx);
            let line_char_end = if line_idx + 1 < buffer.line_count() {
                buffer.doc.line_to_char(line_idx + 1)
            } else {
                buffer.char_count()
            };

            // Get syntax-highlighted spans
            let syntax_spans = highlight_line_to_spans(display, language, theme);

            // Overlay search matches
            let has_search = search
                .matches
                .iter()
                .any(|m| m.start < line_char_end && m.end > line_char_start);

            if has_search {
                // Merge syntax + search highlights
                for m in &search.matches {
                    if m.start >= line_char_end {
                        break;
                    }
                    if m.end <= line_char_start {
                        continue;
                    }
                    let match_text = buffer
                        .doc
                        .slice(m.start.max(line_char_start)..m.end.min(line_char_end))
                        .to_string();
                    spans.push(Span::styled(match_text, theme.get("ui.search.match")));
                }
                // Fill non-match areas with syntax
                spans.extend(syntax_spans);
            } else {
                spans.extend(syntax_spans);
            }
        }

        if mode == KeymapMode::Block {
            apply_block_selection_overlay(buffer, line_idx, &mut spans, theme);
        }
        apply_agent_lane_overlay(line_idx, &mut spans, highlight_stack);
        apply_diagnostic_overlay(line_idx, &mut spans, diagnostics, theme);
        if is_cursor_line && inline_state.is_visible() {
            if let Some(ghost) = inline_ghost_text.filter(|s| !s.is_empty()) {
                spans.push(Span::styled(
                    format!(" {}", ghost),
                    theme.get("comment").add_modifier(Modifier::DIM),
                ));
            }
        }

        lines.push(Line::from(spans));
    }

    let para = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(para, area);

    // Set terminal cursor
    if focused {
        let cx = area.x
            + gutter_w as u16
            + cursor_col.min(area.width.saturating_sub(gutter_w as u16) as usize - 1) as u16;
        let cy = area.y + (cursor_line - start_line).min(area.height as usize - 1) as u16;
        frame.set_cursor_position((cx, cy));
    }
}

fn apply_agent_lane_overlay(line_idx: usize, spans: &mut Vec<Span>, highlight_stack: &HighlightStack) {
    let highlights = highlight_stack.highlights_for_line(line_idx);
    let mut lane_tint: Option<[f32; 3]> = None;
    let mut lane_id: Option<u64> = None;
    for h in highlights {
        if h.agent_id.is_some() {
            lane_id = h.agent_id;
            lane_tint = h.tint;
            if lane_tint.is_some() {
                break;
            }
        }
    }
    let Some([r, g, b]) = lane_tint else {
        return;
    };
    let color = ratatui::style::Color::Rgb(
        (r.clamp(0.0, 1.0) * 255.0) as u8,
        (g.clamp(0.0, 1.0) * 255.0) as u8,
        (b.clamp(0.0, 1.0) * 255.0) as u8,
    );
    for (idx, span) in spans.iter_mut().enumerate() {
        if idx == 0 {
            if let Some(agent_id) = lane_id {
                span.content = format!("{} a{}", span.content, agent_id % 1000).into();
            }
            span.style = span.style.fg(color);
            continue;
        }
        span.style = span.style.bg(color);
    }
}

fn apply_block_selection_overlay(buffer: &Buffer, line_idx: usize, spans: &mut Vec<Span>, theme: &Theme) {
    let primary = buffer.selection.primary();
    if primary.is_empty() {
        return;
    }

    let a_line = buffer.doc.char_to_line(primary.anchor);
    let h_line = buffer.doc.char_to_line(primary.head);
    let block_top = a_line.min(h_line);
    let block_bottom = a_line.max(h_line);
    if line_idx < block_top || line_idx > block_bottom {
        return;
    }

    let a_col = primary.anchor - buffer.doc.line_to_char(a_line);
    let h_col = primary.head - buffer.doc.line_to_char(h_line);
    let block_left = a_col.min(h_col);
    let block_right = a_col.max(h_col);
    if block_right <= block_left {
        return;
    }

    let select_style = theme.get("ui.selection");
    let mut char_idx = 0usize;
    for (idx, span) in spans.iter_mut().enumerate() {
        if idx == 0 {
            // first span is gutter
            continue;
        }
        if span.content.is_empty() {
            continue;
        }
        let span_len = span.content.chars().count();
        let span_start = char_idx;
        let span_end = char_idx + span_len;
        char_idx = span_end;

        if span_end <= block_left || span_start >= block_right {
            continue;
        }
        span.style = span.style.patch(select_style);
    }
}

fn apply_diagnostic_overlay(
    line_idx: usize,
    spans: &mut Vec<Span>,
    diagnostics: &[DiagnosticOverlay],
    theme: &Theme,
) {
    let line_diags = diagnostics
        .iter()
        .filter(|d| d.line == line_idx)
        .collect::<Vec<_>>();
    if line_diags.is_empty() {
        return;
    }

    let highest = line_diags
        .iter()
        .map(|d| d.severity)
        .min_by_key(|s| match s {
            DiagnosticSeverityTone::Error => 0u8,
            DiagnosticSeverityTone::Warning => 1,
            DiagnosticSeverityTone::Info => 2,
            DiagnosticSeverityTone::Hint => 3,
        })
        .unwrap_or(DiagnosticSeverityTone::Hint);

    let overlay_style = match highest {
        DiagnosticSeverityTone::Error => theme.get("diagnostic.error"),
        DiagnosticSeverityTone::Warning => theme.get("diagnostic.warning"),
        DiagnosticSeverityTone::Info => theme.get("diagnostic.info"),
        DiagnosticSeverityTone::Hint => theme.get("diagnostic.hint"),
    };

    let mut char_idx = 0usize;
    for (idx, span) in spans.iter_mut().enumerate() {
        if idx == 0 {
            continue; // gutter
        }
        let len = span.content.chars().count();
        if len == 0 {
            continue;
        }
        let span_start = char_idx;
        let span_end = char_idx + len;
        char_idx = span_end;

        let overlaps = line_diags.iter().any(|d| {
            let start = d.start_col.min(d.end_col);
            let end = d.start_col.max(d.end_col).max(start + 1);
            span_start < end && span_end > start
        });
        if overlaps {
            span.style = span.style.patch(overlay_style);
        }
    }

    if let Some(msg) = line_diags.first().map(|d| d.message.as_str()) {
        spans.push(Span::styled(
            format!("  <<{}>>", msg),
            overlay_style.add_modifier(Modifier::ITALIC),
        ));
    }
}
