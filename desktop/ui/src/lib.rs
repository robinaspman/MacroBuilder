//! MacroBuilder's suggestion editor, rendered in Rust and run as WebAssembly (the FRust pattern: a plain
//! `cdylib`, no bindgen; the page's bridge passes one JSON request and reads one JSON reply).
//!
//! The editor IS the suggestion box. A programmer edits a draft of a file here and posts it as a suggestion;
//! nothing in this UI writes code. A suggestion lands only when Claude Code or another agent agrees to it through
//! `mb suggest agree`, so this page has no agree or nay control.

mod diff;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The editor for one file: the file as it is (read-only) and the programmer's draft.
    Editor { path: String, original: String, draft: String, new_file: bool },
    /// Only the draft's diff, re-rendered while typing (the textarea itself is never redrawn).
    Diff { original: String, draft: String },
    /// The suggestion list, as `mb suggest list --json` gives it.
    List { items: Vec<Value> },
    /// One suggestion, as `mb suggest show ID --json` gives it.
    Detail { item: Value },
    /// The agents' latest edits (`mb review edits --json`) and the notes not sent yet.
    Edits { items: Vec<Value>, notes: Vec<Value> },
    /// One agent edit (`mb review show UNDO --json`): its diff, its notes, a note form.
    Edit { record: Value },
}

