//! mc-editor::highlight — Syntax highlighting engine
//!
//! Regex-based syntax highlighting (inspired by Helix's tree-sitter approach
//! but lightweight — no tree-sitter dependency needed).
//! Tokenizes code into spans with theme colors.

use crate::Theme;
use ratatui::style::Style;

/// A syntax token with a span and style.
#[derive(Debug, Clone)]
pub struct HighlightSpan {
    pub start: usize, // byte offset
    pub end: usize,   // byte offset
    pub style: Style,
}

/// Language for syntax highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Go,
    C,
    Cpp,
    Java,
    Shell,
    Toml,
    Json,
    Yaml,
    Markdown,
    Lua,
    VimScript,
    Html,
    Css,
    Unknown,
}

impl Language {
    pub fn from_filename(filename: &str) -> Self {
        let ext = filename.rsplit('.').next().unwrap_or("");
        match ext {
            "rs" => Self::Rust,
            "py" => Self::Python,
            "js" | "mjs" => Self::JavaScript,
            "ts" | "tsx" => Self::TypeScript,
            "go" => Self::Go,
            "c" | "h" => Self::C,
            "cpp" | "cc" | "cxx" | "hpp" => Self::Cpp,
            "java" => Self::Java,
            "sh" | "bash" | "zsh" => Self::Shell,
            "toml" => Self::Toml,
            "json" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "md" => Self::Markdown,
            "lua" => Self::Lua,
            "vim" => Self::VimScript,
            "html" | "htm" => Self::Html,
            "css" | "scss" => Self::Css,
            _ => Self::Unknown,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Go => "Go",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Java => "Java",
            Self::Shell => "Shell",
            Self::Toml => "TOML",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Markdown => "Markdown",
            Self::Lua => "Lua",
            Self::VimScript => "VimScript",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Unknown => "Text",
        }
    }
}

/// Tokenize a line into highlight spans.
pub fn highlight_line(line: &str, language: Language, theme: &Theme) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();

    match language {
        Language::Rust => highlight_rust(line, theme, &mut spans),
        Language::Python => highlight_python(line, theme, &mut spans),
        Language::JavaScript | Language::TypeScript => highlight_js(line, theme, &mut spans),
        Language::Go => highlight_go(line, theme, &mut spans),
        Language::Shell => highlight_shell(line, theme, &mut spans),
        Language::Toml => highlight_toml(line, theme, &mut spans),
        Language::Json => highlight_json(line, theme, &mut spans),
        Language::Markdown => highlight_markdown(line, theme, &mut spans),
        _ => highlight_generic(line, theme, &mut spans),
    }

    // Fill gaps with default text style
    fill_gaps(line, &mut spans, theme);
    spans
}

/// Apply highlight spans to a line, producing styled ratatui Spans.
pub fn highlight_line_to_spans(
    line: &str,
    language: Language,
    theme: &Theme,
) -> Vec<ratatui::text::Span<'static>> {
    let spans = highlight_line(line, language, theme);
    let mut result = Vec::new();

    for span in spans {
        let text = if span.start < line.len() && span.end <= line.len() {
            line[span.start..span.end].to_string()
        } else {
            String::new()
        };
        if !text.is_empty() {
            result.push(ratatui::text::Span::styled(text, span.style));
        }
    }

    result
}

fn fill_gaps(line: &str, spans: &mut Vec<HighlightSpan>, theme: &Theme) {
    let default_style = theme.get("ui.text");
    let len = line.len();
    if len == 0 {
        return;
    }

    spans.sort_by_key(|s| s.start);

    let mut filled = Vec::new();
    let mut pos = 0;

    for span in spans.iter() {
        if span.start > pos {
            filled.push(HighlightSpan {
                start: pos,
                end: span.start,
                style: default_style,
            });
        }
        filled.push(span.clone());
        pos = span.end.max(pos);
    }

    if pos < len {
        filled.push(HighlightSpan {
            start: pos,
            end: len,
            style: default_style,
        });
    }

    *spans = filled;
}

// ── Rust syntax highlighting ────────────────────────────────

