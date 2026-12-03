//! Version control for MacroBuilder: the everyday git work an AI or a programmer needs, as commands with JSON
//! answers (`macrobuilder git …`), and conflict resolution that lands through vim like every other edit (journaled,
//! undoable). Built from the Architect's map of an editor's git features (VSCode 1.109's git extension: 151
//! commands, of which these are the ones that matter); MIT-licensed upstream, rebuilt here in Rust.
//!
//! Lean on purpose: it runs the `git` program (no shell, arguments passed as they are) and reads its
//! machine-readable output. Nothing that rewrites or throws work away exists here: no push, no reset, no clean,
//! nothing forced.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context};
use serde::Serialize;

use crate::vimedit::VimStep;

/// Run git in ROOT with ARGS; its stdout, or its own error message.
pub fn git(root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .context("git is not installed")?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("git {}: {}", args.first().copied().unwrap_or(""), if why.is_empty() { "failed".into() } else { why });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The repository holding START (a file or a folder).
pub fn repo_root(start: &Path) -> anyhow::Result<PathBuf> {
    let dir = if start.is_dir() { start } else { start.parent().unwrap_or(Path::new(".")) };
    Ok(PathBuf::from(git(dir, &["rev-parse", "--show-toplevel"])?.trim()))
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileState {
    pub file: String,
    /// git's two-letter state (staged, then working tree): "M.", ".M", "A.", "D.", "UU" …
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Status {
    pub branch: String,
    pub ahead: i64,
    pub behind: i64,
    pub staged: Vec<FileState>,
    pub unstaged: Vec<FileState>,
    pub untracked: Vec<String>,
    pub conflicts: Vec<String>,
}

/// `git status --porcelain=v2 --branch -z`, read into lists.
pub fn status(root: &Path) -> anyhow::Result<Status> {
    let raw = git(root, &["status", "--porcelain=v2", "--branch", "-z"])?;
    let mut out = Status::default();
    let mut fields = raw.split('\0').filter(|f| !f.is_empty());
    while let Some(entry) = fields.next() {
        if let Some(head) = entry.strip_prefix("# branch.head ") {
            out.branch = head.to_string();
        } else if let Some(ab) = entry.strip_prefix("# branch.ab ") {
            let mut parts = ab.split(' ');
            out.ahead = parts.next().and_then(|a| a.trim_start_matches('+').parse().ok()).unwrap_or(0);
            out.behind = parts.next().and_then(|b| b.trim_start_matches('-').parse().ok()).unwrap_or(0);
        } else if let Some(path) = entry.strip_prefix("? ") {
            out.untracked.push(path.to_string());
        } else if entry.starts_with("1 ") || entry.starts_with("2 ") {
            let parts: Vec<&str> = entry.splitn(if entry.starts_with('1') { 9 } else { 10 }, ' ').collect();
            let (state, path) = (parts.get(1).copied().unwrap_or(".."), parts.last().copied().unwrap_or(""));
            if entry.starts_with("2 ") {
                fields.next(); // a rename's old path follows
            }
            let file = FileState { file: path.to_string(), state: state.to_string() };
            if !state.starts_with('.') {
                out.staged.push(file.clone());
            }
            if !state.ends_with('.') {
                out.unstaged.push(file);
            }
        } else if entry.starts_with("u ") {
            out.conflicts.push(entry.splitn(11, ' ').last().unwrap_or("").to_string());
        }
    }
    Ok(out)
}

/// The diff of FILE (or everything), of the working tree or of what is staged; at most 3000 lines.
pub fn diff(root: &Path, file: Option<&str>, staged: bool) -> anyhow::Result<Vec<String>> {
    let mut args = vec!["diff", "--no-color", "--no-ext-diff"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    if let Some(file) = file {
        args.push(file);
    }
    Ok(git(root, &args)?.lines().take(3000).map(str::to_string).collect())
}

pub fn stage(root: &Path, files: &[String]) -> anyhow::Result<()> {
    if files.is_empty() {
        bail!("stage what? (files, or . for everything)");
    }
    let mut args = vec!["add", "--"];
    args.extend(files.iter().map(String::as_str));
    git(root, &args).map(|_| ())
}

/// Stage every untracked file git doesn't ignore (VS Code's "Stage All Untracked Changes").
pub fn stage_untracked(root: &Path) -> anyhow::Result<Vec<String>> {
    let listed = git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let files: Vec<String> = listed.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect();
    if !files.is_empty() {
        stage(root, &files)?;
    }
    Ok(files)
}

pub fn unstage(root: &Path, files: &[String]) -> anyhow::Result<()> {
    if files.is_empty() {
        bail!("unstage what?");
    }
    let mut args = vec!["restore", "--staged", "--"];
    args.extend(files.iter().map(String::as_str));
    git(root, &args).map(|_| ())
}

/// Commit what is staged; refused when nothing is.
pub fn commit(root: &Path, message: &str) -> anyhow::Result<serde_json::Value> {
    commit_with(root, message, CommitOptions::default())
}

/// `--amend` (the last commit, while it is only local) and `--signoff` (a Signed-off-by trailer).
#[derive(Debug, Clone, Copy, Default)]
pub struct CommitOptions {
    pub amend: bool,
    pub signoff: bool,
}

pub fn commit_with(root: &Path, message: &str, options: CommitOptions) -> anyhow::Result<serde_json::Value> {
    if message.trim().is_empty() && !options.amend {
        bail!("a commit has a message (-m \"…\")");
    }
    if options.amend {
        // Amending rewrites the last commit: only while no remote branch holds it (no force-push, ever).
        if git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
            bail!("nothing to amend: there is no commit yet");
        }
        if !git(root, &["branch", "-r", "--contains", "HEAD"])?.trim().is_empty() {
            bail!("the last commit is on a remote branch already: make a new commit instead of amending");
        }
    } else {
        let nothing = Command::new("git").arg("-C").arg(root).args(["diff", "--cached", "--quiet"]).status()?.success();
        if nothing {
            bail!("nothing is staged: macrobuilder git stage FILE… first");
        }
    }
    let mut args = vec!["commit"];
    if options.amend {
        args.push("--amend");
    }
    if options.signoff {
        args.push("--signoff");
    }
    if message.trim().is_empty() {
        args.push("--no-edit");
    } else {
        args.extend(["-m", message]);
    }
    git(root, &args)?;
    let head = git(root, &["log", "-1", "--format=%h%x1f%s"])?;
    let (id, subject) = head.trim().split_once('\u{1f}').unwrap_or(("", ""));
    Ok(serde_json::json!({ "ok": true, "commit": id, "subject": subject }))
}

pub fn log(root: &Path, file: Option<&str>, limit: usize) -> anyhow::Result<Vec<serde_json::Value>> {
    let count = format!("-{}", limit.clamp(1, 500));
    let mut args = vec!["log", count.as_str(), "--date=short", "--format=%h%x1f%an%x1f%ad%x1f%s"];
    if let Some(file) = file {
        args.extend(["--", file]);
    }
    Ok(git(root, &args)?
        .lines()
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\u{1f}').collect();
            (p.len() == 4).then(|| serde_json::json!({ "commit": p[0], "author": p[1], "date": p[2], "subject": p[3] }))
        })
        .collect())
}

/// Who last changed LINE of FILE, in which commit, and why.
pub fn blame(root: &Path, file: &str, line: usize) -> anyhow::Result<serde_json::Value> {
    let range = format!("{line},{line}");
    let raw = git(root, &["blame", "--porcelain", "-L", range.as_str(), "--", file])?;
    let mut out = serde_json::json!({ "file": file, "line": line });
    if let Some(first) = raw.lines().next() {
        out["commit"] = serde_json::json!(first.split(' ').next().unwrap_or("").chars().take(9).collect::<String>());
    }
    for row in raw.lines() {
        for (key, field) in [("author ", "author"), ("summary ", "summary"), ("author-time ", "time")] {
            if let Some(value) = row.strip_prefix(key) {
                out[field] = serde_json::json!(value);
            }
        }
        if let Some(code) = row.strip_prefix('\t') {
            out["text"] = serde_json::json!(code);
        }
    }
    Ok(out)
}

pub fn branches(root: &Path) -> anyhow::Result<Vec<serde_json::Value>> {
    Ok(git(root, &["branch", "--format=%(HEAD)%(refname:short)"])?
        .lines()
        .map(|line| serde_json::json!({ "branch": line.trim_start_matches(['*', ' ']), "current": line.starts_with('*') }))
        .collect())
}

pub fn create_branch(root: &Path, name: &str) -> anyhow::Result<()> {
    git(root, &["check-ref-format", "--branch", name]).context("not a valid branch name")?;
    git(root, &["switch", "-c", name]).map(|_| ())
}

/// Switch branches; git itself refuses when it would overwrite uncommitted work.
pub fn switch(root: &Path, name: &str) -> anyhow::Result<()> {
    git(root, &["switch", name]).map(|_| ())
}

pub fn stash(root: &Path, action: &str, message: Option<&str>) -> anyhow::Result<Vec<String>> {
    match action {
        "list" => Ok(git(root, &["stash", "list"])?.lines().map(str::to_string).collect()),
        "push" => {
            let mut args = vec!["stash", "push", "--include-untracked"];
            if let Some(m) = message {
                args.extend(["-m", m]);
            }
            Ok(git(root, &args)?.lines().map(str::to_string).collect())
        }
        "staged" => {
            // only what is staged; the working tree keeps the rest (VS Code's "Stash Staged"): git 2.35+
            if !git_at_least(2, 35)? {
                bail!("stash staged needs git 2.35 or newer (this is {})", git(root, &["--version"])?.trim());
            }
            let mut args = vec!["stash", "push", "--staged"];
            if let Some(m) = message {
                args.extend(["-m", m]);
            }
            Ok(git(root, &args)?.lines().map(str::to_string).collect())
        }
        "pop" => Ok(git(root, &["stash", "pop"])?.lines().map(str::to_string).collect()),
        other => bail!("stash {other}? list, push [-m MSG], staged [-m MSG] or pop"),
    }
}

/// Whether the installed git is at least MAJOR.MINOR.
fn git_at_least(major: u32, minor: u32) -> anyhow::Result<bool> {
    let out = Command::new("git").arg("--version").output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace().nth(2).unwrap_or("0.0").split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (have_major, have_minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    Ok((have_major, have_minor) >= (major, minor))
}

/// Abort the operation in progress: a cherry-pick, merge, rebase or revert (whichever git is in).
pub fn abort(root: &Path) -> anyhow::Result<&'static str> {
    let has = |name: &str| -> anyhow::Result<bool> {
        let path = git(root, &["rev-parse", "--git-path", name])?;
        Ok(root.join(path.trim()).exists() || Path::new(path.trim()).exists())
    };
    for (marker, operation) in [
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
    ] {
        if has(marker)? {
            git(root, &[operation, "--abort"])?;
            return Ok(operation);
        }
    }
    bail!("nothing to abort: no cherry-pick, merge, rebase or revert is in progress")
}

// ---- conflicts --------------------------------------------------------------------------------------------

/// One conflict block in a file: `<<<<<<<` (start), an optional `|||||||` base, `=======` (mid), `>>>>>>>` (end);
/// lines are 1-based.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Conflict {
    pub index: usize,
    pub start: usize,
    pub mid: usize,
    pub end: usize,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}

