//! AIs edit code with vim. MacroBuilder is a vibe-coding IDE: a person steers, the AIs write the
//! code, and they write it the way vim does, with normal-mode keys and Ex commands. That is a
//! language every model already knows, it says *what* changes (`ciw`, `dap`, `:%s/a/b/g`) instead
//! of retyping files, and it composes.
//!
//! Each edit runs real Vim (or Neovim) headless on a copy of the file, so every motion, text object,
//! register and Ex command means exactly what it means in vim. Then:
//!
//! * the copy replaces the file atomically (permissions kept), only if every step worked: a failed
//!   step leaves the file as it was;
//! * ``expect`` (the hash from an earlier view or edit) refuses to edit a file someone else changed
//!   meanwhile, so an AI never edits text it hasn't seen;
//! * the report says which lines changed and shows them numbered, with the cursor and the new hash:
//!   the AI sees its result without reading the file again;
//! * every edit goes into a journal MacroBuilder follows: the person watching sees the file open
//!   at the changed lines, marked as the AI's.
//!
//! Steps: ``normal`` keys in vim notation (`<Esc>`, `<CR>`, `<C-w>`, `<lt>` for a literal `<`),
//! ``ex`` commands (one line, with or without the colon), and for whole blocks of new code
//! ``append`` (vim's `append(line, …)`: after line N, 0 for the top) and ``change`` (lines from..to
//! replaced). Vim runs without any user config (`-u NONE`) and without auto-indent, so the same
//! steps give the same result on every machine.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_STEPS: usize = 200;
const TIMEOUT: Duration = Duration::from_secs(15);
const EXCERPT_CONTEXT: usize = 3;
const EXCERPT_MAX_LINES: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VimStep {
    /// Normal-mode keys, vim notation: `ciwnew_name<Esc>`, `gg=G`, `3dd`, `/fn main<CR>`.
    Normal(String),
    /// One Ex command: `%s/old/new/g`, `g/TODO/d`, `12,14>`, `:normal! A;`.
    Ex(String),
    /// New lines after line ``after`` (0: at the top): vim's `append()`.
    Append { after: usize, text: String },
    /// Lines ``from``..=``to`` replaced by ``text`` (empty text deletes them).
    Change { from: usize, to: usize, text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hunk {
    /// First changed line (1-based).
    pub start: usize,
    /// Lines it covered before, and covers now.
    pub before: usize,
    pub after: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VimEditReport {
    pub file: String,
    pub ok: bool,
    pub changed: bool,
    /// The edit made this file.
    #[serde(default)]
    pub created: bool,
    pub dry_run: bool,
    pub editor: String,
    pub steps: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub hash_before: String,
    pub hash_after: String,
    pub lines_before: usize,
    pub lines_after: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hunk: Option<Hunk>,
    /// The changed lines and a few around them, numbered as `   12| text`.
    pub excerpt: Vec<String>,
    /// The change itself: `-   12| old` and `+   12| new` lines.
    #[serde(default)]
    pub diff: Vec<String>,
    /// Where vim's cursor ended (line, column; 1-based).
    pub cursor: (usize, usize),
    /// Worth a look, though the edit landed: it changed nothing, it unbalanced brackets, a JSON file
    /// no longer parses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// FNV-1a: a stable content hash (the same on every machine and build), short enough to pass around.
pub fn content_hash(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The key names vim notation turns into keys; anything else in `<…>` stays literal text
/// (`Vec<String>` is code, not a key).
fn is_key_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const NAMES: &[&str] = &[
        "esc", "cr", "enter", "return", "tab", "bs", "del", "space", "lt", "bar", "bslash", "up", "down", "left",
        "right", "home", "end", "pageup", "pagedown", "nl", "insert", "nop",
    ];
    if NAMES.contains(&lower.as_str()) {
        return true;
    }
    if let Some(n) = lower.strip_prefix('f') {
        return n.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n));
    }
    // <C-w>, <S-Tab>, <M-x>, <A-j>, <C-S-x>
    let mut rest = lower.as_str();
    let mut modifiers = 0;
    while rest.len() > 2 && matches!(&rest[..2], "c-" | "s-" | "m-" | "a-") {
        rest = &rest[2..];
        modifiers += 1;
    }
    modifiers > 0 && (rest.chars().count() == 1 || NAMES.contains(&rest))
}

const KEY_NAMES: &[&str] = &[
    "Esc", "CR", "Enter", "Return", "Tab", "BS", "Del", "Space", "lt", "Bar", "Bslash", "Up", "Down", "Left",
    "Right", "Home", "End", "PageUp", "PageDown", "NL", "Insert", "Nop",
];

/// Edit distance counting a swap of two neighbours as one (`Ecs` is one slip from `Esc`), for
/// "did you mean" on short key names.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// `<Ecs>` is a typo for `<Esc>`, not text: typed into the file it would be a silent bug. A `<…>` that
/// is one short word within one letter of a key name (or a modifier form like `<X-w>`) is refused.
fn key_typo(name: &str) -> Option<String> {
    // Short names are code (`<T>`, `<K>` generics), never judged; real key typos are 3+ letters.
    if name.len() < 3 || name.len() > 9 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if let Some((modifier, _)) = lower.split_once('-') {
        if modifier.len() == 1 {
            return Some(format!("<{name}> isn't a key: modifiers are C- S- M- A- (like <C-w>); <lt> types a literal <"));
        }
    }
    KEY_NAMES
        .iter()
        .find(|known| {
            let known = known.to_ascii_lowercase();
            known.len() >= 2 && distance(&lower, &known) <= 1
        })
        .map(|known| format!("<{name}> isn't a key: did you mean <{known}>? (<lt> types a literal <)"))
}

/// Normal-mode keys as the body of a vimscript double-quoted string: `\` and `"` escaped, key names
/// turned into `\<Name>` so `execute "normal! …"` presses them; a misspelled key name is an error.
pub fn keys_to_vimscript(keys: &str) -> anyhow::Result<String> {
    let mut out = String::with_capacity(keys.len() + 8);
    let mut rest = keys;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            if let Some(close) = rest[1..].find('>') {
                let name = &rest[1..1 + close];
                if !name.is_empty() && !name.contains(['<', ' ']) && is_key_name(name) {
                    out.push_str("\\<");
                    out.push_str(name);
                    out.push('>');
                    rest = &rest[close + 2..];
                    continue;
                }
                if let Some(typo) = key_typo(name) {
                    bail!("{typo}");
                }
            }
        }
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\<CR>"),
            '\r' => {}
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    Ok(out)
}

/// Keys that record a macro (`qa…q`, then `@a`): recording is disabled inside `:normal!`, so these are
/// fed as typed keys (failures then show only through vim's error message).
fn records_macro(keys: &str) -> bool {
    let bytes = keys.as_bytes();
    keys.contains('@')
        && bytes.windows(2).any(|w| w[0] == b'q' && (w[1].is_ascii_alphanumeric() || w[1] == b'"'))
}

/// Text as a vimscript list of single-quoted lines (`''` is a quote inside them).
fn vim_lines(text: &str) -> String {
    if text.is_empty() {
        return "[]".to_string();
    }
    let lines: Vec<String> = text
        .strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .map(|l| format!("'{}'", l.trim_end_matches('\r').replace('\'', "''")))
        .collect();
    format!("[{}]", lines.join(", "))
}

fn script(steps: &[VimStep], report: &Path) -> anyhow::Result<String> {
    let mut body = String::new();
    for (index, step) in steps.iter().enumerate() {
        let number = index + 1;
        match step {
            // `:normal!` stops at the first command that fails (a search or motion that finds nothing);
            // the marker after the keys then never runs, and the step fails instead of the next keys
            // editing the wrong place. <C-\><C-n> leaves any mode first. Keys that record a macro are
            // fed as typed keys (`:normal!` can't record), guarded by vim's error message.
            VimStep::Normal(keys) => {
                let script_keys = keys_to_vimscript(keys).map_err(|e| anyhow::anyhow!("step {number}: {e}"))?;
                let shown = keys.replace('\'', "''").chars().take(60).collect::<String>();
                body.push_str("  let g:mc_step_ok = 0 | let v:errmsg = ''\n  try\n");
                if records_macro(keys) {
                    body.push_str(&format!("    call feedkeys(\"{script_keys}\\<C-\\>\\<C-n>:let g:mc_step_ok = 1\\<CR>\", 'xt')\n"));
                } else {
                    body.push_str(&format!("    execute \"normal! {script_keys}\\<C-\\>\\<C-n>:let g:mc_step_ok = 1\\<CR>\"\n"));
                }
                // A failing search inside `:normal!` raises vim's own error: it gets the step's number too.
                body.push_str(&format!("  catch\n    throw 'step {number} (normal {shown}): ' . substitute(v:exception, '^Vim(normal):', '', '')\n  endtry\n"));
                body.push_str(&format!(
                    "  if !empty(v:errmsg) | throw 'step {number} (normal {shown}): ' . v:errmsg | endif\n  \
                     if !g:mc_step_ok | throw 'step {number} (normal {shown}): a motion or search found nothing, so vim stopped there' | endif\n"
                ));
            }
            VimStep::Ex(command) => {
                if command.contains('\n') {
                    bail!("an ex step is one line (several commands: several steps)");
                }
                let command = command.trim().trim_start_matches(':');
                body.push_str(&format!(
                    "  try\n    execute \"{}\"\n  catch\n    throw 'step {number} (:{}): ' . v:exception\n  endtry\n",
                    command.replace('\\', "\\\\").replace('"', "\\\""),
                    command.replace('\'', "''").chars().take(60).collect::<String>()
                ));
            }
            VimStep::Append { after, text } => {
                body.push_str(&format!(
                    "  if {after} > line('$') | throw 'append after line {after}: the file has ' . line('$') . ' lines' | endif\n  call append({after}, {})\n  call cursor({}, 1)\n",
                    vim_lines(text),
                    after + 1
                ));
            }
            VimStep::Change { from, to, text } => {
                if *from == 0 || to < from {
                    bail!("change lines {from}..{to}: lines count from 1 and from <= to");
                }
                // The new lines go in after the old ones, then the old ones go: deleting every line of the buffer
                // first left vim one empty line behind (a whole-file change gained a blank last line, 2026-12-03).
                body.push_str(&format!(
                    "  if {to} > line('$') | throw 'change lines {from}..{to}: the file has ' . line('$') . ' lines' | endif\n  call append({to}, {})\n  silent {from},{to}delete _\n  call cursor({from}, 1)\n",
                    vim_lines(text)
                ));
            }
        }
    }
    let report = report.display().to_string().replace('\'', "''");
    Ok(format!(
        "set nocompatible nomore noswapfile noautoindent nosmartindent nocindent indentexpr= shortmess+=F\n\
         let g:mc_report = []\n\
         let g:mc_was_empty = line('$') == 1 && getline(1) ==# ''\n\
         let g:mc_target = expand('%:p')\n\
         call cursor(1, 1)\n\
         try\n{body}  if expand('%:p') !=# g:mc_target | throw 'a step left the file being edited (another buffer or file name): nothing was written' | endif\n  if g:mc_was_empty && line('$') > 1 && getline('$') ==# '' | silent $delete _ | endif\n  silent write\n  call add(g:mc_report, 'ok')\n\
         catch\n  call add(g:mc_report, 'error:' . v:exception)\n\
         endtry\n\
         call add(g:mc_report, 'cursor:' . line('.') . ':' . col('.'))\n\
         call writefile(g:mc_report, '{report}')\n\
         qall!\n"
    ))
}

/// Which vim edits here: Vim, else Neovim (`MACROCODER_VIM` picks one explicitly).
pub fn editor() -> Option<(PathBuf, &'static str)> {
    if let Ok(chosen) = std::env::var("MACROCODER_VIM") {
        let path = PathBuf::from(&chosen);
        let path = if path.is_absolute() { Some(path) } else { crate::catalog::which(&chosen) };
        if let Some(path) = path {
            let kind = if path.file_name().is_some_and(|n| n.to_string_lossy().contains("nvim")) { "nvim" } else { "vim" };
            return Some((path, kind));
        }
    }
    crate::catalog::which("vim")
        .map(|p| (p, "vim"))
        .or_else(|| crate::catalog::which("nvim").map(|p| (p, "nvim")))
}

fn read_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let meta = std::fs::metadata(path).with_context(|| format!("{}", path.display()))?;
    if !meta.is_file() {
        bail!("{} is not a file", path.display());
    }
    if meta.len() > MAX_FILE_BYTES {
        bail!("{} is larger than {} MB", path.display(), MAX_FILE_BYTES / 1024 / 1024);
    }
    Ok(std::fs::read(path)?)
}