fn highlight_rust(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    // Line comment
    if let Some(pos) = line.find("//") {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        // Also highlight what's before the comment
        highlight_rust_inner(&line[..pos], theme, spans);
        return;
    }

    // Block comment start (simplified)
    if line.trim_start().starts_with("/*") || line.contains("/*") {
        spans.push(HighlightSpan {
            start: 0,
            end: line.len(),
            style: theme.get("comment"),
        });
        return;
    }

    highlight_rust_inner(line, theme, spans);
}

fn highlight_rust_inner(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    let keywords = [
        "fn",
        "let",
        "mut",
        "const",
        "static",
        "struct",
        "enum",
        "impl",
        "trait",
        "pub",
        "use",
        "mod",
        "crate",
        "self",
        "super",
        "as",
        "in",
        "for",
        "while",
        "loop",
        "if",
        "else",
        "match",
        "return",
        "break",
        "continue",
        "move",
        "ref",
        "where",
        "async",
        "await",
        "unsafe",
        "extern",
        "type",
        "dyn",
        "true",
        "false",
        "macro_rules",
    ];

    let keyword_control = [
        "if", "else", "match", "for", "while", "loop", "return", "break", "continue",
    ];

    // Keywords
    for &kw in &keywords {
        for (pos, _) in line.match_indices(kw) {
            // Check it's a whole word
            let before = if pos > 0 {
                line.chars().nth(pos - 1)
            } else {
                Some(' ')
            };
            let after_end = pos + kw.len();
            let after = if after_end < line.len() {
                line.chars().nth(after_end)
            } else {
                Some(' ')
            };
            let is_word_boundary = before
                .map(|c| !c.is_alphanumeric() && c != '_')
                .unwrap_or(true)
                && after
                    .map(|c| !c.is_alphanumeric() && c != '_')
                    .unwrap_or(true);

            if is_word_boundary {
                let style = if keyword_control.contains(&kw) {
                    theme.get("keyword.control")
                } else {
                    theme.get("keyword")
                };
                spans.push(HighlightSpan {
                    start: pos,
                    end: pos + kw.len(),
                    style,
                });
            }
        }
    }

    // Strings
    find_strings(line, theme, spans);

    // Numbers
    find_numbers(line, theme, spans);

    // Macro invocations (word!)
    let mut i = 0;
    let chars: Vec<char> = line.chars().collect();
    while i < chars.len() {
        if chars[i].is_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if i < chars.len() && chars[i] == '!' {
                spans.push(HighlightSpan {
                    start: char_to_byte(line, start),
                    end: char_to_byte(line, i + 1),
                    style: theme.get("function.macro"),
                });
            }
        } else {
            i += 1;
        }
    }

    // Function definitions (fn name)
    for (pos, _) in line.match_indices("fn ") {
        let after_fn = &line[pos + 3..];
        let fn_name_end = after_fn
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(after_fn.len());
        if fn_name_end > 0 {
            spans.push(HighlightSpan {
                start: pos + 3,
                end: pos + 3 + fn_name_end,
                style: theme.get("function"),
            });
        }
    }

    // Lifetime annotations ('a, 'static)
    let mut idx = 0;
    while let Some(pos) = line[idx..].find('\'') {
        let abs_pos = idx + pos;
        let after = &line[abs_pos + 1..];
        let end = after
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(after.len());
        if end > 0 {
            spans.push(HighlightSpan {
                start: abs_pos,
                end: abs_pos + 1 + end,
                style: theme.get("string.special"),
            });
        }
        idx = abs_pos + 1;
    }

    // Type paths (capitalized words)
    let mut i = 0;
    let chars: Vec<char> = line.chars().collect();
    while i < chars.len() {
        if chars[i].is_uppercase() {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if i - start > 1 {
                spans.push(HighlightSpan {
                    start: char_to_byte(line, start),
                    end: char_to_byte(line, i),
                    style: theme.get("type"),
                });
            }
        } else {
            i += 1;
        }
    }
}

// ── Python syntax highlighting ──────────────────────────────

fn highlight_python(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    if let Some(pos) = line.find('#') {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        highlight_python_inner(&line[..pos], theme, spans);
        return;
    }
    highlight_python_inner(line, theme, spans);
}

