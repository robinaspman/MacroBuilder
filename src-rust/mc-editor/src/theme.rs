//! mc-editor::theme — Theme system (ported from helix-view/src/theme.rs)
//!
//! TOML-based theme with named styles for UI components.

use ratatui::style::{Color, Modifier, Style};
use std::collections::HashMap;

/// A named color palette for the editor.
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    styles: HashMap<String, Style>,
}

impl Theme {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            styles: HashMap::new(),
        }
    }

    pub fn get(&self, key: &str) -> Style {
        self.styles.get(key).copied().unwrap_or_else(Style::default)
    }

    pub fn set(&mut self, key: &str, style: Style) {
        self.styles.insert(key.to_string(), style);
    }

    /// Build the default dark theme.
    pub fn default_dark() -> Self {
        let mut t = Self::new("default-dark");

        // UI chrome
        t.set("ui.background", Style::default().bg(Color::Rgb(30, 30, 30)));
        t.set(
            "ui.cursor",
            Style::default()
                .bg(Color::White)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.cursor.insert",
            Style::default().bg(Color::Green).fg(Color::Black),
        );
        t.set(
            "ui.cursor.visual",
            Style::default().bg(Color::Magenta).fg(Color::Black),
        );
        t.set(
            "ui.cursor.command",
            Style::default().bg(Color::Yellow).fg(Color::Black),
        );
        t.set("ui.cursorline", Style::default().bg(Color::Rgb(40, 40, 40)));
        t.set(
            "ui.cursorline.primary",
            Style::default().bg(Color::Rgb(45, 45, 45)),
        );
        t.set("ui.selection", Style::default().bg(Color::Rgb(50, 50, 80)));
        t.set("ui.linenr", Style::default().fg(Color::DarkGray));
        t.set(
            "ui.linenr.selected",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.statusline",
            Style::default().bg(Color::Rgb(30, 30, 30)).fg(Color::White),
        );
        t.set(
            "ui.statusline.inactive",
            Style::default()
                .bg(Color::Rgb(30, 30, 30))
                .fg(Color::DarkGray),
        );
        t.set(
            "ui.popup",
            Style::default().bg(Color::Rgb(40, 40, 40)).fg(Color::White),
        );
        t.set("ui.window", Style::default().bg(Color::Rgb(40, 40, 40)));
        t.set(
            "ui.help",
            Style::default().bg(Color::Rgb(40, 40, 40)).fg(Color::White),
        );
        t.set("ui.text", Style::default().fg(Color::Rgb(200, 200, 200)));
        t.set(
            "ui.text.focus",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
        t.set("ui.text.info", Style::default().fg(Color::Cyan));

        // Sidebar
        t.set("ui.sidebar", Style::default().bg(Color::Rgb(25, 25, 25)));
        t.set(
            "ui.sidebar.title",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.sidebar.directory",
            Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.sidebar.file",
            Style::default().fg(Color::Rgb(200, 200, 200)),
        );
        t.set(
            "ui.sidebar.selected",
            Style::default().bg(Color::DarkGray).fg(Color::White),
        );

        // Activity bar
        t.set(
            "ui.activitybar",
            Style::default()
                .bg(Color::Rgb(25, 25, 25))
                .fg(Color::DarkGray),
        );
        t.set(
            "ui.activitybar.active",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );

        // Mode indicators
        t.set(
            "ui.mode.normal",
            Style::default()
                .bg(Color::Cyan)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.mode.insert",
            Style::default()
                .bg(Color::Green)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.mode.visual",
            Style::default()
                .bg(Color::Magenta)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.mode.command",
            Style::default()
                .bg(Color::Yellow)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );

        // Panel
        t.set(
            "ui.panel",
            Style::default().bg(Color::Rgb(25, 25, 25)).fg(Color::White),
        );
        t.set(
            "ui.panel.tab.active",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
        t.set("ui.panel.tab", Style::default().fg(Color::DarkGray));

        // Command palette
        t.set(
            "ui.quickinput",
            Style::default().bg(Color::Rgb(40, 40, 40)).fg(Color::White),
        );
        t.set("ui.quickinput.border", Style::default().fg(Color::Cyan));
        t.set(
            "ui.quickinput.selected",
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
        t.set("ui.quickinput.prompt", Style::default().fg(Color::White));

        // Title bar
        t.set("ui.titlebar", Style::default().bg(Color::DarkGray));
        t.set(
            "ui.titlebar.title",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );

        // Syntax (basic)
        t.set("keyword", Style::default().fg(Color::Magenta));
        t.set(
            "keyword.control",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("function", Style::default().fg(Color::Blue));
        t.set("function.macro", Style::default().fg(Color::Cyan));
        t.set("type", Style::default().fg(Color::Yellow));
        t.set("variable", Style::default().fg(Color::Rgb(200, 200, 200)));
        t.set(
            "variable.builtin",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("string", Style::default().fg(Color::Green));
        t.set("string.special", Style::default().fg(Color::Cyan));
        t.set("number", Style::default().fg(Color::Yellow));
        t.set(
            "comment",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("operator", Style::default().fg(Color::Rgb(200, 200, 200)));
        t.set(
            "punctuation",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set(
            "attribute",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("namespace", Style::default().fg(Color::Cyan));

        // Diff
        t.set("diff.plus", Style::default().fg(Color::Green));
        t.set("diff.minus", Style::default().fg(Color::Red));
        t.set("diff.delta", Style::default().fg(Color::Yellow));

        // Diagnostics
        t.set(
            "diagnostic.error",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        );
        t.set("diagnostic.warning", Style::default().fg(Color::Yellow));
        t.set("diagnostic.info", Style::default().fg(Color::Cyan));
        t.set("diagnostic.hint", Style::default().fg(Color::DarkGray));

        // Search
        t.set(
            "ui.search.match",
            Style::default()
                .bg(Color::Rgb(80, 60, 20))
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.search.current",
            Style::default()
                .bg(Color::Yellow)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        );

        // Gutter diff
        t.set("ui.gutter.diff.add", Style::default().fg(Color::Green));
        t.set("ui.gutter.diff.modify", Style::default().fg(Color::Yellow));
        t.set("ui.gutter.diff.delete", Style::default().fg(Color::Red));

        // ══════════════════════════════════════════════════════════
        // VSCode token coverage — full textMate scope mapping
        // Maps VSCode's tokenColorCustomizations to theme keys
        // ══════════════════════════════════════════════════════════

        // Comments
        t.set(
            "comment.line",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "comment.block",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "comment.block.documentation",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "punctuation.definition.comment",
            Style::default().fg(Color::DarkGray),
        );

        // Constants
        t.set("constant", Style::default().fg(Color::Yellow));
        t.set("constant.numeric", Style::default().fg(Color::Yellow));
        t.set("constant.character", Style::default().fg(Color::Green));
        t.set(
            "constant.character.escape",
            Style::default().fg(Color::Cyan),
        );
        t.set("constant.language", Style::default().fg(Color::Yellow));
        t.set("constant.other", Style::default().fg(Color::Yellow));
        t.set(
            "constant.other.placeholder",
            Style::default().fg(Color::Cyan),
        );

        // Entities
        t.set("entity.name.function", Style::default().fg(Color::Blue));
        t.set(
            "entity.name.function.decorator",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("entity.name.type", Style::default().fg(Color::Yellow));
        t.set(
            "entity.name.class",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
        t.set("entity.name.struct", Style::default().fg(Color::Yellow));
        t.set("entity.name.enum", Style::default().fg(Color::Yellow));
        t.set("entity.name.trait", Style::default().fg(Color::Yellow));
        t.set("entity.name.interface", Style::default().fg(Color::Yellow));
        t.set("entity.name.module", Style::default().fg(Color::Cyan));
        t.set("entity.name.namespace", Style::default().fg(Color::Cyan));
        t.set("entity.name.tag", Style::default().fg(Color::Red));
        t.set("entity.name.label", Style::default().fg(Color::White));
        t.set("entity.other", Style::default().fg(Color::White));
        t.set(
            "entity.other.attribute-name",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "entity.other.inherited-class",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::ITALIC),
        );

        // Invalid
        t.set("invalid", Style::default().fg(Color::White).bg(Color::Red));
        t.set(
            "invalid.deprecated",
            Style::default().fg(Color::White).bg(Color::Red),
        );

        // Keywords
        t.set("keyword", Style::default().fg(Color::Magenta));
        t.set(
            "keyword.control",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "keyword.control.conditional",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "keyword.control.flow",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "keyword.control.import",
            Style::default().fg(Color::Magenta),
        );
        t.set(
            "keyword.control.loop",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "keyword.control.return",
            Style::default().fg(Color::Magenta),
        );
        t.set(
            "keyword.control.exception",
            Style::default().fg(Color::Magenta),
        );
        t.set("keyword.operator", Style::default().fg(Color::Magenta));
        t.set("keyword.operator.new", Style::default().fg(Color::Magenta));
        t.set("keyword.other", Style::default().fg(Color::Magenta));

        // Markup
        t.set("markup.bold", Style::default().add_modifier(Modifier::BOLD));
        t.set(
            "markup.italic",
            Style::default().add_modifier(Modifier::ITALIC),
        );
        t.set(
            "markup.underline",
            Style::default().add_modifier(ratatui::style::Modifier::UNDERLINED),
        );
        t.set(
            "markup.strikethrough",
            Style::default().add_modifier(ratatui::style::Modifier::CROSSED_OUT),
        );
        t.set(
            "markup.heading",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "markup.heading.1",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "markup.heading.2",
            Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "markup.heading.3",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        );
        t.set("markup.raw.inline", Style::default().fg(Color::Green));
        t.set("markup.raw.block", Style::default().fg(Color::Green));
        t.set(
            "markup.quote",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("markup.list", Style::default().fg(Color::Magenta));
        t.set(
            "markup.link",
            Style::default()
                .fg(Color::Blue)
                .add_modifier(ratatui::style::Modifier::UNDERLINED),
        );
        t.set("markup.inserted", Style::default().fg(Color::Green));
        t.set("markup.deleted", Style::default().fg(Color::Red));
        t.set("markup.changed", Style::default().fg(Color::Yellow));

        // Meta
        t.set("meta.function", Style::default().fg(Color::White));
        t.set("meta.function-call", Style::default().fg(Color::Blue));
        t.set("meta.type", Style::default().fg(Color::Yellow));
        t.set("meta.annotation", Style::default().fg(Color::Yellow));
        t.set("meta.preprocessor", Style::default().fg(Color::DarkGray));
        t.set("meta.brace", Style::default().fg(Color::Rgb(160, 160, 160)));

        // Punctuation
        t.set(
            "punctuation",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set(
            "punctuation.definition",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set(
            "punctuation.definition.string",
            Style::default().fg(Color::Green),
        );
        t.set(
            "punctuation.definition.template-expression",
            Style::default().fg(Color::Cyan),
        );
        t.set(
            "punctuation.section",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set(
            "punctuation.separator",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set(
            "punctuation.terminator",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );

        // Storage
        t.set("storage", Style::default().fg(Color::Magenta));
        t.set("storage.type", Style::default().fg(Color::Magenta));
        t.set("storage.modifier", Style::default().fg(Color::Magenta));

        // Strings
        t.set("string", Style::default().fg(Color::Green));
        t.set("string.regexp", Style::default().fg(Color::Yellow));
        t.set("string.escape", Style::default().fg(Color::Cyan));
        t.set("string.template", Style::default().fg(Color::Green));
        t.set("string.other", Style::default().fg(Color::Green));
        t.set("string.other.link", Style::default().fg(Color::Blue));
        t.set(
            "punctuation.definition.string.begin",
            Style::default().fg(Color::Green),
        );
        t.set(
            "punctuation.definition.string.end",
            Style::default().fg(Color::Green),
        );

        // Support
        t.set("support.function", Style::default().fg(Color::Blue));
        t.set("support.function.builtin", Style::default().fg(Color::Blue));
        t.set("support.type", Style::default().fg(Color::Yellow));
        t.set("support.class", Style::default().fg(Color::Yellow));
        t.set("support.module", Style::default().fg(Color::Cyan));
        t.set("support.constant", Style::default().fg(Color::Yellow));
        t.set("support.variable", Style::default().fg(Color::White));
        t.set("support.other", Style::default().fg(Color::White));

        // Variables
        t.set("variable", Style::default().fg(Color::Rgb(200, 200, 200)));
        t.set("variable.other", Style::default().fg(Color::White));
        t.set("variable.other.constant", Style::default().fg(Color::White));
        t.set(
            "variable.other.enummember",
            Style::default().fg(Color::Yellow),
        );
        t.set("variable.other.member", Style::default().fg(Color::White));
        t.set(
            "variable.other.readwrite",
            Style::default().fg(Color::White),
        );
        t.set(
            "variable.parameter",
            Style::default().fg(Color::Rgb(200, 150, 100)),
        );
        t.set(
            "variable.language",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::ITALIC),
        );
        t.set(
            "variable.builtin",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::ITALIC),
        );
        t.set("variable.function", Style::default().fg(Color::Blue));

        // Chat panel (VSCode integration)
        t.set(
            "ui.chat.panel",
            Style::default().bg(Color::Rgb(25, 25, 25)).fg(Color::White),
        );
        t.set(
            "ui.chat.user",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
        t.set("ui.chat.assistant", Style::default().fg(Color::Green));
        t.set("ui.chat.system", Style::default().fg(Color::DarkGray));
        t.set(
            "ui.chat.code",
            Style::default()
                .fg(Color::Yellow)
                .bg(Color::Rgb(35, 35, 35)),
        );
        t.set(
            "ui.chat.diff.add",
            Style::default().fg(Color::Green).bg(Color::Rgb(20, 40, 20)),
        );
        t.set(
            "ui.chat.diff.remove",
            Style::default().fg(Color::Red).bg(Color::Rgb(40, 20, 20)),
        );

        // Agent panel
        t.set("ui.agent.idle", Style::default().fg(Color::Green));
        t.set(
            "ui.agent.running",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.agent.crashed",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.agent.thinking",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::ITALIC),
        );

        // File explorer icons
        t.set("ui.icon.file", Style::default().fg(Color::White));
        t.set(
            "ui.icon.folder",
            Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        );
        t.set(
            "ui.icon.rust",
            Style::default().fg(Color::Rgb(222, 165, 132)),
        ); // Rust orange
        t.set(
            "ui.icon.python",
            Style::default().fg(Color::Rgb(55, 118, 171)),
        ); // Python blue
        t.set("ui.icon.js", Style::default().fg(Color::Yellow));
        t.set("ui.icon.ts", Style::default().fg(Color::Blue));
        t.set(
            "ui.icon.toml",
            Style::default().fg(Color::Rgb(160, 160, 160)),
        );
        t.set("ui.icon.json", Style::default().fg(Color::Yellow));
        t.set("ui.icon.md", Style::default().fg(Color::Cyan));
        t.set("ui.icon.git", Style::default().fg(Color::Rgb(232, 80, 80))); // Git red/orange

        t
    }

    /// Get cursor style for a mode.
    pub fn cursor_style(&self, mode: &crate::keymap::Mode) -> Style {
        match mode {
            crate::keymap::Mode::Normal => self.get("ui.cursor"),
            crate::keymap::Mode::Insert => self.get("ui.cursor.insert"),
            crate::keymap::Mode::Select => self.get("ui.cursor.visual"),
            crate::keymap::Mode::Block => self.get("ui.cursor.block"),
        }
    }

    /// Get mode indicator style.
    pub fn mode_style(&self, mode: &crate::keymap::Mode) -> Style {
        match mode {
            crate::keymap::Mode::Normal => self.get("ui.mode.normal"),
            crate::keymap::Mode::Insert => self.get("ui.mode.insert"),
            crate::keymap::Mode::Select => self.get("ui.mode.visual"),
            crate::keymap::Mode::Block => self.get("ui.mode.block"),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_default_theme() {
        let theme = Theme::default_dark();
        assert_eq!(theme.name, "default-dark");
        assert_ne!(theme.get("ui.cursor"), Style::default());
    }

    #[test]
    fn test_theme_set_get() {
        let mut theme = Theme::new("test");
        theme.set("custom", Style::default().fg(Color::Red));
        assert_eq!(theme.get("custom").fg, Some(Color::Red));
        assert_eq!(theme.get("missing"), Style::default());
    }
}