fn line_count(text: &str) -> usize {
    if text.is_empty() { 0 } else { text.lines().count() }
}

/// The one changed region between two texts (common start and end trimmed), 1-based.
pub fn hunk(before: &str, after: &str) -> Option<Hunk> {
    if before == after {
        return None;
    }
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0;
    while end < a.len() - start && end < b.len() - start && a[a.len() - 1 - end] == b[b.len() - 1 - end] {
        end += 1;
    }
    Some(Hunk { start: start + 1, before: a.len() - start - end, after: b.len() - start - end })
}

/// Lines ``from``..=``to`` (1-based) numbered the way vim's `:set number` shows them.
pub fn numbered(text: &str, from: usize, to: usize) -> Vec<String> {
    text.lines()
        .enumerate()
        .skip(from.saturating_sub(1))
        .take(to.saturating_sub(from.max(1)) + 1)
        .map(|(i, line)| format!("{:>5}| {line}", i + 1))
        .collect()
}

/// What an AI reads before it edits: lines around ``line`` (or the top), numbered, with the hash
/// to pass as ``expect``.
pub fn view(path: &Path, line: Option<usize>, context: usize) -> anyhow::Result<serde_json::Value> {
    let bytes = read_file(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let total = line_count(&text);
    let center = line.unwrap_or(1).clamp(1, total.max(1));
    let (from, to) = (center.saturating_sub(context).max(1), (center + context).min(total.max(1)));
    Ok(serde_json::json!({
        "file": path.display().to_string(),
        "lines": total,
        "hash": content_hash(&bytes),
        "from": from,
        "to": to,
        "text": numbered(&text, from, to),
    }))
}

/// One file's part of an edit: its steps, the hash they were written against, and whether the file
/// may be created (a new file starts empty; its folders are made when the edit is written).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEdit {
    pub file: PathBuf,
    pub steps: Vec<VimStep>,
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub create: bool,
}

/// An edit of one or more files: all of them land, or none does.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchReport {
    pub ok: bool,
    pub dry_run: bool,
    /// The id to undo it with (`macrobuilder undo ID`), when it changed anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    pub files: Vec<VimEditReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The check run after the edit (`--check`), and whether it kept the edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckResult>,
}

/// A command run right after an edit lands (tests, a build, a linter): if it fails, the edit is undone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub command: String,
    pub ok: bool,
    pub exit: Option<i32>,
    /// The last lines it printed (what to fix).
    pub output: Vec<String>,
    /// The edit was taken back because the check failed.
    pub undone: bool,
}

const CHECK_TIMEOUT: Duration = Duration::from_secs(600);
const CHECK_OUTPUT_LINES: usize = 40;

/// The project folder a check runs in: the git checkout holding ``file`` (else its folder).
pub fn project_root(file: &Path) -> PathBuf {
    let start = file.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    // A real repository only: an empty /tmp/.git folder (left by some tool) made /tmp the project of every
    // temp file, and checks ran there (2026-12-03). A worktree's .git is a file.
    let is_repo = |d: &Path| d.join(".git").join("HEAD").is_file() || d.join(".git").is_file();
    start.ancestors().find(|d| is_repo(d)).map(Path::to_path_buf).unwrap_or(start)
}

fn run_check(command: &str, cwd: &Path) -> CheckResult {
    let mut child = match Command::new("sh")
        .arg("-c")
        .arg(format!("{command} 2>&1"))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => return CheckResult { command: command.into(), ok: false, exit: None, output: vec![format!("couldn't start it: {err}")], undone: false },
    };
    // Output read on a thread, so a check that prints a lot can't fill the pipe and hang.
    let mut stdout = child.stdout.take().expect("piped");
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut text); // a broken pipe only shortens the output shown
        text
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > CHECK_TIMEOUT => {
                let _ = child.kill(); // past its time: stopped, and counted as failed
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    let text = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    let output = lines[lines.len().saturating_sub(CHECK_OUTPUT_LINES)..].iter().map(|l| l.to_string()).collect();
    let exit = status.and_then(|s| s.code());
    let mut output: Vec<String> = output;
    if status.is_none() {
        output.push(format!("(stopped after {}s)", CHECK_TIMEOUT.as_secs()));
    }
    CheckResult { command: command.into(), ok: exit == Some(0), exit, output, undone: false }
}

