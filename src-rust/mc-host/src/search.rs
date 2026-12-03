//! Find and replace across a project's files (`macrobuilder find|replace`), from the Architect's map of an
//! editor's search (VSCode 1.109's workbench/search: 78 actions; MIT-licensed upstream, rebuilt here lean).
//!
//! The files are the project's own (git's tracked and new, not ignored ones). Matching is literal text; a
//! replace is one vim batch over every file that matches: all of them or none, one undo id, journaled.

use std::path::{Path, PathBuf};

use anyhow::bail;
use serde::Serialize;

use crate::vimedit::{FileEdit, VimStep};

const MAX_FILE_BYTES: u64 = 2_000_000;
const MAX_MATCHES: usize = 2_000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Match {
    pub file: String,
    pub line: usize,
    pub text: String,
}

/// The project's files: git's tracked and untracked-but-not-ignored ones (relative paths).
#[allow(dead_code)]
pub fn project_files(root: &Path) -> anyhow::Result<Vec<String>> {
    let raw = crate::vcs::git(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    Ok(raw.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect())
}

/// A glob with `*` (any run inside one folder level), `**` (any folders) and `?`, matched on the whole path.
pub fn glob_match(glob: &str, path: &str) -> bool {
    fn go(g: &[u8], p: &[u8]) -> bool {
        match (g.first(), p.first()) {
            (None, None) => true,
            (None, Some(_)) => false,
            (Some(b'*'), _) if g.get(1) == Some(&b'*') => {
                let rest = if g.get(2) == Some(&b'/') { &g[3..] } else { &g[2..] };
                (0..=p.len()).any(|i| go(rest, &p[i..]))
            }
            (Some(b'*'), _) => (0..=p.len()).take_while(|&i| i == 0 || p[i - 1] != b'/').any(|i| go(&g[1..], &p[i..])),
            (Some(b'?'), Some(c)) if *c != b'/' => go(&g[1..], &p[1..]),
            (Some(a), Some(b)) if a == b => go(&g[1..], &p[1..]),
            _ => false,
        }
    }
    let pattern = if glob.contains('/') { glob.to_string() } else { format!("**/{glob}") };
    go(pattern.as_bytes(), path.as_bytes())
}

#[allow(dead_code)]
fn wanted(file: &str, globs: &[String]) -> bool {
    globs.is_empty() || globs.iter().any(|g| glob_match(g, file))
}

/// Every line holding TEXT (case-sensitive unless told otherwise), in the files the globs pick. git's own
/// searcher does the reading (threaded, ignored files skipped, binary files skipped): APIPlanner's 63k files took
/// 7 s read one by one here, and well under a second through it (2026-12-03).
pub fn find(root: &Path, text: &str, globs: &[String], case_sensitive: bool) -> anyhow::Result<Vec<Match>> {
    if text.is_empty() {
        bail!("find what? (some text)");
    }
    let mut args: Vec<String> = ["grep", "-z", "-n", "-I", "-F", "--untracked", "--exclude-standard", "--no-color"]
        .iter()
        .map(|a| a.to_string())
        .collect();
    if !case_sensitive {
        args.push("-i".into());
    }
    args.extend(["-e".to_string(), text.to_string(), "--".to_string()]);
    for glob in globs {
        let pattern = if glob.contains('/') { glob.clone() } else { format!("**/{glob}") };
        args.push(format!(":(glob){pattern}"));
    }
    let out = std::process::Command::new("git").arg("-C").arg(root).args(&args).output()?;
    match out.status.code() {
        Some(0) => {}
        Some(1) => return Ok(Vec::new()), // nothing found
        _ => bail!("git grep: {}", String::from_utf8_lossy(&out.stderr).trim()),
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut hits = Vec::new();
    for row in raw.lines() {
        // -z: FILE \0 LINE \0 TEXT
        let mut parts = row.splitn(3, '\0');
        let (Some(file), Some(line), Some(found)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Ok(line) = line.parse() else { continue };
        let size = std::fs::metadata(root.join(file)).map(|m| m.len()).unwrap_or(0);
        if size > MAX_FILE_BYTES {
            continue;
        }
        hits.push(Match { file: file.to_string(), line, text: found.chars().take(200).collect() });
        if hits.len() >= MAX_MATCHES {
            break;
        }
    }
    Ok(hits)
}

/// TEXT as a vim very-nomagic (`\V`) pattern: only the backslash and the separator mean anything there.
fn vim_literal(text: &str) -> String {
    text.replace('\\', "\\\\").replace('/', "\\/")
}

/// TEXT as a `:s` replacement: `\`, `/`, `&` and `~` are taken literally.
fn vim_replacement(text: &str) -> String {
    text.replace('\\', "\\\\").replace('/', "\\/").replace('&', "\\&").replace('~', "\\~")
}

/// The batch that replaces FROM with TO in every file holding it (case-sensitive, literal text).
pub fn replace_edits(root: &Path, from: &str, to: &str, globs: &[String]) -> anyhow::Result<Vec<FileEdit>> {
    if from.contains('\n') || to.contains('\n') {
        bail!("find and replace work on one line of text; use a vim batch for more");
    }
    let mut files: Vec<String> = find(root, from, globs, true)?.into_iter().map(|m| m.file).collect();
    files.dedup();
    if files.is_empty() {
        bail!("{from:?} is in no file{}", if globs.is_empty() { String::new() } else { format!(" matching {}", globs.join(", ")) });
    }
    let command = format!("%s/\\V{}/{}/g", vim_literal(from), vim_replacement(to));
    Ok(files
        .into_iter()
        .map(|f| {
            let path: PathBuf = root.join(&f);
            let expect = std::fs::read(&path).ok().map(|b| crate::vimedit::content_hash(&b));
            FileEdit { file: path, steps: vec![VimStep::Ex(command.clone())], expect, create: false }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_pick_files_like_an_editors_include_box() {
        assert!(glob_match("*.rs", "src/a.rs"));
        assert!(glob_match("src/**/*.rs", "src/x/y/a.rs"));
        assert!(glob_match("src/*.rs", "src/a.rs") && !glob_match("src/*.rs", "src/x/a.rs"));
        assert!(!glob_match("*.rs", "src/a.py"));
        assert!(glob_match("a?.txt", "dir/ab.txt"));
    }

    #[test]
    fn literal_text_survives_vim() {
        assert_eq!(vim_literal(r"a/b\c.*"), r"a\/b\\c.*");
        assert_eq!(vim_replacement("x & y ~ z/w"), r"x \& y \~ z\/w");
    }

    #[test]
    fn find_and_replace_in_a_repo() {
        let dir = std::env::temp_dir().join(format!("mc-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        crate::vcs::git(&dir, &["init", "-q"]).unwrap();
        std::fs::write(dir.join("src/a.rs"), "fn old_name() {}\nlet x = old_name();\n").unwrap();
        std::fs::write(dir.join("src/b.py"), "old_name = 1\n").unwrap();
        std::fs::write(dir.join(".gitignore"), "ignored.rs\n").unwrap();
        std::fs::write(dir.join("ignored.rs"), "old_name\n").unwrap();
        let hits = find(&dir, "OLD_NAME", &[], false).unwrap();
        assert_eq!(hits.len(), 3, "the ignored file is no part of the project: {hits:?}");
        assert_eq!(find(&dir, "old_name", &["*.rs".into()], true).unwrap().len(), 2);
        let edits = replace_edits(&dir, "old_name", "new/name&", &["*.rs".into()]).unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].steps, vec![VimStep::Ex(r"%s/\Vold_name/new\/name\&/g".into())]);
        assert!(edits[0].expect.is_some(), "a replace is refused when the file changed since it was found");
        assert!(replace_edits(&dir, "absent", "x", &[]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
