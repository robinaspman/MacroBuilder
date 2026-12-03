//! MacroBuilder desktop: the suggestion editor. A programmer opens a file, edits a draft and suggests it; the
//! code changes only when Claude Code or another agent agrees through `mb suggest agree`.
//!
//! The shell is read-only by construction: it reads files inside the project and posts suggestions through
//! `mb`, the one suggestion authority. It has no command that writes code, agrees or says nay, and it strips the
//! agents' environment markers from every `mb` it runs, so the app is a person's even when an agent started it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// Markers `agent_terminal.detect_agent` reads: never passed on, so `mb` sees a person.
const AGENT_MARKERS: &[&str] = &[
    "APIPLANNER_AGENT",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "CODEX_THREAD_ID",
    "GEMINI_CLI",
    "CURSOR_AGENT",
];
const MAX_OPEN_BYTES: u64 = 2 * 1024 * 1024;

struct Project {
    root: PathBuf,
    mb: PathBuf,
}

fn project() -> Project {
    let root = std::env::var_os("MACROBUILDER_ROOT")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = git_root(&root).unwrap_or(root);
    let mb = std::env::var_os("MACROBUILDER_MB")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mb"));
    Project { root, mb }
}

fn git_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// A path inside the project, or an error (no `..` escape, no symlink out).
fn inside(root: &Path, path: &str, must_exist: bool) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|e| format!("project {}: {e}", root.display()))?;
    let wanted = root.join(path);
    let resolved = if must_exist {
        wanted.canonicalize().map_err(|e| format!("{path}: {e}"))?
    } else {
        let parent = wanted.parent().ok_or("no parent folder")?;
        let parent = parent
            .ancestors()
            .find(|p| p.exists())
            .ok_or("no existing parent folder")?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !parent.starts_with(&root) {
            return Err(format!("{path} is outside the project"));
        }
        wanted
    };
    if !resolved.starts_with(&root) || path.split(['/', '\\']).any(|part| part == "..") {
        return Err(format!("{path} is outside the project"));
    }
    Ok(resolved)
}

fn mb(project: &Project, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(&project.mb);
    command.args(args).arg("--root").arg(&project.root).arg("--by").arg("user");
    for marker in AGENT_MARKERS {
        command.env_remove(marker);
    }
    let out = command.output().map_err(|e| format!("mb: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.trim().trim_start_matches("mb suggest: ").to_string())
    }
}

/// The draft goes to `mb` as a file (its `--from`), in the system's temp folder, removed after posting.
fn with_temp<T>(text: &str, run: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
    let path = std::env::temp_dir().join(format!(
        "macrobuilder-draft-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&path, text).map_err(|e| format!("draft: {e}"))?;
    let result = run(path.to_str().unwrap_or_default());
    let _ = std::fs::remove_file(&path);
    result
}

fn attach_args(attach: &[String]) -> Vec<String> {
    attach
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .flat_map(|p| ["--attach".to_string(), p.to_string()])
        .collect()
}

#[tauri::command]
fn project_info() -> Value {
    let p = project();
    json!({ "root": p.root, "mb": p.mb })
}

/// The file as it is, read-only. A path that doesn't exist yet opens as a new file.
#[tauri::command]
fn open_file(path: String) -> Result<Value, String> {
    let p = project();
    match inside(&p.root, &path, true) {
        Ok(full) => {
            let size = std::fs::metadata(&full).map_err(|e| e.to_string())?.len();
            if size > MAX_OPEN_BYTES {
                return Err(format!("{path} is {size} bytes: too large for the editor"));
            }
            let text = std::fs::read_to_string(&full).map_err(|_| format!("{path} is not UTF-8 text"))?;
            Ok(json!({ "path": path, "text": text, "new_file": false }))
        }
        Err(_) => {
            inside(&p.root, &path, false)?;
            Ok(json!({ "path": path, "text": "", "new_file": true }))
        }
    }
}

#[tauri::command]
fn suggestions() -> Result<Value, String> {
    let out = mb(&project(), &["suggest", "list", "--json"])?;
    serde_json::from_str(&out).map_err(|e| format!("mb list: {e}"))
}

#[tauri::command]
fn suggestion(id: String) -> Result<Value, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("bad suggestion id".into());
    }
    let out = mb(&project(), &["suggest", "show", &id, "--json"])?;
    serde_json::from_str(&out).map_err(|e| format!("mb show: {e}"))
}

/// The programmer's draft, posted as a suggestion: an edit of the file, or a new file. Nothing is written.
#[tauri::command]
fn suggest(path: String, draft: String, new_file: bool, why: String, attach: Vec<String>) -> Result<String, String> {
    let p = project();
    inside(&p.root, &path, !new_file)?;
    with_temp(&draft, |copy| {
        let verb = if new_file { "file" } else { "edit" };
        let mut args = vec!["suggest", verb, path.as_str(), "--from", copy, "--why", why.as_str()];
        let extra = attach_args(&attach);
        args.extend(extra.iter().map(String::as_str));
        mb(&p, &args)
    })
}

/// A comment on a suggestion (the person's side of the review talk; deciding stays the agents').
#[tauri::command]
fn comment(id: String, text: String, line: Option<u32>) -> Result<String, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("bad suggestion id".into());
    }
    let line = line.map(|l| l.to_string());
    let mut args = vec!["suggest", "comment", id.as_str(), text.as_str()];
    if let Some(line) = line.as_deref() {
        args.extend(["--line", line]);
    }
    mb(&project(), &args)
}