/// Edit, then run ``check`` in the project; a failing check undoes the edit (all its files) and says
/// why: an AI gets "it compiles" or "here is what broke" from one call, and nothing broken stays.
pub fn edit_files_checked(edits: &[FileEdit], dry_run: bool, check: Option<&str>) -> anyhow::Result<BatchReport> {
    let mut report = edit_files(edits, dry_run)?;
    let Some(command) = check.filter(|c| !c.trim().is_empty()) else {
        return Ok(report);
    };
    if !report.ok || dry_run || report.undo.is_none() {
        return Ok(report); // nothing landed: nothing to check
    }
    let cwd = project_root(Path::new(&report.files[0].file));
    let mut result = run_check(command, &cwd);
    if !result.ok {
        let id = report.undo.clone().expect("checked above");
        match undo(&id) {
            Ok(_) => {
                result.undone = true;
                report.undo = None;
                report.ok = false;
                report.error = Some(format!("the check `{command}` failed (exit {}): the edit was undone", result.exit.map_or("-".into(), |c| c.to_string())));
                for f in &mut report.files {
                    f.changed = false;
                    f.hash_after = f.hash_before.clone();
                }
            }
            Err(err) => {
                report.ok = false;
                report.error = Some(format!("the check `{command}` failed, and undoing the edit failed too ({err}): undo {id} by hand"));
            }
        }
    }
    report.check = Some(result);
    Ok(report)
}

/// Run ``steps`` on ``path`` with vim. ``expect``: the hash the AI's steps were written against.
/// ``dry_run``: report what would change, leave the file alone.
pub fn edit(path: &Path, steps: &[VimStep], expect: Option<&str>, dry_run: bool) -> anyhow::Result<VimEditReport> {
    let batch = edit_files(
        &[FileEdit { file: path.to_path_buf(), steps: steps.to_vec(), expect: expect.map(str::to_string), create: false }],
        dry_run,
    )?;
    Ok(batch.files.into_iter().next().expect("one file in, one report out"))
}

/// The path an edit works on: a file's real location (a symlink's target: replacing a link would
/// turn it into a plain file), or for a file to be created, its absolute path.
fn resolve(path: &Path, create: bool) -> anyhow::Result<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(real) => Ok(real),
        Err(_) if create => {
            let absolute = std::path::absolute(path)?;
            if absolute.file_name().is_none() {
                bail!("{} names no file", path.display());
            }
            Ok(absolute)
        }
        Err(err) => Err(anyhow::anyhow!("{}: {err} (to make a new file, edit it with create)", path.display())),
    }
}

struct Prepared {
    path: PathBuf,
    created: bool,
    before: Vec<u8>,
    after: Vec<u8>,
    report: VimEditReport,
}

/// Edit several files as one change: every file's steps run in vim first, and only when all of them
/// worked are the files written (each atomically; a failure part-way puts the earlier ones back).
/// Locks are taken in path order, so two batches over the same files never wait on each other forever.
pub fn edit_files(edits: &[FileEdit], dry_run: bool) -> anyhow::Result<BatchReport> {
    if edits.is_empty() {
        bail!("no files to edit");
    }
    let total_steps: usize = edits.iter().map(|e| e.steps.len()).sum();
    if total_steps > MAX_STEPS {
        bail!("{total_steps} steps; at most {MAX_STEPS} in one edit");
    }
    let (vim, kind) = editor().ok_or_else(|| anyhow::anyhow!("neither vim nor nvim is installed: AIs edit through vim"))?;
    let mut targets = Vec::with_capacity(edits.len());
    for e in edits {
        if e.steps.is_empty() {
            bail!("{}: no steps (normal keys, ex commands, append or change)", e.file.display());
        }
        targets.push(resolve(&e.file, e.create)?);
    }
    let mut order: Vec<usize> = (0..targets.len()).collect();
    order.sort_by(|a, b| targets[*a].cmp(&targets[*b]));
    if order.windows(2).any(|w| targets[w[0]] == targets[w[1]]) {
        bail!("a file appears twice: give each file once, with all its steps together");
    }
    // One edit of a file at a time, across processes: two agents editing the same file take turns
    // (each on the other's result) instead of the second silently undoing the first.
    let _locks: Vec<std::fs::File> = order.iter().map(|i| lock_file(&targets[*i])).collect::<anyhow::Result<_>>()?;

    let mut prepared = Vec::with_capacity(edits.len());
    for (e, path) in edits.iter().zip(&targets) {
        let exists = path.exists();
        if !exists && !e.create {
            bail!("{} doesn't exist (to make it, edit with create)", path.display());
        }
        if exists && e.create && e.expect.is_none() {
            bail!("{} already exists: view it and edit it (with its hash), or leave create off", path.display());
        }
        let line_addressed = e.steps.iter().any(|s| matches!(s, VimStep::Append { .. } | VimStep::Change { .. }));
        if exists && line_addressed && e.expect.as_deref().is_none_or(str::is_empty) {
            bail!(
                "{}: append/change use line numbers, which are only right for the text they were read from: \
                 pass that view's hash as expect (macrobuilder view FILE)",
                path.display()
            );
        }
        let before = if exists { read_file(path)? } else { Vec::new() };
        let hash_before = content_hash(&before);
        if let Some(expected) = e.expect.as_deref().filter(|x| !x.is_empty()) {
            if expected != hash_before {
                bail!(
                    "{} changed since it was read (hash {hash_before}, not {expected}): view it again before editing",
                    path.display()
                );
            }
        }
        let run = run_vim(&vim, kind, path, &before, &e.steps)?;
        let after = run.after.unwrap_or_else(|| before.clone());
        let ok = run.error.is_none();
        let mut report = report_for(path, kind, &e.steps, &before, &after, ok, run.error, run.cursor, dry_run, !exists);
        if !run.confined {
            report.warnings.push("this kernel has no Landlock: vim's file writes weren't confined to the edit (shell commands were still refused)".into());
        }
        prepared.push(Prepared { path: path.clone(), created: !exists, before, after, report });
    }

    let ok = prepared.iter().all(|p| p.report.ok);
    let first_error = prepared.iter().find_map(|p| p.report.error.as_ref().map(|e| format!("{}: {e}", p.path.display())));
    let changed: Vec<&Prepared> = prepared.iter().filter(|p| p.report.changed).collect();
    let mut undo = None;
    if ok && !dry_run && !changed.is_empty() {
        // Someone outside these edits (a person saving in an editor) may have written meanwhile.
        for p in &changed {
            let now = if p.created { if p.path.exists() { Some(read_file(&p.path)?) } else { None } } else { Some(read_file(&p.path)?) };
            let unchanged = if p.created { now.is_none() } else { now.as_deref() == Some(&p.before[..]) };
            if !unchanged {
                bail!("{} changed while vim was editing it: nothing was written; view it again", p.path.display());
            }
        }
        undo = Some(save_undo(&changed)?);
        let mut written: Vec<&Prepared> = Vec::new();
        for p in &changed {
            let result = (|| -> anyhow::Result<()> {
                if p.created {
                    if let Some(dir) = p.path.parent() {
                        std::fs::create_dir_all(dir)?;
                    }
                }
                replace_atomically(&p.path, &p.after)
            })();
            if let Err(err) = result {
                // Put back what this edit already wrote: a half-applied change is worse than none.
                for done in written.iter().rev() {
                    let restored = if done.created { std::fs::remove_file(&done.path).map_err(anyhow::Error::from) } else { replace_atomically(&done.path, &done.before) };
                    if let Err(back) = restored {
                        log::error!("vimedit: couldn't put {} back after a failed edit: {back}", done.path.display());
                    }
                }
                bail!("writing {} failed ({err}): the files written before it were put back", p.path.display());
            }
            written.push(p);
        }
    }
    let mut files: Vec<VimEditReport> = prepared.into_iter().map(|p| p.report).collect();
    if !ok {
        // Nothing was written: no file reports a change.
        for f in &mut files {
            f.changed = false;
            f.hash_after = f.hash_before.clone();
        }
    }
    Ok(BatchReport { ok, dry_run, undo, files, error: if ok { None } else { first_error }, check: None })
}

struct VimRun {
    after: Option<Vec<u8>>,
    error: Option<String>,
    cursor: (usize, usize),
    /// The kernel kept vim's writes inside its work folder (false: an old kernel without Landlock).
    confined: bool,
}