pub fn dispatch(request: Request) -> Value {
    match request {
        Request::Editor { path, original, draft, new_file } => editor(&path, &original, &draft, new_file),
        Request::Diff { original, draft } => {
            let lines = diff::lines(&original, &draft);
            json!({ "html": diff::html(&lines), "changed": diff::changed(&lines) })
        }
        Request::List { items } => json!({ "html": list(&items) }),
        Request::Detail { item } => json!({ "html": detail(&item) }),
        Request::Edits { items, notes } => json!({ "html": edits(&items, &notes) }),
        Request::Edit { record } => json!({ "html": agent_edit(&record) }),
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn editor(path: &str, original: &str, draft: &str, new_file: bool) -> Value {
    let lines = diff::lines(original, draft);
    let title = if new_file { "New file" } else { "Suggest a change" };
    let html = format!(
        r#"<section class="editor">
<header><h2>{title}: <code>{path}</code></h2>
<p class="rule">Your edit is a suggestion. The code changes only when an agent agrees to it.</p></header>
<textarea id="draft" spellcheck="false" wrap="off">{draft}</textarea>
<div class="post">
<input id="why" placeholder="Why (what the change is for)">
<input id="attach" placeholder="Attach code files: paths, comma separated">
<button id="post" {disabled}>Suggest</button>
</div>
<h3>Your suggestion</h3>
<div id="diff">{diff}</div>
<h3>Or ask an agent</h3>
<div class="post">
<input id="ask-text" placeholder="What should an agent do in this file? (e.g. make this retry on timeouts)">
<button id="ask">Ask</button>
</div>
</section>"#,
        path = escape(path),
        draft = escape(draft),
        disabled = if diff::changed(&lines) { "" } else { "disabled" },
        diff = diff::html(&lines),
    );
    json!({ "html": html, "changed": diff::changed(&lines) })
}

/// The person's way back (review notes): what the agents changed, newest first, and the batch waiting to go.
fn edits(items: &[Value], notes: &[Value]) -> String {
    let unsent: Vec<&Value> = notes.iter().filter(|n| n.get("sent").is_none_or(Value::is_null)).collect();
    let mut html = String::from(r#"<section class="review"><h2>What the agents changed</h2>"#);
    if unsent.is_empty() {
        html.push_str(r#"<p class="rule">Open an edit to note what should change; notes go to the agents as one batch.</p>"#);
    } else {
        html.push_str(&format!(
            r#"<p>{n} note(s) ready <button id="send-notes">Send to the agents</button></p><ul class="comments">"#,
            n = unsent.len()
        ));
        for note in &unsent {
            html.push_str(&format!(
                "<li><b>{id}</b> <code>{path}</code>: {text}</li>",
                id = escape(text(note, "id")),
                path = escape(text(note, "path")),
                text = escape(text(note, "text")),
            ));
        }
        html.push_str("</ul>");
    }
    if items.is_empty() {
        html.push_str(r#"<p class="empty">No agent edits in this project yet.</p>"#);
    } else {
        html.push_str(r#"<ul class="suggestions">"#);
        for item in items {
            html.push_str(&format!(
                r#"<li data-undo="{undo}"><b>{undo}</b> <i>{agent}</i> <code>{path}</code> {summary}</li>"#,
                undo = escape(text(item, "undo")),
                agent = escape(text(item, "agent")),
                path = escape(text(item, "path")),
                summary = escape(text(item, "summary")),
            ));
        }
        html.push_str("</ul>");
    }
    html.push_str("</section>");
    html
}

fn agent_edit(record: &Value) -> String {
    let undo = escape(text(record, "id"));
    let mut html = format!(r#"<article class="detail"><h2>Agent edit {undo}</h2>"#);
    for file in record.get("files").and_then(Value::as_array).into_iter().flatten() {
        html.push_str(&format!("<h3><code>{}</code></h3>", escape(text(file, "path"))));
        let lines: Vec<String> = file
            .get("diff")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        html.push_str(&detail(&json!({ "diff": lines, "id": "", "target": {} })).replace("<article class=\"detail\">", "<div>").replace("</article>", "</div>"));
    }
    let mut notes = String::new();
    for note in record.get("notes").and_then(Value::as_array).into_iter().flatten() {
        let line = note.get("line").and_then(Value::as_u64).map(|l| format!(" · line {l}")).unwrap_or_default();
        notes.push_str(&format!("<li><b>{}</b>{line}: {}</li>", escape(text(note, "id")), escape(text(note, "text"))));
    }
    html.push_str(&format!(
        r#"<h3>Notes</h3><ul class="comments">{notes}</ul><div class="post"><input id="note-text" placeholder="What should the agent change here?"><input id="note-line" placeholder="Line" size="5"><button id="add-note" data-undo="{undo}">Add note</button></div></article>"#
    ));
    html
}

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or("")
}

fn place(item: &Value) -> String {
    let target = item.get("target").cloned().unwrap_or(Value::Null);
    let path = text(&target, "path");
    match text(&target, "kind") {
        "c" => format!("{path}::{}", text(&target, "name")),
        _ => path.to_string(),
    }
}

fn list(items: &[Value]) -> String {
    if items.is_empty() {
        return r#"<p class="empty">No suggestions yet. Open a file, edit it, and suggest.</p>"#.into();
    }
    let waiting = items.iter().filter(|item| text(item, "status") == "open").count();
    let mut rows = format!(r#"<p class="waiting">{waiting} waiting for an agent</p>"#);
    let mut list = String::new();
    for item in items.iter().rev() {
        let status = text(item, "status");
        let what = match text(item, "kind") {
            "prompt" => text(item, "text"),
            _ => text(item, "why"),
        };
        list.push_str(&format!(
            r#"<li class="s-{status}" data-id="{id}"><b>{id}</b> <span class="status">{status}</span> <span class="kind">{kind}</span>{marks} <code>{place}</code> <i>by {by}</i> {what}</li>"#,
            marks = marks(item),
            id = escape(text(item, "id")),
            status = escape(status),
            kind = escape(text(item, "kind")),
            place = escape(&place(item)),
            by = escape(text(item, "by")),
            what = escape(&what.chars().take(90).collect::<String>()),
        ));
    }
    rows.push_str(&format!(r#"<ul class="suggestions">{list}</ul>"#));
    rows
}

/// What a list row adds after the kind: the last try (passed/failed) and the agent it is for.
fn marks(item: &Value) -> String {
    let mut out = String::new();
    if let Some(last) = item.get("tried").and_then(Value::as_array).and_then(|runs| runs.last()) {
        let ok = last.get("ok").and_then(Value::as_bool).unwrap_or(false);
        out.push_str(if ok {
            r#" <span class="tried ok" title="an agent tried it: the check passed">tried ✓</span>"#
        } else {
            r#" <span class="tried bad" title="an agent tried it: the check failed">tried ✗</span>"#
        });
    }
    if let Some(agent) = item.get("for").and_then(Value::as_str) {
        out.push_str(&format!(r#" <span class="for">→ {}</span>"#, escape(agent)));
    }
    out
}

fn detail(item: &Value) -> String {
    let mut body = String::new();
    if let Some(lines) = item.get("diff").and_then(Value::as_array) {
        body.push_str(r#"<pre class="diff">"#);
        for line in lines.iter().filter_map(Value::as_str) {
            let class = match line.chars().next() {
                Some('+') if !line.starts_with("+++") => "add",
                Some('-') if !line.starts_with("---") => "del",
                Some('@') => "hunk",
                _ => "ctx",
            };
            body.push_str(&format!(r#"<span class="{class}">{}</span>"#, escape(line)));
            body.push('\n');
        }
        body.push_str("</pre>");
    } else if text(item, "kind") == "prompt" {
        body.push_str(&format!("<blockquote>{}</blockquote>", escape(text(item, "text"))));
    }
    for clip in item.get("attachments").and_then(Value::as_array).into_iter().flatten() {
        body.push_str(&format!(
            r#"<details class="clip"><summary>Attached {} ({} bytes)</summary><pre>{}</pre></details>"#,
            escape(text(clip, "name")),
            clip.get("bytes").and_then(Value::as_u64).unwrap_or(0),
            escape(text(clip, "text")),
        ));
    }
    let review = match item.get("review") {
        Some(review) if review.is_object() => format!(
            r#"<p class="review">{verdict} by {by}{note}{kept}{undo}</p>"#,
            verdict = escape(text(review, "verdict")),
            by = escape(text(review, "by")),
            note = match text(review, "note") {
                "" => String::new(),
                note => format!(": {}", escape(note)),
            },
            kept = match review.get("rejected_hunks").and_then(Value::as_array) {
                Some(rejected) if !rejected.is_empty() => format!(
                    " · kept hunks {} · rejected {}",
                    review.get("hunks").map(Value::to_string).unwrap_or_default(),
                    Value::Array(rejected.clone())
                ),
                _ => String::new(),
            },
            undo = match text(review, "undo") {
                "" => String::new(),
                undo => format!(r#" · undo <code>{}</code>"#, escape(undo)),
            },
        ),
        _ => r#"<p class="review waiting">Waiting for an agent to review it.</p>"#.into(),
    };
    // A stale edit (an agent changed the same lines meanwhile) can be drafted again on the file as it is now.
    let redraft = if text(item, "kind") == "edit" && text(item, "status") == "stale" {
        let clashes = item.get("merge_conflicts").and_then(Value::as_u64).unwrap_or(0);
        format!(
            r#"<p class="stale">It clashes with a later change{n}. <button id="redraft" data-id="{id}">Redraft on the current file</button></p>"#,
            n = if clashes > 0 { format!(" ({clashes} place(s))") } else { String::new() },
            id = escape(text(item, "id")),
        )
    } else {
        String::new()
    };
    let review = review + &redraft;
    let mut talk = String::new();
    for note in item.get("comments").and_then(Value::as_array).into_iter().flatten() {
        let line = note.get("line").and_then(Value::as_u64).map(|l| format!(" · line {l}")).unwrap_or_default();
        let who = if note.get("agent").is_some_and(|a| !a.is_null()) { "agent" } else { "person" };
        talk.push_str(&format!(
            r#"<li class="{who}"><b>{by}</b>{line}: {text}</li>"#,
            by = escape(text(note, "by")),
            text = escape(text(note, "text")),
        ));
    }
    let talk = format!(
        r#"<h3>Comments</h3><ul class="comments">{talk}</ul><div class="post"><input id="comment-text" placeholder="Comment (the agents read it; they decide)"><input id="comment-line" placeholder="Line" size="5"><button id="comment" data-id="{id}">Comment</button></div>"#,
        id = escape(text(item, "id")),
    );
    format!(
        r#"<article class="detail"><h2>{id} · {kind} · <code>{place}</code></h2><p>{status} · by {by}{why}</p>{review}{body}{talk}</article>"#,
        id = escape(text(item, "id")),
        kind = escape(text(item, "kind")),
        place = escape(&place(item)),
        status = escape(text(item, "status")),
        by = escape(text(item, "by")),
        why = match text(item, "why") {
            "" => String::new(),
            why => format!(": {}", escape(why)),
        },
    )
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::{Request, dispatch};
    use std::{cell::RefCell, ptr, slice};

    thread_local! {
        static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn mb_alloc(len: usize) -> *mut u8 {
        Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
    }

    /// The host frees each request with the pointer and length `mb_alloc` gave.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn mb_free(start: *mut u8, len: usize) {
        unsafe { drop(Box::from_raw(ptr::slice_from_raw_parts_mut(start, len))) };
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn mb_dispatch(start: *const u8, len: usize) -> usize {
        let input = unsafe { slice::from_raw_parts(start, len) };
        let reply = serde_json::from_slice::<Request>(input)
            .map(dispatch)
            .and_then(|value| serde_json::to_vec(&value))
            .unwrap_or_else(|_| br#"{"html":"<p class=\"error\">MacroBuilder could not read this request.</p>"}"#.to_vec());
        let reply_len = reply.len();
        REPLY.with(|slot| slot.replace(reply));
        reply_len
    }

    /// The reply stays readable until the next dispatch.
    #[unsafe(no_mangle)]
    pub extern "C" fn mb_reply() -> *const u8 {
        REPLY.with(|slot| slot.borrow().as_ptr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_has_no_agree_or_save_only_suggest() {
        let out = dispatch(Request::Editor {
            path: "src/a.rs".into(),
            original: "fn a() {}\n".into(),
            draft: "fn a() { b() }\n".into(),
            new_file: false,
        });
        let html = out["html"].as_str().unwrap();
        assert!(html.contains(r#"id="post""#) && !html.contains("disabled"));
        let lower = html.to_lowercase();
        let controls: Vec<&str> = lower.split("<button").skip(1).collect();
        assert_eq!(controls.len(), 2, "two controls: Suggest and Ask (an agent)");
        assert!(!lower.contains(r#"id="agree"#) && !lower.contains(r#"id="nay"#) && !lower.contains(">save<"));
        assert_eq!(out["changed"], true);
    }

    #[test]
    fn an_unchanged_draft_cannot_be_suggested() {
        let out = dispatch(Request::Editor {
            path: "a".into(),
            original: "x\n".into(),
            draft: "x\n".into(),
            new_file: false,
        });
        assert!(out["html"].as_str().unwrap().contains("disabled"));
    }

    #[test]
    fn markup_in_code_is_escaped() {
        let out = dispatch(Request::Detail {
            item: json!({"id": "xa", "kind": "prompt", "text": "<script>x</script>", "target": {"path": "a"}}),
        });
        assert!(!out["html"].as_str().unwrap().contains("<script>"));
    }

    #[test]
    fn comments_and_kept_hunks_show_in_the_detail() {
        let out = dispatch(Request::Detail {
            item: json!({"id": "xa", "kind": "edit", "status": "applied", "by": "user", "target": {"path": "a"},
                "review": {"verdict": "agree", "by": "claude", "hunks": [1], "rejected_hunks": [2]},
                "comments": [{"by": "user", "agent": null, "line": 4, "text": "a <b>test</b> value"},
                             {"by": "claude", "agent": "claude", "line": null, "text": "kept the price"}]}),
        });
        let html = out["html"].as_str().unwrap();
        assert!(html.contains("rejected [2]") && html.contains("line 4") && html.contains(r#"class="agent""#));
        assert!(!html.contains("<b>test</b>"), "comment text is escaped");
        assert!(!html.to_lowercase().contains(r#"id="agree"#), "a person comments, never decides");
    }

    #[test]
    fn agent_edits_and_the_note_batch_render() {
        let out = dispatch(Request::Edits {
            items: vec![json!({"undo": "b1", "agent": "claude", "path": "src/a.py", "summary": "change"})],
            notes: vec![json!({"id": "n1", "path": "src/a.py", "text": "<oops>", "sent": null})],
        });
        let html = out["html"].as_str().unwrap();
        assert!(html.contains(r#"data-undo="b1""#) && html.contains(r#"id="send-notes""#) && !html.contains("<oops>"));
        let edit = dispatch(Request::Edit {
            record: json!({"id": "b1", "files": [{"path": "src/a.py", "diff": ["@@ -1 +1 @@", "-a", "+b"]}],
                           "notes": [{"id": "n1", "line": 1, "text": "why b"}]}),
        });
        let html = edit["html"].as_str().unwrap();
        assert!(html.contains(r#"class="add""#) && html.contains("line 1") && html.contains(r#"id="add-note""#));
    }

    #[test]
    fn a_stale_edit_offers_a_redraft() {
        let out = dispatch(Request::Detail {
            item: json!({"id": "xs", "kind": "edit", "status": "stale", "by": "user", "target": {"path": "a"},
                         "merge_conflicts": 2}),
        });
        let html = out["html"].as_str().unwrap();
        assert!(html.contains(r#"id="redraft""#) && html.contains("2 place(s)"));
        let open = dispatch(Request::Detail {
            item: json!({"id": "xo", "kind": "edit", "status": "open", "by": "user", "target": {"path": "a"}}),
        });
        assert!(!open["html"].as_str().unwrap().contains(r#"id="redraft""#));
    }

    #[test]
    fn the_list_shows_newest_first_and_waiting_ones() {
        let out = dispatch(Request::List {
            items: vec![
                json!({"id": "xa", "status": "applied", "kind": "edit", "by": "user", "target": {"path": "a"}}),
                json!({"id": "xb", "status": "open", "kind": "file", "by": "user", "target": {"path": "b"}}),
            ],
        });
        let html = out["html"].as_str().unwrap();
        assert!(html.find("xb").unwrap() < html.find("xa").unwrap());
        assert!(html.contains("1 waiting for an agent"));
        let marked = dispatch(Request::List {
            items: vec![json!({"id": "xc", "status": "open", "kind": "edit", "by": "user", "target": {"path": "c"},
                               "tried": [{"ok": false}], "for": "codex<x>"})],
        });
        let html = marked["html"].as_str().unwrap();
        assert!(html.contains("tried ✗") && html.contains("→ codex&lt;x&gt;"));
    }
}
