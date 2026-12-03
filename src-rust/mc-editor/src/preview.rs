//! mc-editor::preview — Live HTML/Markdown preview pane

/// Live preview content type.
pub enum PreviewContent {
    Markdown(String),
    Html(String),
    Json(String),
}

impl PreviewContent {
    pub fn from_markdown(text: &str) -> Self {
        Self::Markdown(text.to_string())
    }

    pub fn from_html(text: &str) -> Self {
        Self::Html(text.to_string())
    }

    pub fn from_json(text: &str) -> Self {
        Self::Json(text.to_string())
    }

    pub fn render(&self) -> String {
        match self {
            Self::Markdown(text) => render_markdown(text),
            Self::Html(html) => html.clone(),
            Self::Json(text) => render_json(text),
        }
    }
}

fn render_markdown(text: &str) -> String {
    let mut html = String::new();
    html.push_str("<!DOCTYPE html><html><head><meta charset='utf-8'><style>");
    html.push_str("body{font-family:system-ui,-apple-system,sans-serif;max-width:800px;margin:0 auto;padding:20px;line-height:1.6}");
    html.push_str("h1,h2,h3{color:#222;margin-top:1.5em}");
    html.push_str(
        "code{background:#f4f4f4;padding:2px 6px;border-radius:3px;font-family:monospace}",
    );
    html.push_str("pre{background:#f4f4f4;padding:15px;border-radius:5px;overflow-x:auto}");
    html.push_str("a{color:#0066cc;text-decoration:none}");
    html.push_str(
        "blockquote{border-left:4px solid #ddd;padding-left:15px;color:#666;margin:10px 0}",
    );
    html.push_str("ul,ol{padding-left:25px}");
    html.push_str("</style></head><body>");

    let mut in_code = false;
    let mut in_list = false;

    for line in text.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with("```") {
            if in_code {
                html.push_str("</code></pre>");
                in_code = false;
            } else {
                html.push_str("<pre><code>");
                in_code = true;
            }
            continue;
        }

        if in_code {
            html.push_str(&escape_html(line));
            html.push('\n');
            continue;
        }

        if let Some(stripped) = trimmed.strip_prefix("# ").filter(|_| !trimmed.starts_with("##")) {
            html.push_str(&format!("<h1>{}</h1>\n", escape_html(stripped)));
        } else if let Some(stripped) = trimmed.strip_prefix("## ") {
            html.push_str(&format!("<h2>{}</h2>\n", escape_html(stripped)));
        } else if let Some(stripped) = trimmed.strip_prefix("### ") {
            html.push_str(&format!("<h3>{}</h3>\n", escape_html(stripped)));
        } else if let Some(stripped) = trimmed.strip_prefix("- ") {
            if !in_list {
                html.push_str("<ul>\n");
                in_list = true;
            }
            html.push_str(&format!("<li>{}</li>\n", escape_html(stripped)));
        } else if trimmed.is_empty() {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            if !in_code {
                html.push_str("<br>\n");
            }
        } else {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            html.push_str(&format!("<p>{}</p>\n", process_inline(trimmed)));
        }
    }

    if in_list {
        html.push_str("</ul>");
    }

    html.push_str("</body></html>");
    html
}

fn render_json(text: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html><head><meta charset='utf-8'><style>
        body{{font-family:monospace;margin:0;padding:20px;background:#1e1e1e;color:#d4d4d4}}
        pre{{white-space:pre-wrap;word-wrap:break-word}}
        </style></head><body><pre>{}</pre></body></html>"#,
        escape_html(text)
    )
}

fn process_inline(text: &str) -> String {
    let result = escape_html(text);
    result.replace("`", "<code>").replace("`", "</code>")
}

fn escape_html(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        match c {
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '&' => result.push_str("&amp;"),
            '"' => result.push_str("&quot;"),
            _ => result.push(c),
        }
    }
    result
}