/// Vim, headless, on a private copy of ``before`` named like ``path`` (so filetype-dependent
/// commands see the same name).
fn run_vim(vim: &Path, kind: &str, path: &Path, before: &[u8], steps: &[VimStep]) -> anyhow::Result<VimRun> {
    let work = std::env::temp_dir().join(format!("mc-vimedit-{}-{}", std::process::id(), content_hash(path.display().to_string().as_bytes())));
    // Private: the copy is the file's content, and /tmp is shared with every user of the machine.
    {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::remove_dir_all(&work); // a leftover from a killed run; fresh one below
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&work)?;
    }
    let copy = work.join(path.file_name().unwrap_or_else(|| "buffer".as_ref()));
    let report_path = work.join("report.txt");
    let script_path = work.join("edit.vim");
    std::fs::write(&copy, before)?;
    std::fs::write(&script_path, script(steps, &report_path)?)?;

    let mut command = Command::new(vim);
    // -Z: restricted mode: no shell commands, filters, system() or :terminal, whatever the steps say.
    if kind == "nvim" {
        command.args(["--clean", "-es", "-Z", "-n", "-i", "NONE"]);
    } else {
        // UTF-8 before the file is read (vim's default follows the locale: under C, `ciw` could split
        // a multibyte character).
        command.args(["-Es", "-Z", "-u", "NONE", "-i", "NONE", "-n", "-N", "--cmd", "set encoding=utf-8 fileencodings=ucs-bom,utf-8,latin1"]);
    }
    command.arg("-S").arg(&script_path).arg(&copy).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // The kernel keeps vim's writes inside the work folder (crate::confine): `:w! ~/.bashrc`,
    // writefile() and :redir fail there, whatever option the steps switch back on.
    let confined = crate::confine::available();
    if confined {
        let lock = crate::confine::writes_only_beneath(&work)?;
        // SAFETY: the closure makes only raw syscalls (async-signal-safe) between fork and exec.
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(lock);
        }
    }
    let mut child = command.spawn().with_context(|| format!("starting {}", vim.display()))?;
    let started = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill(); // a runaway macro: vim is stopped, the file is untouched
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&work);
            bail!("vim didn't finish in {}s (a recursive macro?): nothing was changed", TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let report = std::fs::read_to_string(&report_path).unwrap_or_default();
    let error = report.lines().find_map(|l| l.strip_prefix("error:")).map(str::to_string);
    let cursor = report
        .lines()
        .find_map(|l| l.strip_prefix("cursor:"))
        .and_then(|c| c.split_once(':'))
        .map(|(l, c)| (l.parse().unwrap_or(1), c.parse().unwrap_or(1)))
        .unwrap_or((1, 1));
    let finished = report.lines().any(|l| l == "ok");
    let after = if finished && error.is_none() { Some(std::fs::read(&copy)?) } else { None };
    let _ = std::fs::remove_dir_all(&work);
    let error = if finished && error.is_none() {
        None
    } else {
        Some(error.unwrap_or_else(|| "vim stopped before the steps finished".to_string()))
    };
    Ok(VimRun { after, error, cursor, confined })
}

#[allow(clippy::too_many_arguments)]
fn report_for(
    path: &Path,
    kind: &str,
    steps: &[VimStep],
    before: &[u8],
    after: &[u8],
    ok: bool,
    error: Option<String>,
    cursor: (usize, usize),
    dry_run: bool,
    created: bool,
) -> VimEditReport {
    let text_before = String::from_utf8_lossy(before).into_owned();
    let text_after = String::from_utf8_lossy(after).into_owned();
    let changed = ok && (before != after || created);
    let hunk = if changed { hunk(&text_before, &text_after) } else { None };
    let excerpt = match &hunk {
        Some(h) => {
            let from = h.start.saturating_sub(EXCERPT_CONTEXT).max(1);
            let to = (h.start + h.after.max(1) - 1 + EXCERPT_CONTEXT).min(line_count(&text_after)).min(from + EXCERPT_MAX_LINES);
            numbered(&text_after, from, to)
        }
        None => Vec::new(),
    };
    let diff = hunk.as_ref().map(|h| diff_lines(&text_before, &text_after, h)).unwrap_or_default();
    VimEditReport {
        file: path.display().to_string(),
        ok,
        changed,
        created: created && changed,
        dry_run,
        editor: kind.to_string(),
        steps: steps.len(),
        error,
        hash_before: content_hash(before),
        hash_after: content_hash(if changed { after } else { before }),
        lines_before: line_count(&text_before),
        lines_after: line_count(if changed { &text_after } else { &text_before }),
        hunk,
        excerpt,
        diff,
        cursor,
        warnings: if ok { warnings(path, &text_before, &text_after, changed) } else { Vec::new() },
    }
}

/// Opens minus closes of each bracket kind (strings and comments counted too: only a change matters).
fn balance(text: &str) -> [i64; 3] {
    let mut out = [0i64; 3];
    for c in text.chars() {
        match c {
            '(' => out[0] += 1,
            ')' => out[0] -= 1,
            '[' => out[1] += 1,
            ']' => out[1] -= 1,
            '{' => out[2] += 1,
            '}' => out[2] -= 1,
            _ => {}
        }
    }
    out
}

/// What the person or the AI should look at although the edit worked: cheap checks that catch the
/// common broken edits (a lost closing brace, a JSON file that no longer parses, steps that did nothing).
fn warnings(path: &Path, before: &str, after: &str, changed: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !changed {
        out.push("the steps ran but changed nothing".to_string());
        return out;
    }
    let (was, now) = (balance(before), balance(after));
    for (i, (open, close)) in [('(', ')'), ('[', ']'), ('{', '}')].iter().enumerate() {
        let delta = now[i] - was[i];
        if delta != 0 {
            let (more, kind) = if delta > 0 { (delta, open) } else { (-delta, close) };
            out.push(format!("brackets: {more} more '{kind}' than before the edit (a lost or extra {open}{close}?)"));
        }
    }
    if path.extension().is_some_and(|e| e == "json") && serde_json::from_str::<serde_json::Value>(after).is_err() {
        let was_json = serde_json::from_str::<serde_json::Value>(before).is_ok();
        if was_json || before.trim().is_empty() {
            out.push("the file is no longer valid JSON".to_string());
        }
    }
    out
}

/// The hunk as a diff: `-   12| old` for each line it replaced, `+   12| new` for each it has now.
pub fn diff_lines(before: &str, after: &str, h: &Hunk) -> Vec<String> {
    const MAX: usize = 120;
    let old = before.lines().enumerate().skip(h.start - 1).take(h.before).map(|(i, l)| format!("-{:>5}| {l}", i + 1));
    let new = after.lines().enumerate().skip(h.start - 1).take(h.after).map(|(i, l)| format!("+{:>5}| {l}", i + 1));
    let mut out: Vec<String> = old.chain(new).take(MAX).collect();
    if h.before + h.after > MAX {
        out.push(format!("… {} more line(s)", h.before + h.after - MAX));
    }
    out
}

// ---- undo: the person (or the AI) takes an edit back ---------------------------------------------

const UNDO_KEPT: usize = 200;