pub fn conflicts(text: &str) -> Vec<Conflict> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].starts_with("<<<<<<<") {
            let start = i;
            let (mut base, mut mid, mut end) = (None, None, None);
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j];
                if l.starts_with("|||||||") && mid.is_none() {
                    base = Some(j);
                } else if l.starts_with("=======") && mid.is_none() {
                    mid = Some(j);
                } else if l.starts_with(">>>>>>>") && mid.is_some() {
                    end = Some(j);
                    break;
                } else if l.starts_with("<<<<<<<") {
                    break; // a nested start: the first block is broken, leave it
                }
                j += 1;
            }
            if let (Some(mid), Some(end)) = (mid, end) {
                let ours_end = base.unwrap_or(mid);
                out.push(Conflict {
                    index: out.len() + 1,
                    start: start + 1,
                    mid: mid + 1,
                    end: end + 1,
                    ours: lines[start + 1..ours_end].iter().map(|s| s.to_string()).collect(),
                    theirs: lines[mid + 1..end].iter().map(|s| s.to_string()).collect(),
                });
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The vim steps that resolve FILE's conflicts (all, or the one numbered INDEX) by taking ours, theirs or both
/// (ours first). Bottom-up, so earlier blocks keep their line numbers.
pub fn resolve_steps(text: &str, take: &str, index: Option<usize>) -> anyhow::Result<Vec<VimStep>> {
    if !matches!(take, "ours" | "theirs" | "both") {
        bail!("take ours, theirs or both");
    }
    let blocks: Vec<Conflict> = conflicts(text).into_iter().filter(|c| index.is_none_or(|i| c.index == i)).collect();
    if blocks.is_empty() {
        bail!(match index {
            Some(i) => format!("no conflict {i} in this file"),
            None => "no conflicts in this file".to_string(),
        });
    }
    let mut steps = Vec::new();
    for c in blocks.iter().rev() {
        let kept: Vec<&String> = match take {
            "ours" => c.ours.iter().collect(),
            "theirs" => c.theirs.iter().collect(),
            _ => c.ours.iter().chain(c.theirs.iter()).collect(),
        };
        let text = kept.iter().map(|l| format!("{l}\n")).collect::<String>();
        steps.push(VimStep::Change { from: c.start, to: c.end, text });
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-vcs-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@example.com"], &["config", "user.name", "T"]] {
            git(&dir, args).unwrap();
        }
        dir
    }

    #[test]
    fn status_stage_commit_log_blame() {
        let dir = repo("flow");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let s = status(&dir).unwrap();
        assert_eq!(s.untracked, vec!["a.txt"]);
        assert!(commit(&dir, "x").is_err(), "nothing staged");
        stage(&dir, &["a.txt".into()]).unwrap();
        assert_eq!(status(&dir).unwrap().staged, vec![FileState { file: "a.txt".into(), state: "A.".into() }]);
        let done = commit(&dir, "first").unwrap();
        assert_eq!(done["subject"], "first");
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        let s = status(&dir).unwrap();
        assert_eq!(s.branch, "main");
        assert_eq!(s.unstaged, vec![FileState { file: "a.txt".into(), state: ".M".into() }]);
        assert!(diff(&dir, Some("a.txt"), false).unwrap().iter().any(|l| l == "+two"));
        assert_eq!(log(&dir, None, 5).unwrap()[0]["subject"], "first");
        let who = blame(&dir, "a.txt", 1).unwrap();
        assert_eq!(who["author"], "Not Committed Yet");
        create_branch(&dir, "feature").unwrap();
        assert!(branches(&dir).unwrap().iter().any(|b| b["branch"] == "feature" && b["current"] == true));
        assert!(create_branch(&dir, "bad..name").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn amend_signoff_stash_staged_untracked_and_abort() {
        let dir = repo("extras");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        assert!(commit_with(&dir, "", CommitOptions { amend: true, signoff: false }).is_err(), "no commit yet");
        assert_eq!(stage_untracked(&dir).unwrap(), vec!["a.txt"]);
        commit_with(&dir, "first", CommitOptions { amend: false, signoff: true }).unwrap();
        assert!(git(&dir, &["log", "-1", "--format=%B"]).unwrap().contains("Signed-off-by: T <t@example.com>"));
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        stage(&dir, &["b.txt".into()]).unwrap();
        let done = commit_with(&dir, "", CommitOptions { amend: true, signoff: false }).unwrap();
        assert_eq!(done["subject"], "first", "amend keeps the message");
        assert_eq!(log(&dir, None, 5).unwrap().len(), 1);
        // a commit a remote branch holds is never amended
        git(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
        assert!(commit_with(&dir, "x", CommitOptions { amend: true, signoff: false }).is_err());
        // stash only the staged part
        std::fs::write(dir.join("a.txt"), "staged\n").unwrap();
        stage(&dir, &["a.txt".into()]).unwrap();
        std::fs::write(dir.join("b.txt"), "unstaged\n").unwrap();
        if git_at_least(2, 35).unwrap() {
            stash(&dir, "staged", Some("only staged")).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "unstaged\n");
        } else {
            let refused = stash(&dir, "staged", None).unwrap_err().to_string();
            assert!(refused.contains("2.35"), "{refused}");
        }
        assert!(abort(&dir).is_err(), "nothing in progress");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflicts_are_read_and_resolved_bottom_up() {
        let text = "a\n<<<<<<< HEAD\nours1\n=======\ntheirs1\n>>>>>>> b\nmid\n<<<<<<< HEAD\nours2\n||||||| base\nold\n=======\ntheirs2\n>>>>>>> b\nz\n";
        let found = conflicts(text);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].start, found[0].mid, found[0].end), (2, 4, 6));
        assert_eq!(found[1].ours, vec!["ours2"], "the base section is no part of ours");
        let steps = resolve_steps(text, "both", None).unwrap();
        assert_eq!(steps[0], VimStep::Change { from: 8, to: 14, text: "ours2\ntheirs2\n".into() }, "bottom first");
        assert_eq!(steps[1], VimStep::Change { from: 2, to: 6, text: "ours1\ntheirs1\n".into() });
        assert_eq!(resolve_steps(text, "theirs", Some(2)).unwrap().len(), 1);
        assert!(resolve_steps(text, "mine", None).is_err());
        assert!(resolve_steps("no markers\n", "ours", None).is_err());
    }
}