/// The agents' latest edits and the open review notes (the person's way back).
#[tauri::command]
fn agent_edits() -> Result<Value, String> {
    let p = project();
    let edits: Value = serde_json::from_str(&mb(&p, &["review", "edits", "--json"])?).map_err(|e| e.to_string())?;
    let notes: Value = serde_json::from_str(&mb(&p, &["review", "list", "--json"])?).map_err(|e| e.to_string())?;
    Ok(json!({ "items": edits, "notes": notes }))
}

#[tauri::command]
fn agent_edit(undo: String) -> Result<Value, String> {
    if !undo.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("bad edit id".into());
    }
    serde_json::from_str(&mb(&project(), &["review", "show", &undo, "--json"])?).map_err(|e| e.to_string())
}

/// A note on an agent edit; nothing is sent until `review_send`.
#[tauri::command]
fn review_note(undo: String, text: String, line: Option<u32>) -> Result<String, String> {
    let line = line.map(|l| l.to_string());
    let mut args = vec!["review", "note", undo.as_str(), text.as_str()];
    if let Some(line) = line.as_deref() {
        args.extend(["--line", line]);
    }
    mb(&project(), &args)
}

/// Every unsent note as one prompt suggestion for the agents.
#[tauri::command]
fn review_send() -> Result<String, String> {
    mb(&project(), &["review", "send"])
}

/// A stale edit merged onto the file as it is now, with conflict markers where it clashes.
#[tauri::command]
fn redraft(id: String) -> Result<Value, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("bad suggestion id".into());
    }
    serde_json::from_str(&mb(&project(), &["suggest", "redraft", &id, "--json"])?).map_err(|e| e.to_string())
}

/// An ask for an agent at a place ("make this retry on timeouts").
#[tauri::command]
fn suggest_prompt(place: String, text: String, attach: Vec<String>) -> Result<String, String> {
    let p = project();
    let mut args = vec!["suggest", "prompt", place.as_str(), text.as_str()];
    let extra = attach_args(&attach);
    args.extend(extra.iter().map(String::as_str));
    mb(&p, &args)
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            project_info,
            open_file,
            suggestions,
            suggestion,
            suggest,
            suggest_prompt,
            comment,
            agent_edits,
            agent_edit,
            review_note,
            review_send,
            redraft
        ])
        .run(tauri::generate_context!())
        .expect("MacroBuilder desktop failed to start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_project() {
        let root = std::env::temp_dir().join(format!("mb-desk-test-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
        assert!(inside(&root, "src/a.rs", true).is_ok());
        assert!(inside(&root, "src/new.rs", false).is_ok());
        assert!(inside(&root, "../outside.rs", false).is_err());
        assert!(inside(&root, "src/../../x", false).is_err());
        assert!(inside(&root, "/etc/passwd", true).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn attachments_become_flags() {
        assert_eq!(attach_args(&["a.rs".into(), " ".into()]), ["--attach", "a.rs"]);
    }
}