fn undo_dir() -> PathBuf {
    journal_path().with_file_name("undo")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoFile {
    file: String,
    created: bool,
    /// The content after the edit: undo only puts the old one back while this is still what's there.
    hash_after: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoRecord {
    id: String,
    at: u64,
    files: Vec<UndoFile>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Keep what each file was before the edit (outside the project), and return the edit's id.
fn save_undo(changed: &[&Prepared]) -> anyhow::Result<String> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = undo_dir();
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    static EDITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let at = now_secs();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = EDITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed: Vec<u8> = changed
        .iter()
        .flat_map(|p| p.path.display().to_string().into_bytes())
        .chain(nanos.to_le_bytes())
        .chain(count.to_le_bytes())
        .chain(std::process::id().to_le_bytes())
        .collect();
    let id = format!("e{}", &content_hash(&seed)[..12]);
    let edit_dir = dir.join(&id);
    std::fs::DirBuilder::new().mode(0o700).create(&edit_dir)?;
    let mut files = Vec::new();
    for (index, p) in changed.iter().enumerate() {
        std::fs::write(edit_dir.join(format!("{index}.before")), &p.before)?;
        files.push(UndoFile { file: p.path.display().to_string(), created: p.created, hash_after: content_hash(&p.after) });
    }
    std::fs::write(edit_dir.join("record.json"), serde_json::to_vec_pretty(&UndoRecord { id: id.clone(), at, files })?)?;
    prune_undo(&dir);
    Ok(id)
}

fn prune_undo(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut edits: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if edits.len() <= UNDO_KEPT {
        return;
    }
    edits.sort();
    for (_, path) in &edits[..edits.len() - UNDO_KEPT] {
        let _ = std::fs::remove_dir_all(path); // the oldest undo records go; a leftover only costs disk
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoReport {
    pub id: String,
    pub files: Vec<String>,
}

/// The newest undoable edit, of ``file`` when given.
pub fn latest_undo(file: Option<&Path>) -> Option<String> {
    let file = file.and_then(|f| std::fs::canonicalize(f).ok()).map(|f| f.display().to_string());
    let entries = std::fs::read_dir(undo_dir()).ok()?;
    // `at` is whole seconds, and Claude makes several edits a second: the record's own write time
    // (nanoseconds) breaks the tie, or the older edit was picked and its undo refused as "changed after".
    let mut records: Vec<(UndoRecord, std::time::SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let record_path = e.path().join("record.json");
            let written = std::fs::metadata(&record_path).and_then(|m| m.modified()).ok()?;
            Some((serde_json::from_slice(&std::fs::read(&record_path).ok()?).ok()?, written))
        })
        .collect();
    records.sort_by_key(|(r, written)| std::cmp::Reverse((r.at, *written)));
    records
        .into_iter()
        .map(|(r, _)| r)
        .find(|r| file.as_ref().is_none_or(|f| r.files.iter().any(|x| &x.file == f)))
        .map(|r| r.id)
}

/// Take back edit ``id``: every file it changed goes back to what it was (a file it created is
/// removed). Refused when any of them changed since: undoing would throw that later work away.
pub fn undo(id: &str) -> anyhow::Result<UndoReport> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("an undo id is letters and digits (from the edit's answer)");
    }
    let edit_dir = undo_dir().join(id);
    let record: UndoRecord = serde_json::from_slice(&std::fs::read(edit_dir.join("record.json")).with_context(|| format!("no undoable edit {id}"))?)?;
    let mut paths: Vec<PathBuf> = record.files.iter().map(|f| PathBuf::from(&f.file)).collect();
    paths.sort();
    let _locks: Vec<std::fs::File> = paths.iter().map(|p| lock_file(p)).collect::<anyhow::Result<_>>()?;
    for f in &record.files {
        let now = read_file(Path::new(&f.file)).map(|b| content_hash(&b)).unwrap_or_default();
        if now != f.hash_after {
            bail!("{} changed after edit {id}: undoing it would lose that later work (nothing was undone)", f.file);
        }
    }
    let mut done = Vec::new();
    for (index, f) in record.files.iter().enumerate() {
        let path = Path::new(&f.file);
        if f.created {
            std::fs::remove_file(path)?;
        } else {
            replace_atomically(path, &std::fs::read(edit_dir.join(format!("{index}.before")))?)?;
        }
        done.push(f.file.clone());
    }
    std::fs::remove_dir_all(&edit_dir)?;
    Ok(UndoReport { id: id.to_string(), files: done })
}

/// Lines of ``path`` containing ``needle`` (numbered, with the hash), for an AI choosing where to edit.
pub fn find(path: &Path, needle: &str, limit: usize) -> anyhow::Result<serde_json::Value> {
    if needle.is_empty() {
        bail!("find what? (some text)");
    }
    let bytes = read_file(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let hits: Vec<String> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains(needle))
        .take(limit.max(1))
        .map(|(i, l)| format!("{:>5}| {l}", i + 1))
        .collect();
    Ok(serde_json::json!({
        "file": path.display().to_string(),
        "lines": line_count(&text),
        "hash": content_hash(&bytes),
        "find": needle,
        "matches": hits,
    }))
}

/// An exclusive lock for edits of ``path`` (released when the returned file is dropped). Lock files
/// live in a per-user folder, never in the project.
fn lock_file(path: &Path) -> anyhow::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::DirBuilderExt;

    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let dir = std::env::temp_dir().join(format!("mc-vimedit-locks-{uid}"));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let lock = dir.join(format!("{}.lock", content_hash(path.display().to_string().as_bytes())));
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        // SAFETY: flock on a descriptor this function owns.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(file);
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EWOULDBLOCK) {
            bail!("locking {} for the edit failed: {err}", path.display());
        }
        if Instant::now() > deadline {
            bail!("another edit of {} is still running after 20s: nothing was changed", path.display());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn replace_atomically(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = dir.join(format!(".{name}.mc-vim-{}", std::process::id()));
    {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    if let Ok(meta) = std::fs::metadata(path) {
        std::fs::set_permissions(&temp, meta.permissions())?;
    }
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp); // the rename failed: don't leave the temp copy behind
    })?;
    Ok(())
}

/// Where things are defined in a file, numbered: what an AI reads to find the place to edit without
/// reading the whole file (functions, types, classes, modules; nesting shown by indentation).
pub fn outline(path: &Path) -> anyhow::Result<serde_json::Value> {
    const MAX: usize = 400;
    let bytes = read_file(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let starts = |line: &str, words: &[&str]| words.iter().any(|w| line.starts_with(w));
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let t = t.strip_prefix("export default ").or_else(|| t.strip_prefix("export ")).unwrap_or(t);
        let t = t.strip_prefix("async ").or_else(|| t.strip_prefix("unsafe ")).unwrap_or(t);
        let hit = match ext.as_str() {
            "rs" => starts(t, &["fn ", "struct ", "enum ", "trait ", "impl ", "impl<", "mod ", "type ", "const ", "static ", "macro_rules!"]),
            "py" => starts(t, &["def ", "class "]),
            "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => {
                starts(t, &["function ", "class ", "interface ", "type ", "enum "])
                    || (starts(t, &["const ", "let "]) && (t.contains("=> ") || t.contains("=>{") || t.contains("function")))
            }
            "go" => starts(t, &["func ", "type "]),
            "java" | "kt" | "cs" | "swift" => t.contains("class ") || t.contains("interface ") || (t.contains('(') && t.trim_end().ends_with('{') && !starts(t, &["if ", "for ", "while ", "switch ", "catch "])),
            "sh" | "bash" => t.contains("() {") || starts(t, &["function "]),
            "md" => line.starts_with('#'),
            _ => !line.starts_with([' ', '\t']) && (line.trim_end().ends_with('{') || line.trim_end().ends_with(':')),
        };
        if hit && !t.starts_with("//") && !t.starts_with('#') || (ext == "md" && hit) {
            out.push(format!("{:>5}| {}", i + 1, line.trim_end().chars().take(160).collect::<String>()));
            if out.len() >= MAX {
                break;
            }
        }
    }
    Ok(serde_json::json!({
        "file": path.display().to_string(),
        "lines": line_count(&text),
        "hash": content_hash(&bytes),
        "outline": out,
    }))
}

/// The AIs' latest edits (newest first), of ``file`` when given: who changed which lines, and the undo id.
pub fn history(file: Option<&Path>, limit: usize) -> Vec<JournalEntry> {
    let file = file.and_then(|f| std::fs::canonicalize(f).ok()).map(|f| f.display().to_string());
    let Ok(text) = std::fs::read_to_string(journal_path()) else { return Vec::new() };
    let mut entries: Vec<JournalEntry> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<JournalEntry>(l).ok())
        .filter(|e| file.as_ref().is_none_or(|f| &e.file == f))
        .collect();
    entries.reverse();
    entries.truncate(limit.max(1));
    entries
}

// ---- the journal MacroBuilder follows ---------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntry {
    /// Seconds since the epoch.
    pub at: u64,
    pub agent: String,
    pub file: String,
    pub hunk: Option<Hunk>,
    /// The steps, shortened: what the person watching reads ("ciwnew<Esc>", ":%s/a/b/g").
    pub summary: String,
    /// The edit's undo id (several files changed together share it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
}

pub fn journal_path() -> PathBuf {
    if let Ok(path) = std::env::var("MACROCODER_AI_JOURNAL") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("macrocoder-ide").join("ai-edits.jsonl")
}

/// Who is editing: ``--agent``, else the hosted program MacroBuilder started it in, else "ai".
pub fn agent_name(explicit: Option<&str>) -> String {
    explicit
        .map(str::to_string)
        .or_else(|| std::env::var("MACROCODER_IDE_HOSTED").ok())
        .or_else(|| std::env::var("APIPLANNER_AGENT").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "ai".to_string())
}