fn highlight_python_inner(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    let keywords = [
        "def", "class", "if", "elif", "else", "for", "while", "return", "import", "from", "as",
        "with", "try", "except", "finally", "raise", "pass", "break", "continue", "yield",
        "lambda", "global", "nonlocal", "assert", "del", "in", "not", "and", "or", "is", "True",
        "False", "None",
    ];
    for &kw in &keywords {
        for (pos, _) in line.match_indices(kw) {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + kw.len(),
                style: theme.get("keyword"),
            });
        }
    }
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
    // Decorators
    if let Some(pos) = line.find('@') {
        let end = line[pos..]
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(line.len() - pos);
        spans.push(HighlightSpan {
            start: pos,
            end: pos + end,
            style: theme.get("attribute"),
        });
    }
}

// ── JavaScript/TypeScript highlighting ──────────────────────

fn highlight_js(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    if let Some(pos) = line.find("//") {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        highlight_js_inner(&line[..pos], theme, spans);
        return;
    }
    highlight_js_inner(line, theme, spans);
}

fn highlight_js_inner(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    let keywords = [
        "const",
        "let",
        "var",
        "function",
        "class",
        "if",
        "else",
        "for",
        "while",
        "return",
        "import",
        "export",
        "from",
        "async",
        "await",
        "new",
        "this",
        "typeof",
        "instanceof",
        "try",
        "catch",
        "finally",
        "throw",
        "switch",
        "case",
        "default",
        "break",
        "continue",
        "true",
        "false",
        "null",
        "undefined",
        "interface",
        "type",
        "enum",
        "extends",
        "implements",
    ];
    for &kw in &keywords {
        for (pos, _) in line.match_indices(kw) {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + kw.len(),
                style: theme.get("keyword"),
            });
        }
    }
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
}

// ── Go highlighting ─────────────────────────────────────────

fn highlight_go(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    if let Some(pos) = line.find("//") {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        return;
    }
    let keywords = [
        "func",
        "package",
        "import",
        "var",
        "const",
        "type",
        "struct",
        "interface",
        "if",
        "else",
        "for",
        "range",
        "return",
        "go",
        "defer",
        "chan",
        "select",
        "case",
        "default",
        "switch",
        "break",
        "continue",
        "fallthrough",
        "goto",
        "map",
        "true",
        "false",
        "nil",
    ];
    for &kw in &keywords {
        for (pos, _) in line.match_indices(kw) {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + kw.len(),
                style: theme.get("keyword"),
            });
        }
    }
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
}

// ── Shell highlighting ──────────────────────────────────────

fn highlight_shell(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    if let Some(pos) = line.find('#') {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        return;
    }
    let keywords = [
        "if", "then", "else", "fi", "for", "do", "done", "while", "case", "esac", "function",
        "return", "local", "export", "source", "alias", "echo", "exit", "set", "unset",
    ];
    for &kw in &keywords {
        for (pos, _) in line.match_indices(kw) {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + kw.len(),
                style: theme.get("keyword"),
            });
        }
    }
    // $VARIABLE
    let mut idx = 0;
    while let Some(pos) = line[idx..].find('$') {
        let abs = idx + pos;
        let after = &line[abs + 1..];
        let end = after
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(after.len());
        spans.push(HighlightSpan {
            start: abs,
            end: abs + 1 + end,
            style: theme.get("variable"),
        });
        idx = abs + 1;
    }
    find_strings(line, theme, spans);
}

// ── TOML highlighting ───────────────────────────────────────

fn highlight_toml(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    if let Some(pos) = line.find('#') {
        spans.push(HighlightSpan {
            start: pos,
            end: line.len(),
            style: theme.get("comment"),
        });
        return;
    }
    // [section]
    if line.trim_start().starts_with('[') {
        if let Some(end) = line.find(']') {
            spans.push(HighlightSpan {
                start: 0,
                end: end + 1,
                style: theme.get("namespace"),
            });
        }
    }
    // key = value
    if let Some(eq_pos) = line.find(" = ") {
        spans.push(HighlightSpan {
            start: 0,
            end: eq_pos,
            style: theme.get("keyword"),
        });
    }
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
}

// ── JSON highlighting ───────────────────────────────────────