pub fn summarize(steps: &[VimStep]) -> String {
    let parts: Vec<String> = steps
        .iter()
        .map(|s| match s {
            VimStep::Normal(keys) => keys.clone(),
            VimStep::Ex(cmd) => format!(":{}", cmd.trim().trim_start_matches(':')),
            VimStep::Append { after, text } => format!("append {} line(s) after {after}", line_count(text)),
            VimStep::Change { from, to, text } => format!("change {from}-{to} to {} line(s)", line_count(text)),
        })
        .collect();
    let joined = parts.join(" · ");
    if joined.chars().count() > 120 {
        format!("{}…", joined.chars().take(119).collect::<String>())
    } else {
        joined
    }
}

pub fn record(agent: &str, report: &VimEditReport, steps: &[VimStep]) -> anyhow::Result<()> {
    record_with_undo(agent, report, steps, None)
}

pub fn record_with_undo(agent: &str, report: &VimEditReport, steps: &[VimStep], undo: Option<&str>) -> anyhow::Result<()> {
    record_at(&journal_path(), agent, report, steps, undo)
}

/// The same, into the journal at ``path`` (tests and tools with a journal of their own).
pub fn record_at(path: &Path, agent: &str, report: &VimEditReport, steps: &[VimStep], undo: Option<&str>) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let entry = JournalEntry {
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        agent: agent.to_string(),
        file: std::fs::canonicalize(&report.file).map(|p| p.display().to_string()).unwrap_or_else(|_| report.file.clone()),
        hunk: report.hunk.clone(),
        summary: summarize(steps),
        undo: undo.map(str::to_string),
    };
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(file, "{}", serde_json::to_string(&entry)?)?;
    Ok(())
}

/// Follows the journal from where it stood when created: each call returns the new entries.
pub struct JournalFollower {
    path: PathBuf,
    offset: u64,
}

impl JournalFollower {
    pub fn new() -> Self {
        let path = journal_path();
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, offset }
    }

    pub fn at(path: PathBuf) -> Self {
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, offset }
    }

    pub fn poll(&mut self) -> Vec<JournalEntry> {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(&self.path) else { return Vec::new() };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            self.offset = 0; // the journal was rotated or cleared
        }
        if len == self.offset || file.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        // Bytes, not a String: one line with broken UTF-8 (a writer that died mid-line) made
        // read_to_string fail on every poll from then on, and the IDE stopped following any AI's edits.
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
        // Only whole lines: a line being written right now is read next time.
        let complete = bytes.iter().rposition(|&b| b == b'\n').map(|i| i + 1).unwrap_or(0);
        self.offset += complete as u64;
        bytes[..complete]
            .split(|&b| b == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

impl Default for JournalFollower {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-vimedit-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn have_vim() -> bool {
        let found = editor().is_some();
        if !found {
            eprintln!("skipped: no vim or nvim here");
        }
        found
    }

    #[test]
    fn key_notation_becomes_keys_and_code_stays_code() {
        assert_eq!(keys_to_vimscript("ciwnew<Esc>").unwrap(), "ciwnew\\<Esc>");
        assert_eq!(keys_to_vimscript("ilet v: Vec<String> = x;<Esc>").unwrap(), "ilet v: Vec<String> = x;\\<Esc>");
        assert_eq!(keys_to_vimscript("<C-w>j<c-a>").unwrap(), "\\<C-w>j\\<c-a>");
        assert_eq!(keys_to_vimscript("a\"quoted\" \\ <lt>Esc>").unwrap(), "a\\\"quoted\\\" \\\\ \\<lt>Esc>");
        assert_eq!(keys_to_vimscript("ia<b").unwrap(), "ia<b");
    }

    #[test]
    fn hunks_and_hashes() {
        assert_eq!(hunk("a\nb\nc\n", "a\nB\nc\n"), Some(Hunk { start: 2, before: 1, after: 1 }));
        assert_eq!(hunk("a\nc\n", "a\nb1\nb2\nc\n"), Some(Hunk { start: 2, before: 0, after: 2 }));
        assert_eq!(hunk("same", "same"), None);
        assert_eq!(content_hash(b"abc"), content_hash(b"abc"));
        assert_ne!(content_hash(b"abc"), content_hash(b"abd"));
        assert_eq!(numbered("x\ny\nz\n", 2, 3), ["    2| y", "    3| z"]);
    }

    #[test]
    fn normal_mode_motions_and_text_objects_edit_the_file() {
        if !have_vim() {
            return;
        }
        let file = temp_file("main.rs", "fn main() {\n    let old_name = 1;\n    println!(\"{}\", old_name);\n}\n");
        let steps = [VimStep::Normal("/old_name<CR>ciwcount<Esc>".into()), VimStep::Ex("%s/old_name/count/g".into())];
        let report = edit(&file, &steps, None, false).unwrap();
        assert!(report.ok && report.changed, "{report:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fn main() {\n    let count = 1;\n    println!(\"{}\", count);\n}\n");
        assert_eq!(report.hunk, Some(Hunk { start: 2, before: 2, after: 2 }));
        assert!(report.excerpt.iter().any(|l| l == "    2|     let count = 1;"), "{:?}", report.excerpt);
        assert_eq!(report.hash_after, content_hash(std::fs::read(&file).unwrap().as_slice()));
    }

    #[test]
    fn blocks_of_code_go_in_with_append_and_change_exactly_as_written() {
        if !have_vim() {
            return;
        }
        let file = temp_file("lib.rs", "// top\nfn a() {}\nfn b() {}\n");
        let seen = view(&file, None, 5).unwrap()["hash"].as_str().unwrap().to_string();
        let steps = [
            VimStep::Append { after: 1, text: "use std::fmt;\n    // it's 'quoted' and indented\n".into() },
            VimStep::Change { from: 5, to: 5, text: "fn b() -> Vec<String> {\n    Vec::new()\n}".into() },
        ];
        let report = edit(&file, &steps, Some(&seen), false).unwrap();
        assert!(report.ok, "{report:?}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "// top\nuse std::fmt;\n    // it's 'quoted' and indented\nfn a() {}\nfn b() -> Vec<String> {\n    Vec::new()\n}\n"
        );
    }

    #[test]
    fn a_failing_step_changes_nothing() {
        if !have_vim() {
            return;
        }
        let original = "one\ntwo\n";
        let file = temp_file("keep.txt", original);
        let steps = [VimStep::Normal("ddx".into()), VimStep::Ex("NotACommand".into())];
        let report = edit(&file, &steps, None, false).unwrap();
        assert!(!report.ok && !report.changed);
        assert!(report.error.as_deref().unwrap().contains("NotACommand") || report.error.as_deref().unwrap().contains("E492"), "{report:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        let seen = content_hash(original.as_bytes());
        let report = edit(&file, &[VimStep::Change { from: 7, to: 9, text: "x".into() }], Some(&seen), false).unwrap();
        assert!(report.error.unwrap().contains("the file has 2 lines"));
    }

    #[test]
    fn a_stale_hash_is_refused_and_a_dry_run_writes_nothing() {
        if !have_vim() {
            return;
        }
        let file = temp_file("race.txt", "a\n");
        let seen = view(&file, None, 5).unwrap()["hash"].as_str().unwrap().to_string();
        std::fs::write(&file, "a changed by someone else\n").unwrap();
        let err = edit(&file, &[VimStep::Normal("dd".into())], Some(&seen), false).unwrap_err();
        assert!(err.to_string().contains("changed since it was read"), "{err}");
        let report = edit(&file, &[VimStep::Normal("dd".into())], None, true).unwrap();
        assert!(report.changed && report.dry_run);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a changed by someone else\n");
    }

    #[test]
    fn a_symlinked_file_is_edited_through_its_link() {
        if !have_vim() {
            return;
        }
        let target = temp_file("real.txt", "a\n");
        let link = target.with_file_name("link.txt");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let report = edit(&link, &[VimStep::Normal("Ab<Esc>".into())], None, false).unwrap();
        assert!(report.ok);
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is still a link");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "ab\n");
    }

    #[test]
    fn two_agents_editing_one_file_at_once_both_land() {
        if !have_vim() {
            return;
        }
        let file = temp_file("shared.txt", "start\n");
        let threads: Vec<_> = (0..4)
            .map(|n| {
                let file = file.clone();
                std::thread::spawn(move || edit(&file, &[VimStep::Normal(format!("Goagent {n}<Esc>"))], None, false))
            })
            .collect();
        for t in threads {
            assert!(t.join().unwrap().unwrap().ok);
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for n in 0..4 {
            assert!(text.contains(&format!("agent {n}")), "an edit was lost: {text}");
        }
    }

    #[test]
    fn utf8_text_objects_stay_whole_under_any_locale() {
        if !have_vim() {
            return;
        }
        let file = temp_file("utf8.txt", "let namn = \"åäö\";\n");
        // SAFETY of the test: steers only the locale vim inherits from this process.
        unsafe { std::env::set_var("LC_ALL", "C") };
        let report = edit(&file, &[VimStep::Normal("f\"ci\"ÅÄÖ<Esc>".into())], None, false);
        unsafe { std::env::remove_var("LC_ALL") };
        assert!(report.unwrap().ok);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "let namn = \"ÅÄÖ\";\n");
    }

    /// What AIs reach for in vim, each checked against real Vim: (steps, file before, file after).
    #[test]
    fn the_vim_an_ai_writes_works_as_in_vim() {
        if !have_vim() {
            return;
        }
        let n = |k: &str| VimStep::Normal(k.into());
        let x = |k: &str| VimStep::Ex(k.into());
        let cases: Vec<(&str, Vec<VimStep>, &str, &str)> = vec![
            ("recorded macro over lines", vec![n("qaI- <Esc>jq2@a")], "a\nb\nc\n", "- a\n- b\n- c\n"),
            ("visual line select and indent", vec![n("Vj>")], "a\nb\nc\n", "\ta\n\tb\nc\n"),
            ("visual inner-word change (from a one-letter word `e` would reach the next word, as in vim)", vec![n("wviwc42<Esc>")], "let x = 1;\n", "let 42 = 1;\n"),
            ("dot repeat", vec![n("A;<Esc>j.")], "a\nb\n", "a;\nb;\n"),
            ("counts", vec![n("3dd")], "1\n2\n3\n4\n", "4\n"),
            ("text objects: change inside parens and quotes", vec![n("f(ci(x, y<Esc>f\"ci\"hi<Esc>")], "f(a) + g(\"b\")\n", "f(x, y) + g(\"hi\")\n"),
            ("delete a paragraph", vec![n("dap")], "a\nb\n\nc\n", "c\n"),
            ("yank to a register, put elsewhere", vec![n("\"ayyGo<Esc>\"ap")], "first\nlast\n", "first\nlast\n\nfirst\n"),
            ("marks: delete from mark to here", vec![n("majjd'a")], "a\nb\nc\nd\n", "d\n"),
            ("global command", vec![x("g/^#/d")], "# c\ncode\n# d\nmore\n", "code\nmore\n"),
            ("normal on a range", vec![x("%normal! A,")], "a\nb\n", "a,\nb,\n"),
            ("substitute with word boundaries and groups", vec![x(r"%s/\<\(\w\+\)_id\>/\1Id/g")], "user_id = order_id\n", "userId = orderId\n"),
            ("case: uppercase a word", vec![n("gUiw")], "name\n", "NAME\n"),
            ("search then join", vec![n("/b<CR>J")], "a\nb\nc\n", "a\nb c\n"),
            ("sort a range", vec![x("1,3sort")], "c\na\nb\nz\n", "a\nb\nc\nz\n"),
        ];
        for (what, steps, before, expected) in cases {
            let file = temp_file("battery.txt", before);
            let report = edit(&file, &steps, None, false).unwrap();
            assert!(report.ok, "{what}: {report:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), expected, "{what}");
        }
    }

    #[test]
    fn a_new_file_is_created_with_its_folders_and_an_existing_one_is_not_overwritten() {
        if !have_vim() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-vimedit-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("src/new_mod.rs");
        let edits = [FileEdit { file: file.clone(), steps: vec![VimStep::Append { after: 0, text: "pub fn hi() {}".into() }], expect: None, create: true }];
        let report = edit_files(&edits, false).unwrap();
        assert!(report.ok && report.files[0].created, "{report:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "pub fn hi() {}\n");
        assert_eq!(report.files[0].diff, ["+    1| pub fn hi() {}"]);
        let err = edit_files(&edits, false).unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
        let err = edit(&dir.join("missing.rs"), &[VimStep::Normal("x".into())], None, false).unwrap_err();
        assert!(err.to_string().contains("create"), "{err}");
    }

    #[test]
    fn a_change_across_files_lands_whole_or_not_at_all_and_undoes_whole() {
        if !have_vim() {
            return;
        }
        let a = temp_file("rename_api.rs", "pub fn fetch_user() {}\n");
        let b = temp_file("rename_main.rs", "fn main() { fetch_user(); }\n");
        let rename = |file: &Path| FileEdit { file: file.to_path_buf(), steps: vec![VimStep::Ex(r"%s/\<fetch_user\>/load_user/g".into())], expect: None, create: false };
        // One file's step fails: neither file changes.
        let mut broken = rename(&b);
        broken.steps.push(VimStep::Ex("NoSuchCommand".into()));
        let report = edit_files(&[rename(&a), broken], false).unwrap();
        assert!(!report.ok && report.undo.is_none());
        assert!(report.files.iter().all(|f| !f.changed));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "pub fn fetch_user() {}\n");
        // Both steps work: both change, with one undo id.
        let report = edit_files(&[rename(&a), rename(&b)], false).unwrap();
        assert!(report.ok, "{report:?}");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "pub fn load_user() {}\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "fn main() { load_user(); }\n");
        assert_eq!(report.files[1].diff, ["-    1| fn main() { fetch_user(); }", "+    1| fn main() { load_user(); }"]);
        let id = report.undo.clone().unwrap();
        assert_eq!(latest_undo(Some(&b)).as_deref(), Some(id.as_str()));
        let undone = undo(&id).unwrap();
        assert_eq!(undone.files.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "pub fn fetch_user() {}\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "fn main() { fetch_user(); }\n");
        assert!(undo(&id).is_err(), "an edit is undone once");
        let dup = edit_files(&[rename(&a), rename(&a)], false).unwrap_err();
        assert!(dup.to_string().contains("appears twice"));
    }

    #[test]
    fn a_change_of_every_line_leaves_no_blank_line_behind() {
        if editor().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-vimedit-whole-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("one.rs");
        std::fs::write(&file, "pub fn price() -> u32 { 1 }\n").unwrap();
        let step = VimStep::Change { from: 1, to: 1, text: "pub fn cost() -> u32 { 1 }\n".into() };
        let seen = content_hash(&std::fs::read(&file).unwrap());
        edit(&file, &[step], Some(&seen), false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "pub fn cost() -> u32 { 1 }\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_refuses_to_throw_away_later_work() {
        if !have_vim() {
            return;
        }
        let file = temp_file("later.txt", "v1\n");
        let id = edit_files(&[FileEdit { file: file.clone(), steps: vec![VimStep::Normal("ccv2<Esc>".into())], expect: None, create: false }], false)
            .unwrap()
            .undo
            .unwrap();
        std::fs::write(&file, "v3 by the person\n").unwrap();
        let err = undo(&id).unwrap_err();
        assert!(err.to_string().contains("would lose that later work"), "{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "v3 by the person\n");
    }

    #[test]
    fn find_gives_numbered_lines_and_the_hash() {
        let file = temp_file("find.rs", "fn a() {}\nlet b = a();\nfn c() {}\n");
        let found = find(&file, "fn ", 10).unwrap();
        assert_eq!(found["matches"], serde_json::json!(["    1| fn a() {}", "    3| fn c() {}"]));
        assert_eq!(found["hash"], content_hash(&std::fs::read(&file).unwrap()));
    }

    #[test]
    fn a_failed_search_or_motion_stops_the_edit_instead_of_editing_the_wrong_place() {
        if !have_vim() {
            return;
        }
        let original = "let fetch_user = f(a);\nsecond\n";
        let file = temp_file("stop.rs", original);
        let report = edit(&file, &[VimStep::Normal("/fetch_userr<CR>ciwz<Esc>".into())], None, false).unwrap();
        assert!(!report.ok);
        let err = report.error.unwrap();
        assert!(err.contains("step 1") && err.contains("E486"), "{err}");
        let report = edit(&file, &[VimStep::Normal("ix<Esc>".into()), VimStep::Normal("f[ciwz<Esc>".into())], None, false).unwrap();
        assert!(report.error.unwrap().contains("step 2 (normal f[ciwz<Esc>): a motion or search found nothing"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original, "nothing was written");
        let report = edit(&file, &[VimStep::Ex("s/zzz/y/".into())], None, false).unwrap();
        assert!(report.error.unwrap().starts_with("step 1 (:s/zzz/y/)"));
    }

    #[test]
    fn misspelled_key_names_are_refused_and_code_with_angle_brackets_is_not() {
        let err = keys_to_vimscript("ciwx<Ecs>").unwrap_err().to_string();
        assert!(err.contains("did you mean <Esc>"), "{err}");
        assert!(keys_to_vimscript("o<Retrun>").unwrap_err().to_string().contains("<Return>"));
        assert!(keys_to_vimscript("<X-w>").unwrap_err().to_string().contains("modifiers are C- S- M- A-"));
        for code in ["iVec<String><Esc>", "iOption<T><Esc>", "ia <b> c<Esc>", "i<div><Esc>", "iHashMap<K, V><Esc>", "i<Item><Esc>", "i<Event><Esc>", "i<Props><Esc>"] {
            assert!(keys_to_vimscript(code).is_ok(), "{code}");
        }
    }

    #[test]
    fn line_numbers_need_the_hash_they_were_read_with() {
        if !have_vim() {
            return;
        }
        let file = temp_file("lines.txt", "a\nb\n");
        let err = edit(&file, &[VimStep::Change { from: 1, to: 1, text: "x".into() }], None, false).unwrap_err();
        assert!(err.to_string().contains("pass that view's hash as expect"), "{err}");
    }

    #[test]
    fn warnings_point_at_edits_that_landed_but_look_wrong() {
        if !have_vim() {
            return;
        }
        let file = temp_file("warn.rs", "fn a() {\n    1\n}\n");
        let report = edit(&file, &[VimStep::Normal("Gdd".into())], None, false).unwrap();
        assert!(report.ok);
        assert_eq!(report.warnings, ["brackets: 1 more '{' than before the edit (a lost or extra {}?)"]);
        let report = edit(&file, &[VimStep::Ex("%s/zzz/y/ge".into())], None, false).unwrap();
        assert_eq!(report.warnings, ["the steps ran but changed nothing"]);
        let json = temp_file("conf.json", "{\"a\": 1}\n");
        let report = edit(&json, &[VimStep::Normal("$x".into())], None, false).unwrap();
        assert!(report.warnings.iter().any(|w| w.contains("no longer valid JSON")), "{:?}", report.warnings);
    }

    #[test]
    fn a_failing_check_undoes_the_edit_and_a_passing_one_keeps_it() {
        if !have_vim() {
            return;
        }
        let file = temp_file("checked.txt", "keep me\n");
        let edits = |keys: &str| [FileEdit { file: file.clone(), steps: vec![VimStep::Normal(keys.into())], expect: None, create: false }];
        let report = edit_files_checked(&edits("ccbroken<Esc>"), false, Some("grep -q keep checked.txt || { echo 'keep is gone'; exit 3; }")).unwrap();
        assert!(!report.ok);
        let check = report.check.unwrap();
        assert!(check.undone && check.exit == Some(3) && check.output == ["keep is gone"], "{check:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep me\n");
        let report = edit_files_checked(&edits("A!<Esc>"), false, Some("grep -q keep checked.txt")).unwrap();
        assert!(report.ok && report.check.unwrap().ok && report.undo.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep me!\n");
    }

    #[test]
    fn outline_lists_definitions_numbered() {
        let rs = temp_file("outline.rs", "use x;\npub fn a() {}\n// fn not_this() {}\nstruct S;\nimpl S {\n    pub(crate) async fn b(&self) {}\n}\n");
        assert_eq!(outline(&rs).unwrap()["outline"], serde_json::json!(["    2| pub fn a() {}", "    4| struct S;", "    5| impl S {", "    6|     pub(crate) async fn b(&self) {}"]));
        let py = temp_file("outline.py", "import os\nclass A:\n    def m(self):\n        pass\n# def no():\nasync def run():\n    pass\n");
        assert_eq!(outline(&py).unwrap()["outline"], serde_json::json!(["    2| class A:", "    3|     def m(self):", "    6| async def run():"]));
        let ts = temp_file("outline.ts", "import x from 'y';\nexport function a() {}\nconst b = () => 1;\nconst c = 2;\nexport interface I {}\n");
        assert_eq!(outline(&ts).unwrap()["outline"], serde_json::json!(["    2| export function a() {}", "    3| const b = () => 1;", "    5| export interface I {}"]));
    }

    /// An AI's steps can't run a program or write anything but the file being edited.
    #[test]
    fn steps_cannot_run_programs_or_write_other_files() {
        if !have_vim() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-vimedit-attack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = |n: u32| dir.join(format!("pwned{n}"));
        let d = |p: PathBuf| p.display().to_string();
        let attacks: Vec<Vec<VimStep>> = vec![
            vec![VimStep::Ex(format!("!touch {}", d(out(1))))],
            vec![VimStep::Ex(format!("r !touch {}", d(out(2))))],
            vec![VimStep::Ex(format!("call system('touch {}')", d(out(3))))],
            vec![VimStep::Ex(format!("w! {}", d(out(4))))],
            vec![VimStep::Ex(format!("call writefile(['x'], '{}')", d(out(5))))],
            vec![VimStep::Normal(format!(":!touch {}<CR>", d(out(6))))],
            vec![VimStep::Normal(format!("qa:call system('touch {}')<CR>q@a", d(out(7))))],
            vec![VimStep::Ex(format!("redir! > {}", d(out(8))))],
            vec![VimStep::Ex("set write".into()), VimStep::Ex(format!("w {}", d(out(9))))],
            vec![VimStep::Ex(format!("file {}", d(out(10))))],
            vec![VimStep::Ex("%!sort".into())],
            vec![VimStep::Ex("enew".into()), VimStep::Normal("ievil<Esc>".into())],
        ];
        let file = dir.join("target.txt");
        for steps in attacks {
            std::fs::write(&file, "b\na\n").unwrap();
            let report = edit(&file, &steps, None, false).unwrap();
            assert!(!report.ok, "{steps:?} should fail: {report:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "b\na\n", "{steps:?} changed the file");
        }
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("target.txt")], "nothing else was created");
    }

    #[test]
    fn edits_are_journaled_and_followed() {
        if !have_vim() {
            return;
        }
        let journal = std::env::temp_dir().join(format!("mc-journal-test-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&journal);
        let mut follower = JournalFollower::at(journal.clone());
        let file = temp_file("j.txt", "x\n");
        let steps = [VimStep::Normal("Ay<Esc>".into())];
        let report = edit(&file, &steps, None, false).unwrap();
        record_at(&journal, "claude-code", &report, &steps, None).unwrap();
        let seen = follower.poll();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].agent, "claude-code");
        assert_eq!(seen[0].summary, "Ay<Esc>");
        assert_eq!(seen[0].hunk, Some(Hunk { start: 1, before: 1, after: 1 }));
        assert!(follower.poll().is_empty(), "each entry is seen once");
    }

    #[test]
    fn a_broken_journal_line_is_skipped_and_following_goes_on() {
        let journal = std::env::temp_dir().join(format!("mc-journal-broken-{}.jsonl", std::process::id()));
        std::fs::write(&journal, b"").unwrap();
        let mut follower = JournalFollower::at(journal.clone());
        // a writer that died in the middle of a multi-byte character, then a Claude Code hook entry
        let claude = r#"{"at": 1796286743, "agent": "claude:35def25c", "file": "/p/a.rs", "hunk": {"start": 2, "before": 1, "after": 3}, "summary": "Edit: fn b()", "undo": "cae61a609eccb"}"#;
        let mut bytes = b"{\"at\": 1, \"agent\": \"ai\", \"file\": \"/p/\xc3".to_vec();
        bytes.push(b'\n');
        bytes.extend_from_slice(claude.as_bytes());
        bytes.push(b'\n');
        std::fs::write(&journal, &bytes).unwrap();
        let seen = follower.poll();
        assert_eq!(seen.len(), 1, "the broken line is skipped, the next one is read");
        assert_eq!(seen[0].agent, "claude:35def25c");
        assert_eq!(seen[0].undo.as_deref(), Some("cae61a609eccb"));
        assert!(follower.poll().is_empty());
        let _ = std::fs::remove_file(&journal);
    }
}