fn highlight_json(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
    for kw in ["true", "false", "null"] {
        for (pos, _) in line.match_indices(kw) {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + kw.len(),
                style: theme.get("keyword"),
            });
        }
    }
}

// ── Markdown highlighting ───────────────────────────────────

fn highlight_markdown(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    // Headers
    if line.starts_with('#') {
        let _end = line.find(|c: char| c != '#').unwrap_or(line.len());
        spans.push(HighlightSpan {
            start: 0,
            end: line.len(),
            style: theme
                .get("keyword")
                .add_modifier(ratatui::style::Modifier::BOLD),
        });
        return;
    }
    // Code
    if line.starts_with("```") {
        spans.push(HighlightSpan {
            start: 0,
            end: line.len(),
            style: theme.get("string"),
        });
        return;
    }
    // Bold
    if let Some(pos) = line.find("**") {
        if let Some(end) = line[pos + 2..].find("**") {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + end + 4,
                style: theme
                    .get("keyword")
                    .add_modifier(ratatui::style::Modifier::BOLD),
            });
        }
    }
    // Inline code
    if let Some(pos) = line.find('`') {
        if let Some(end) = line[pos + 1..].find('`') {
            spans.push(HighlightSpan {
                start: pos,
                end: pos + end + 2,
                style: theme.get("string"),
            });
        }
    }
}

// ── Generic highlighting ────────────────────────────────────

fn highlight_generic(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    find_strings(line, theme, spans);
    find_numbers(line, theme, spans);
}

// ── Shared helpers ──────────────────────────────────────────

fn find_strings(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    // Double-quoted strings
    let mut in_string = false;
    let mut start = 0;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && in_string {
            escaped = true;
            continue;
        }
        if c == '"' {
            if !in_string {
                in_string = true;
                start = i;
            } else {
                spans.push(HighlightSpan {
                    start,
                    end: i + 1,
                    style: theme.get("string"),
                });
                in_string = false;
            }
        }
    }

    // Single-quoted strings (for languages that use them)
    in_string = false;
    escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && in_string {
            escaped = true;
            continue;
        }
        if c == '\'' {
            if !in_string {
                in_string = true;
                start = i;
            } else if i > start + 1 {
                // Don't match empty or single char
                spans.push(HighlightSpan {
                    start,
                    end: i + 1,
                    style: theme.get("string"),
                });
                in_string = false;
            }
        }
    }
}

fn find_numbers(line: &str, theme: &Theme, spans: &mut Vec<HighlightSpan>) {
    let mut i = 0;
    let chars: Vec<char> = line.chars().collect();
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let byte_start = char_to_byte(line, i);
            let mut j = i;
            while j < chars.len()
                && (chars[j].is_ascii_hexdigit()
                    || chars[j] == 'x'
                    || chars[j] == 'b'
                    || chars[j] == '.'
                    || chars[j] == '_')
            {
                j += 1;
            }
            let byte_end = char_to_byte(line, j);
            spans.push(HighlightSpan {
                start: byte_start,
                end: byte_end,
                style: theme.get("number"),
            });
            i = j;
        } else {
            i += 1;
        }
    }
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Theme;
    use ratatui::style::Color;

    #[test]
    fn test_rust_keywords() {
        let theme = Theme::default_dark();
        let spans = highlight_line("fn main() { let x = 42; }", Language::Rust, &theme);
        assert!(spans.len() > 3);
    }

    #[test]
    fn test_rust_comments() {
        let theme = Theme::default_dark();
        let spans = highlight_line("// this is a comment", Language::Rust, &theme);
        assert!(spans.iter().any(|s| s.style.fg == Some(Color::DarkGray)));
    }

    #[test]
    fn test_rust_strings() {
        let theme = Theme::default_dark();
        let spans = highlight_line("let s = \"hello\";", Language::Rust, &theme);
        assert!(spans.iter().any(|s| s.style.fg == Some(Color::Green)));
    }

    #[test]
    fn test_language_detection() {
        assert_eq!(Language::from_filename("main.rs"), Language::Rust);
        assert_eq!(Language::from_filename("app.py"), Language::Python);
        assert_eq!(Language::from_filename("index.ts"), Language::TypeScript);
        assert_eq!(Language::from_filename("Cargo.toml"), Language::Toml);
    }
}
