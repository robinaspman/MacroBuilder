//! Other IDEs inside MacroBuilder: the workbench side of mc-host.
//!
//! * `Ctrl-\` from the editor shows the hosted IDEs (a shell when none runs yet) and gives them the
//!   keyboard. Inside, every key goes to the hosted program, except `Ctrl-\` and one more key:
//!   `n` (or Esc) back to MacroBuilder · `]` `[` next/previous · `1`–`9` that one · `t` tabs or
//!   tiled · `x` close it · `p` the command palette · `Ctrl-\` sends a literal Ctrl-\ · `q` quits.
//! * The command palette has a "Host: …" command for every editor, agent and tool installed here
//!   (Neovim, Vim, Helix, Kakoune, Micro, Emacs, nano, OpenCode, Claude Code, Codex, Gemini CLI,
//!   Aider, lazygit) and an "Open in …" command for each graphical IDE (VS Code, Cursor, Windsurf,
//!   Kiro, Zed). Editors open the file being edited, at the cursor's line; agents and tools open the
//!   project folder.
//! * The file is saved before another editor opens it, and when a hosted editor exits, or the
//!   keyboard comes back, every open file changed on disk is reloaded (unless it has unsaved edits
//!   here: then the output says so and nothing is overwritten).

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use mc_commands::{Command, CommandRegistry};
use mc_editor::Buffer;
use mc_host::{HostKind, HostLayout};

use crate::layout::{FocusedPart, WorkbenchLayout};
use crate::safe_io::{read_text_bounded, MAX_TEXT_PREVIEW_BYTES};

pub const HOST_PREFIX: &str = "macrocoder.host.";
pub const OPEN_PREFIX: &str = "macrocoder.open.";

fn say(wb: &mut WorkbenchLayout, line: String) {
    wb.panel.output_lines.push(line);
}

impl WorkbenchLayout {
    /// The file being edited and the cursor's line (1-based), when it is a file on disk.
    pub fn active_file_and_line(&self) -> Option<(PathBuf, usize)> {
        let buf = self.editor_area.active_buffer()?;
        let path = buf.path.clone()?;
        let line = buf.doc.char_to_line(buf.selection.primary().cursor().min(buf.doc.len_chars())) + 1;
        Some((path, line))
    }

    /// Start a program inside MacroBuilder (an editor opens the current file at the cursor's line)
    /// and give it the keyboard.
    pub fn open_host(&mut self, program: &str) -> anyhow::Result<String> {
        let entry = mc_host::find(program).ok_or_else(|| anyhow::anyhow!("no program {program:?} to host"))?;
        if entry.kind == HostKind::Gui {
            return self.open_in_gui(program);
        }
        let mut target = None;
        if entry.kind == HostKind::Editor {
            if self.editor_area.active_buffer().is_some_and(|b| b.modified && b.path.is_some()) {
                self.save_active_buffer()?; // the other editor must see what is on screen here
            }
            target = self.active_file_and_line();
        }
        let cwd = std::env::current_dir().ok();
        let inner = self.editor_rect;
        // Tabs take a row, the frame two rows and two columns.
        let rows = inner.height.saturating_sub(3).max(5);
        let cols = inner.width.saturating_sub(2).max(20);
        let file = target.as_ref().map(|(p, _)| p.as_path());
        let line = target.as_ref().map(|(_, l)| *l);
        self.hosts.open(entry.id, file, line, cwd.as_deref(), rows, cols)?;
        self.focus_hosts();
        Ok(match target {
            Some((path, line)) => format!("{} hosted on {}:{line}", entry.name, path.display()),
            None => format!("{} hosted", entry.name),
        })
    }

    /// Open the current file at the cursor's line in a graphical IDE (it gets its own window).
    pub fn open_in_gui(&mut self, program: &str) -> anyhow::Result<String> {
        let entry = mc_host::find(program).ok_or_else(|| anyhow::anyhow!("no IDE {program:?}"))?;
        if self.editor_area.active_buffer().is_some_and(|b| b.modified && b.path.is_some()) {
            self.save_active_buffer()?;
        }
        let target = self.active_file_and_line();
        let cwd = std::env::current_dir().ok();
        mc_host::catalog::open_external(
            entry,
            target.as_ref().map(|(p, _)| p.as_path()),
            target.as_ref().map(|(_, l)| *l),
            cwd.as_deref(),
        )?;
        Ok(match target {
            Some((path, line)) => format!("{} opened {}:{line}", entry.name, path.display()),
            None => format!("{} opened the project", entry.name),
        })
    }

    /// Show the hosted IDEs and give them the keyboard (a shell first, when none runs).
    pub fn focus_hosts(&mut self) {
        if self.hosts.is_empty() {
            match self.open_host("shell") {
                Ok(_) => {}
                Err(err) => {
                    say(self, format!("[hosts] couldn't start a shell: {err}"));
                    return;
                }
            }
        }
        self.host_view = true;
        self.focused = FocusedPart::Host;
    }

    /// The keyboard back to MacroBuilder's editor; files the hosted editors changed are reloaded.
    pub fn leave_hosts(&mut self) {
        self.host_view = false;
        self.focused = FocusedPart::Editor;
        for line in self.reload_changed_files() {
            say(self, line);
        }
    }

    /// Open files whose text on disk differs from the buffer's, reloaded (a buffer with unsaved
    /// edits here is left alone, and said so).
    pub fn reload_changed_files(&mut self) -> Vec<String> {
        let mut said = Vec::new();
        for tab in &mut self.editor_area.tabs {
            let Some(path) = tab.path.clone() else { continue };
            let Ok(on_disk) = read_text_bounded(&path, MAX_TEXT_PREVIEW_BYTES) else { continue };
            if on_disk == tab.buffer.text() {
                continue;
            }
            if tab.buffer.modified {
                said.push(format!("[hosts] {} changed on disk, but has unsaved edits here: kept", path.display()));
                continue;
            }
            tab.buffer = Buffer::from_file(path.clone(), &on_disk);
            said.push(format!("[hosts] reloaded {} (changed by a hosted IDE)", path.display()));
        }
        said
    }

    /// Hosted programs that exited: their files are reloaded; the panes stay until closed (so their
    /// last screen and exit code can be read).
    pub fn settle_hosts(&mut self) {
        if !self.hosts.take_finished_files().is_empty() {
            for line in self.reload_changed_files() {
                say(self, line);
            }
        }
    }
}

/// What a key did while the hosted IDEs have the keyboard.
#[derive(Debug, PartialEq, Eq)]
pub enum HostKey {
    Sent,
    Handled,
    Quit,
}

/// A key while a hosted IDE has the keyboard. ``chord``: Ctrl-\ was the key before.
pub fn handle_host_key(key: KeyEvent, wb: &mut WorkbenchLayout, chord: &mut bool) -> HostKey {
    let is_prefix = key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4'));
    if !*chord {
        if is_prefix {
            *chord = true;
            return HostKey::Handled;
        }
        if let Some(session) = wb.hosts.active_mut() {
            if let Err(err) = session.key(key) {
                say(wb, format!("[hosts] {}: {err}", session_name(wb)));
            }
        }
        return HostKey::Sent;
    }
    *chord = false;
    match key.code {
        _ if is_prefix => {
            let failed = wb.hosts.active_mut().and_then(|session| session.write(&[0x1c]).err());
            if let Some(err) = failed {
                say(wb, format!("[hosts] {}: {err}", session_name(wb)));
            }
            HostKey::Sent
        }
        KeyCode::Char('n') | KeyCode::Esc => {
            wb.leave_hosts();
            HostKey::Handled
        }
        KeyCode::Char(']') => {
            wb.hosts.next();
            HostKey::Handled
        }
        KeyCode::Char('[') => {
            wb.hosts.prev();
            HostKey::Handled
        }
        KeyCode::Char(d @ '1'..='9') => {
            let index = d as usize - '1' as usize;
            if let Some(id) = wb.hosts.sessions().get(index).map(|s| s.id) {
                wb.hosts.focus(id);
            }
            HostKey::Handled
        }
        KeyCode::Char('v') => {
            wb.vibe_split = !wb.vibe_split;
            say(wb, format!("[hosts] vibe split {}", if wb.vibe_split { "on: code left, agents right" } else { "off" }));
            HostKey::Handled
        }
        KeyCode::Char('g') => {
            share_guide(wb);
            HostKey::Handled
        }
        KeyCode::Char('u') => {
            let said = wb.undo_last_ai_edit();
            say(wb, said);
            HostKey::Handled
        }
        KeyCode::Char('t') => {
            let layout = wb.hosts.toggle_layout();
            say(wb, format!("[hosts] {}", if layout == HostLayout::Tiled { "tiled side by side" } else { "one at a time (tabs)" }));
            HostKey::Handled
        }
        KeyCode::Char('x') => {
            if let Some(info) = wb.hosts.close_active() {
                say(wb, format!("[hosts] closed {}", info.title));
            }
            if wb.hosts.is_empty() {
                wb.leave_hosts();
            }
            HostKey::Handled
        }
        KeyCode::Char('p') => {
            wb.toggle_command_palette();
            HostKey::Handled
        }
        KeyCode::Char('q') => HostKey::Quit,
        _ => HostKey::Handled,
    }
}

fn session_name(wb: &WorkbenchLayout) -> String {
    wb.hosts.active().map(|s| s.title.clone()).unwrap_or_default()
}

/// "Host: …" for every installed terminal program, "Open in …" for every installed graphical IDE,
/// and the hosted-IDE controls. Ids and descriptions live as long as the program (registered once).
pub fn register_host_commands(registry: &mut CommandRegistry) {
    fn leak(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }
    for entry in mc_host::available().into_iter().filter(|a| a.installed) {
        let p = &entry.program;
        let (id, description) = if p.kind == HostKind::Gui {
            (format!("{OPEN_PREFIX}{}", p.id), format!("Open in {}: this file, at this line", p.name))
        } else {
            let what = match p.kind {
                HostKind::Editor => "this file, at this line",
                HostKind::Agent => "a coding agent on this project",
                _ => "in this project",
            };
            (format!("{HOST_PREFIX}{}", p.id), format!("Host: {} inside MacroBuilder ({what})", p.name))
        };
        registry.register(Command { id: leak(id), handler: |_| Ok(serde_json::Value::Null), description: leak(description) });
    }
    for (id, description) in [
        ("macrocoder.hosts.show", "Hosted IDEs: show them and give them the keyboard (Ctrl-\\)"),
        ("macrocoder.hosts.tile", "Hosted IDEs: tiled side by side, or one at a time"),
        ("macrocoder.hosts.next", "Hosted IDEs: the next one"),
        ("macrocoder.hosts.close", "Hosted IDEs: close the active one"),
        ("macrocoder.hosts.guide", "Vibe coding: paste the vim-editing guide into the active agent (not sent)"),
        ("macrocoder.hosts.vibe", "Vibe coding: code beside the agents, or the agents alone"),
        ("macrocoder.ai.undo", "AI edits: undo the last one (every file it changed; refused if changed since)"),
    ] {
        registry.register(Command { id, handler: |_| Ok(serde_json::Value::Null), description });
    }
}

/// Run one of the commands above; false when ``id`` isn't one of them.
pub fn execute_host_command(wb: &mut WorkbenchLayout, id: &str) -> bool {
    let result = if let Some(program) = id.strip_prefix(HOST_PREFIX) {
        wb.open_host(program)
    } else if let Some(program) = id.strip_prefix(OPEN_PREFIX) {
        wb.open_in_gui(program)
    } else {
        match id {
            "macrocoder.hosts.show" => {
                wb.focus_hosts();
                Ok("hosted IDEs have the keyboard (Ctrl-\\ n gives it back)".to_string())
            }
            "macrocoder.hosts.tile" => Ok(format!("{:?}", wb.hosts.toggle_layout())),
            "macrocoder.hosts.next" => {
                wb.hosts.next();
                wb.focus_hosts();
                Ok("next hosted IDE".to_string())
            }
            "macrocoder.hosts.guide" => {
                share_guide(wb);
                Ok("guide pasted into the agent's input: read it, then send it".to_string())
            }
            "macrocoder.ai.undo" => Ok(wb.undo_last_ai_edit()),
            "macrocoder.hosts.vibe" => {
                wb.vibe_split = !wb.vibe_split;
                Ok(format!("vibe split {}", if wb.vibe_split { "on" } else { "off" }))
            }
            "macrocoder.hosts.close" => Ok(match wb.hosts.close_active() {
                Some(info) => format!("closed {}", info.title),
                None => "nothing hosted".to_string(),
            }),
            _ => return false,
        }
    };
    match result {
        Ok(line) => say(wb, format!("[hosts] {line}")),
        Err(err) => say(wb, format!("[hosts] {err}")),
    }
    true
}

/// The editing guide pasted into the active agent's input (bracketed: not sent until the person
/// presses Enter there). Claude Code gets its own: it keeps its Edit/Write tools, which MacroBuilder
/// follows through its Claude Code hooks; every other agent edits through vim.
fn share_guide(wb: &mut WorkbenchLayout) {
    let exe = mc_host::ide_command();
    let Some(session) = wb.hosts.active_mut() else {
        say(wb, "[hosts] no agent is hosted (Ctrl-\\ to start one)".to_string());
        return;
    };
    let text = if session.program.id == "claude-code" {
        claude_guide(&exe)
    } else {
        format!(
            "Edit files in this project only through vim, with MacroBuilder: run `{exe} ai-guide` once and follow it          (view a file with `{exe} view FILE --line N`, edit it with `{exe} vim FILE --expect HASH --normal KEYS` or          --ex/--append/--change). I watch your edits live."
        )
    };
    if let Err(err) = session.paste(&text) {
        say(wb, format!("[hosts] couldn't paste the guide: {err}"));
    }
}

/// What Claude Code is told when the person shares the guide: MacroBuilder is built around it, so it
/// edits the way it edits best (its own tools) and the IDE follows; vim stays for the edits vim does
/// better (one change across many files, all or none, with one undo).
fn claude_guide(exe: &str) -> String {
    format!(
        "You're in MacroBuilder, the IDE built for Claude. Edit with your own Edit/Write tools: MacroBuilder follows every edit live          at its lines (its Claude Code hooks journal them, each with an undo the person can take back; `api-p ide claude status`          says whether they're on). For a change across several files that must land together, use `{exe} vim --batch -`          (or the mb_vim_batch MCP tool): all files or none, one undo id. `{exe} ai-guide` has the details."
    )
}

// ---- AIs edit with vim: the commands they run, and the IDE following them ----------------------

/// What every AI reads once: how MacroBuilder wants code edited.
pub const AI_GUIDE: &str = "\
# Editing code in MacroBuilder: vim

MacroBuilder is a vibe-coding IDE: the person steers, you edit the code, and you edit it with vim.
Every edit runs real Vim headless on the file, so motions, text objects, registers, counts, macros
and Ex commands mean exactly what they mean in vim. The person sees each edit live, at its lines.

**Claude Code:** MacroBuilder is built for you. Keep your own Edit/Write tools: its Claude Code
hooks journal each of your edits, so the person sees it live at its lines and can undo it
(`api-p ide claude status` says whether they're on, `api-p ide claude install` switches them on).
Use vim below when it does better: one change across several files that must land together (--batch,
one undo id), a rename (`:%s/\\<old\\>/new/ge`), or an edit with --check (undone when the tests fail).
Over MCP the same commands are the mb_view, mb_vim_edit, mb_vim_batch and mb_undo tools.

## 1. Look first

    macrobuilder view FILE [--line N] [--context K]

Numbered lines (`   12| code`) and the file's `hash`. Pass that hash to the edit as `--expect`:
if anyone changed the file since you looked, the edit is refused instead of landing on text you
haven't seen.

## 2. Edit with vim steps (applied in the order given)

    macrobuilder vim FILE --expect HASH  STEP...

    --normal KEYS     normal-mode keys, vim notation: <Esc> <CR> <Tab> <BS> <C-w> <lt> (a literal <)
                      e.g.  --normal '12Gciwcount<Esc>'   --normal '/fn main<CR>jdd'   --normal 'gg=G'
    --ex CMD          one Ex command:  --ex '%s/old_name/new_name/g'   --ex 'g/^\\s*\\/\\/ TODO/d'
    --append N TEXT   new lines after line N (0: top), exactly as written (no auto-indent)
    --change A-B TEXT lines A..B replaced by TEXT (empty TEXT deletes them)
                      TEXT `-` reads it from stdin
    --steps FILE|-    the same as JSON: [{\"normal\":\"…\"},{\"ex\":\"…\"},
                      {\"append\":{\"after\":3,\"text\":\"…\"}},{\"change\":{\"from\":5,\"to\":7,\"text\":\"…\"}}]
    --create          the file is new (its folders are made); without it a missing file is an error
    --check CMD       after the edit lands, run CMD in the project (tests, a build, a linter): if it
                      fails, the edit is undone and the answer has its last lines (what to fix)
    --dry-run         show what would change, write nothing
    --agent NAME      who you are (shown to the person; set already inside MacroBuilder)

The answer is JSON: `ok`, `changed`, `hunk` (start, lines before/after), `excerpt` (the changed
lines and a few around them, numbered), `cursor`, `hash_after` (your next --expect). A failing
step changes nothing and says why. Exit code: 0 done, 1 a step failed, 2 refused (stale hash,
bad arguments).

Several files as one change (a rename across a project): all of them land, or none does:

    macrobuilder vim --batch -  <<'EOF'
    [{\"file\": \"src/api.rs\", \"expect\": \"…\", \"steps\": [{\"ex\": \"%s/\\\\<fetch_user\\\\>/load_user/ge\"}]},
     {\"file\": \"src/new.rs\", \"create\": true, \"steps\": [{\"append\": {\"after\": 0, \"text\": \"…\"}}]}]
    EOF

Every edit that changed something answers with an `undo` id: `macrobuilder undo ID` puts the files
back (refused when they changed since: later work is never thrown away). The person can undo your
last edit from MacroBuilder too. `macrobuilder view FILE --find TEXT` lists the lines holding
TEXT, numbered, with the hash; `macrobuilder outline FILE` lists where things are defined (find the
place to edit without reading the whole file); `macrobuilder history` shows the latest AI edits.

When a step fails, nothing is written and the answer says which step and why: a search or motion
that found nothing stops the edit there (the keys after it never run in the wrong place); a
misspelled key name (`<Ecs>`) is refused; append/change need the hash of the view their line
numbers came from. `warnings` flag edits that landed but look wrong (brackets no longer balance the
way they did, a JSON file stopped parsing, the steps changed nothing).

## 3. Habits that work

* Small edits with normal keys and text objects (`ciw`, `ci(`, `dap`, `>>`, `.`), renames with
  `:%s/\\<old\\>/new/g`, new functions and blocks with --append / --change.
* Line numbers from your last view or edit only: after an edit, use its excerpt and hash.
* One logical change per edit; the person reads them one by one.
* Normal keys start at line 1, column 1, as when a file opens in vim. Recorded macros work
  (`qaI- <Esc>jq3@a`), so do visual mode, registers, marks and `.`.
* `:s` across several files: add the `e` flag (`%s/a/b/ge`): a file without a match isn't an error.
";

struct VimArgs {
    steps: Vec<mc_host::vimedit::VimStep>,
    expect: Option<String>,
    dry_run: bool,
    agent: Option<String>,
    brief: bool,
    create: bool,
    check: Option<String>,
}

fn vim_args(args: &[String]) -> anyhow::Result<VimArgs> {
    use mc_host::vimedit::VimStep;
    use std::io::Read;

    let mut parsed =
        VimArgs { steps: Vec::new(), expect: None, dry_run: false, agent: None, brief: false, create: false, check: None };
    let mut stdin_used = false;
    let mut text_arg = |value: &str| -> anyhow::Result<String> {
        if value == "-" {
            if stdin_used {
                anyhow::bail!("stdin can be read once (one TEXT of -)");
            }
            stdin_used = true;
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            Ok(text)
        } else {
            Ok(value.to_string())
        }
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |what: &str| it.next().cloned().ok_or_else(|| anyhow::anyhow!("{arg} needs {what}"));
        match arg.as_str() {
            "--normal" | "-n" => parsed.steps.push(VimStep::Normal(value("KEYS")?)),
            "--ex" | "-e" => parsed.steps.push(VimStep::Ex(value("a command")?)),
            "--append" => {
                let after = value("a line number")?.parse().map_err(|_| anyhow::anyhow!("--append N: N is a line number"))?;
                let text = text_arg(&value("TEXT")?)?;
                parsed.steps.push(VimStep::Append { after, text });
            }
            "--change" => {
                let range = value("A-B")?;
                let (a, b) = range.split_once('-').unwrap_or((&range, &range));
                let (from, to) = (a.trim().parse().map_err(|_| anyhow::anyhow!("--change A-B: line numbers"))?,
                                  b.trim().parse().map_err(|_| anyhow::anyhow!("--change A-B: line numbers"))?);
                let text = text_arg(&value("TEXT")?)?;
                parsed.steps.push(VimStep::Change { from, to, text });
            }
            "--steps" => {
                let source = value("FILE or -")?;
                let raw = if source == "-" { text_arg("-")? } else { std::fs::read_to_string(&source)? };
                let more: Vec<VimStep> = serde_json::from_str(&raw)
                    .map_err(|e| anyhow::anyhow!("--steps: a JSON list of {{normal|ex|append|change}}: {e}"))?;
                parsed.steps.extend(more);
            }
            "--expect" => parsed.expect = Some(value("a hash")?),
            "--agent" => parsed.agent = Some(value("a name")?),
            "--dry-run" => parsed.dry_run = true,
            "--create" => parsed.create = true,
            "--check" => parsed.check = Some(value("a command (tests, a build, a linter)")?),
            "--brief" => parsed.brief = true,
            "--json" => {}
            other => anyhow::bail!("unknown option {other} (macrobuilder ai-guide)"),
        }
    }
    Ok(parsed)
}

fn fail_json(err: impl std::fmt::Display) -> i32 {
    println!("{}", serde_json::json!({ "ok": false, "error": err.to_string() }));
    2
}

/// `macrobuilder vim FILE STEP…` or `macrobuilder vim --batch FILE|-`: an AI's edit (one file, or
/// several as one change). Returns the process exit code.
pub fn vim_cli(args: &[String]) -> i32 {
    let Some(first) = args.first() else {
        eprintln!("macrobuilder vim FILE [--expect HASH] [--create] --normal KEYS | --ex CMD | --append N TEXT | --change A-B TEXT …");
        eprintln!("macrobuilder vim --batch FILE|-   [{{file, expect, create, steps}}, …]: several files, one change");
        return 2;
    };
    let (edits, flags) = if first == "--batch" {
        let Some(source) = args.get(1) else { return fail_json("--batch needs FILE or -") };
        let flags = match vim_args(&args[2..]) {
            Ok(flags) if flags.steps.is_empty() => flags,
            Ok(_) => return fail_json("with --batch, each file's steps are in the batch"),
            Err(err) => return fail_json(err),
        };
        let raw = if source == "-" {
            let mut text = String::new();
            if let Err(err) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
                return fail_json(err);
            }
            text
        } else {
            match std::fs::read_to_string(source) {
                Ok(text) => text,
                Err(err) => return fail_json(format!("{source}: {err}")),
            }
        };
        match serde_json::from_str::<Vec<mc_host::vimedit::FileEdit>>(&raw) {
            Ok(edits) => (edits, flags),
            Err(err) => return fail_json(format!("--batch: a JSON list of {{file, expect, create, steps}}: {err}")),
        }
    } else {
        let flags = match vim_args(&args[1..]) {
            Ok(flags) => flags,
            Err(err) => return fail_json(err),
        };
        let edit = mc_host::vimedit::FileEdit {
            file: first.into(),
            steps: flags.steps.clone(),
            expect: flags.expect.clone(),
            create: flags.create,
        };
        (vec![edit], flags)
    };
    let report = match mc_host::vimedit::edit_files_checked(&edits, flags.dry_run, flags.check.as_deref()) {
        Ok(report) => report,
        Err(err) => return fail_json(err),
    };
    if report.ok && !flags.dry_run {
        let agent = mc_host::vimedit::agent_name(flags.agent.as_deref());
        for (file, edit) in report.files.iter().zip(&edits) {
            if file.changed {
                if let Err(err) = mc_host::vimedit::record_with_undo(&agent, file, &edit.steps, report.undo.as_deref()) {
                    eprintln!("macrobuilder: the edit landed, but the journal didn't take it: {err}");
                }
            }
        }
    }
    if flags.brief {
        if let Some(err) = &report.error {
            println!("✗ {err}");
        }
        for f in report.files.iter().filter(|f| f.ok) {
            match &f.hunk {
                Some(h) if f.changed => println!("✓ {}:{} ({} → {} lines) hash {}", f.file, h.start, h.before, h.after, f.hash_after),
                _ => println!("= {} unchanged", f.file),
            }
            for warning in &f.warnings {
                println!("  ! {warning}");
            }
        }
        if let Some(check) = &report.check {
            println!("  check `{}`: {}", check.command, if check.ok { "passed".to_string() } else { format!("failed (exit {}){}", check.exit.map_or("-".to_string(), |c| c.to_string()), if check.undone { ", edit undone" } else { "" }) });
            if !check.ok {
                for line in &check.output {
                    println!("    {line}");
                }
            }
        }
        if let Some(id) = &report.undo {
            println!("  undo: macrobuilder undo {id}");
        }
    } else if edits.len() == 1 && first != "--batch" {
        // One file: its report, with the undo id and the check beside it (the single-file answer's shape).
        let mut one = serde_json::to_value(&report.files[0]).unwrap_or_default();
        if let Some(id) = &report.undo {
            one["undo"] = serde_json::json!(id);
        }
        if let Some(check) = &report.check {
            one["check"] = serde_json::to_value(check).unwrap_or_default();
            if !check.ok {
                one["ok"] = serde_json::json!(false);
                one["error"] = serde_json::json!(report.error);
            }
        }
        println!("{}", serde_json::to_string_pretty(&one).unwrap_or_default());
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    }
    if report.ok { 0 } else { 1 }
}

/// `macrobuilder refs|def FILE LINE COL` and `macrobuilder calls FILE LINE COL [--in|--out]`: one question to the
/// file's language server (mc_lsp::query), started for it and stopped after. `--timeout SECONDS` (default 120).
pub fn nav_cli(verb: &str, args: &[String]) -> i32 {
    let mut words = Vec::new();
    let (mut direction, mut timeout) = ("in", 120u64);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--in" => direction = "in",
            "--out" => direction = "out",
            "--timeout" => timeout = it.next().and_then(|t| t.parse().ok()).unwrap_or(120),
            other => words.push(other.to_string()),
        }
    }
    let (Some(file), Some(line), Some(col)) = (
        words.first(),
        words.get(1).and_then(|l| l.parse::<usize>().ok()),
        words.get(2).and_then(|c| c.parse::<usize>().ok()),
    ) else {
        return fail_json(format!("macrobuilder {verb} FILE LINE COL{}", if verb == "calls" { " [--in|--out]" } else { "" }));
    };
    let what = match verb {
        "calls" => format!("calls-{direction}"),
        other => other.to_string(),
    };
    match mc_lsp::query::ask(std::path::Path::new(file), line, col, &what, std::time::Duration::from_secs(timeout)) {
        Ok(answer) => {
            println!("{}", serde_json::to_string_pretty(&answer).unwrap_or_default());
            0
        }
        Err(err) => fail_json(err),
    }
}

/// The one vim step that turns BEFORE into AFTER: the span between their common first and last lines.
pub fn changed_span(before: &str, after: &str) -> mc_host::vimedit::VimStep {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let text: String = new[head..new.len() - tail].iter().map(|l| format!("{l}\n")).collect();
    if old.len() - tail == head {
        mc_host::vimedit::VimStep::Append { after: head, text }
    } else {
        mc_host::vimedit::VimStep::Change { from: head + 1, to: old.len() - tail, text }
    }
}

/// The language server's edits ([{file, edits}]) landed as one vim batch: all files or none, one undo id.
fn land_server_edits(hits: &serde_json::Value, dry_run: bool, agent: Option<&str>, extra: serde_json::Value) -> i32 {
    let mut edits = Vec::new();
    for change in hits.as_array().into_iter().flatten() {
        let path = std::path::PathBuf::from(change["file"].as_str().unwrap_or(""));
        let Ok(bytes) = std::fs::read(&path) else { return fail_json(format!("{}: unreadable", path.display())) };
        let before = String::from_utf8_lossy(&bytes).into_owned();
        let after = match mc_lsp::query::apply_text_edits(&before, change["edits"].as_array().map(Vec::as_slice).unwrap_or(&[])) {
            Ok(after) => after,
            Err(err) => return fail_json(format!("{}: {err}", path.display())),
        };
        if after == before {
            continue;
        }
        // Only the lines that changed: replacing every line of a buffer leaves vim one empty line behind
        // (the rename added a blank last line to each file, 2026-12-03).
        edits.push(mc_host::vimedit::FileEdit {
            file: path,
            steps: vec![changed_span(&before, &after)],
            expect: Some(mc_host::vimedit::content_hash(&bytes)),
            create: false,
        });
    }
    if edits.is_empty() {
        let mut nothing = extra;
        nothing["ok"] = serde_json::json!(true);
        nothing["files"] = serde_json::json!([]);
        nothing["note"] = serde_json::json!("nothing to change");
        println!("{}", serde_json::to_string_pretty(&nothing).unwrap_or_default());
        return 0;
    }
    let report = match mc_host::vimedit::edit_files(&edits, dry_run) {
        Ok(report) => report,
        Err(err) => return fail_json(err),
    };
    if report.ok && !dry_run {
        let who = mc_host::vimedit::agent_name(agent);
        for (f, edit) in report.files.iter().zip(&edits) {
            if f.changed {
                if let Err(err) = mc_host::vimedit::record_with_undo(&who, f, &edit.steps, report.undo.as_deref()) {
                    eprintln!("macrobuilder: changed, but the journal didn't take it: {err}");
                }
            }
        }
    }
    let files: Vec<serde_json::Value> = report.files.iter()
        .map(|f| serde_json::json!({ "file": f.file, "changed": f.changed, "diff": f.diff }))
        .collect();
    let mut out = extra;
    for (key, value) in [("ok", serde_json::json!(report.ok)), ("dry_run", serde_json::json!(dry_run)),
                         ("undo", serde_json::json!(report.undo)), ("files", serde_json::json!(files)),
                         ("error", serde_json::json!(report.error))] {
        out[key] = value;
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    if report.ok { 0 } else { 1 }
}

/// `macrobuilder rename FILE LINE COL NEW_NAME`, `format FILE`, `actions FILE LINE [COL]`, `action FILE LINE COL N`:
/// the language server's rename (every real use, never a comment or a look-alike), formatting and code actions
/// (quick fixes, imports, refactors), landed through vim as one batch. `--dry-run`, `--agent NAME`, `--timeout S`.
pub fn server_edit_cli(verb: &str, args: &[String]) -> i32 {
    let mut words = Vec::new();
    let (mut dry_run, mut agent, mut timeout) = (false, None, 120u64);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dry-run" => dry_run = true,
            "--agent" => agent = it.next().cloned(),
            "--timeout" => timeout = it.next().and_then(|t| t.parse().ok()).unwrap_or(120),
            other => words.push(other.to_string()),
        }
    }
    let num = |i: usize| words.get(i).and_then(|w| w.parse::<usize>().ok());
    let Some(file) = words.first().cloned() else {
        return fail_json(format!("macrobuilder {verb} FILE …"));
    };
    let (line, col, what) = match verb {
        "rename" => match (num(1), num(2), words.get(3)) {
            (Some(l), Some(c), Some(new)) => (l, c, format!("rename:{new}")),
            _ => return fail_json("macrobuilder rename FILE LINE COL NEW_NAME [--dry-run]"),
        },
        "format" => (1, 1, "format".to_string()),
        "actions" => match num(1) {
            Some(l) => (l, num(2).unwrap_or(1), "actions".to_string()),
            None => return fail_json("macrobuilder actions FILE LINE [COL]"),
        },
        _ => match (num(1), num(2), num(3)) {
            (Some(l), Some(c), Some(n)) => (l, c, format!("action:{n}")),
            _ => return fail_json("macrobuilder action FILE LINE COL N [--dry-run]  (N from `actions`)"),
        },
    };
    let answer = match mc_lsp::query::ask(std::path::Path::new(&file), line, col, &what, std::time::Duration::from_secs(timeout)) {
        Ok(answer) => answer,
        Err(err) => return fail_json(err),
    };
    if verb == "actions" {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "ok": true, "file": file, "line": line,
            "actions": answer["hits"] })).unwrap_or_default());
        return 0;
    }
    land_server_edits(&answer["hits"], dry_run, agent.as_deref(), serde_json::json!({ "what": what }))
}

/// `macrobuilder lsp-keep FILE`: the language-server keeper `refs|def|calls` start (not for people).
pub fn lsp_keep_cli(args: &[String]) -> i32 {
    let Some(file) = args.first() else { return fail_json("macrobuilder lsp-keep FILE") };
    match mc_lsp::query::keep(std::path::Path::new(file)) {
        Ok(()) => 0,
        Err(err) => fail_json(err),
    }
}

/// `macrobuilder find TEXT [--in GLOB]… [--case]` and `macrobuilder replace FROM TO [--in GLOB]… [--dry-run]
/// [--agent NAME]`: across the project's files; a replace is one vim batch (all files or none, one undo id).
pub fn search_cli(verb: &str, args: &[String]) -> i32 {
    let mut words = Vec::new();
    let (mut globs, mut case, mut dry_run, mut agent) = (Vec::new(), false, false, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--in" => globs.extend(it.next().cloned()),
            "--case" => case = true,
            "--dry-run" => dry_run = true,
            "--agent" => agent = it.next().cloned(),
            other => words.push(other.to_string()),
        }
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let root = match mc_host::vcs::repo_root(&cwd) {
        Ok(root) => root,
        Err(err) => return fail_json(err),
    };
    if verb == "find" {
        let Some(text) = words.first() else { return fail_json("macrobuilder find TEXT [--in GLOB] [--case]") };
        return match mc_host::search::find(&root, text, &globs, case) {
            Ok(hits) => {
                println!("{}", serde_json::json!({ "root": root, "matches": hits.len(), "hits": hits }));
                0
            }
            Err(err) => fail_json(err),
        };
    }
    let (Some(from), Some(to)) = (words.first(), words.get(1)) else {
        return fail_json("macrobuilder replace FROM TO [--in GLOB] [--dry-run]");
    };
    let edits = match mc_host::search::replace_edits(&root, from, to, &globs) {
        Ok(edits) => edits,
        Err(err) => return fail_json(err),
    };
    let report = match mc_host::vimedit::edit_files(&edits, dry_run) {
        Ok(report) => report,
        Err(err) => return fail_json(err),
    };
    if report.ok && !dry_run {
        let who = mc_host::vimedit::agent_name(agent.as_deref());
        for (file, edit) in report.files.iter().zip(&edits) {
            if file.changed {
                if let Err(err) = mc_host::vimedit::record_with_undo(&who, file, &edit.steps, report.undo.as_deref()) {
                    eprintln!("macrobuilder: replaced, but the journal didn't take it: {err}");
                }
            }
        }
    }
    let files: Vec<serde_json::Value> = report.files.iter()
        .map(|f| serde_json::json!({ "file": f.file, "changed": f.changed, "diff": f.diff }))
        .collect();
    println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "ok": report.ok, "dry_run": dry_run,
        "undo": report.undo, "files": files, "error": report.error })).unwrap_or_default());
    if report.ok { 0 } else { 1 }
}

/// `macrobuilder git …`: version control as commands with JSON answers (mc_host::vcs). Conflict resolution lands
/// through vim like every edit: journaled, undoable (`macrobuilder undo ID`). No push, reset, clean or force.
pub fn git_cli(args: &[String]) -> i32 {
    use mc_host::vcs;
    const USAGE: &str = "macrobuilder git status | diff [FILE] [--staged] | stage FILE… | unstage FILE… | commit -m MSG | \
log [FILE] [-n N] | blame FILE LINE | branch [NAME] | switch NAME | stash list|push [-m MSG]|pop | conflicts FILE | \
resolve FILE ours|theirs|both [--index N] [--agent NAME]";
    let Some(verb) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let rest = &args[1..];
    let flag = |name: &str| rest.iter().position(|a| a == name).and_then(|i| rest.get(i + 1)).cloned();
    let words: Vec<String> = {
        let mut out = Vec::new();
        let mut it = rest.iter();
        while let Some(a) = it.next() {
            if matches!(a.as_str(), "-m" | "-n" | "--index" | "--agent") {
                it.next();
            } else if !a.starts_with("--") {
                out.push(a.clone());
            }
        }
        out
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let start = words.first().map(std::path::PathBuf::from).filter(|p| p.exists()).unwrap_or(cwd.clone());
    let root = match vcs::repo_root(&start) {
        Ok(root) => root,
        Err(err) => return fail_json(err),
    };
    let rel = |file: &str| -> String {
        let full = std::fs::canonicalize(file).unwrap_or_else(|_| cwd.join(file));
        full.strip_prefix(&root).map(|p| p.display().to_string()).unwrap_or_else(|_| file.to_string())
    };
    let answer: anyhow::Result<serde_json::Value> = (|| match verb {
        "status" => Ok(serde_json::to_value(vcs::status(&root)?)?),
        "diff" => Ok(serde_json::json!({ "diff": vcs::diff(&root, words.first().map(|f| rel(f)).as_deref(),
                                                          rest.iter().any(|a| a == "--staged"))? })),
        "stage" if rest.iter().any(|a| a == "--untracked") => {
            vcs::stage_untracked(&root).map(|files| serde_json::json!({ "ok": true, "staged": files }))
        }
        "stage" => vcs::stage(&root, &words.iter().map(|f| rel(f)).collect::<Vec<_>>()).map(|_| serde_json::json!({ "ok": true, "staged": words })),
        "unstage" => vcs::unstage(&root, &words.iter().map(|f| rel(f)).collect::<Vec<_>>()).map(|_| serde_json::json!({ "ok": true, "unstaged": words })),
        "commit" => vcs::commit_with(
            &root,
            &flag("-m").unwrap_or_default(),
            vcs::CommitOptions {
                amend: rest.iter().any(|a| a == "--amend"),
                signoff: rest.iter().any(|a| a == "--signoff"),
            },
        ),
        "abort" => vcs::abort(&root).map(|operation| serde_json::json!({ "ok": true, "aborted": operation })),
        "log" => {
            let n = flag("-n").and_then(|n| n.parse().ok()).unwrap_or(20);
            Ok(serde_json::json!({ "log": vcs::log(&root, words.first().map(|f| rel(f)).as_deref(), n)? }))
        }
        "blame" => {
            let (Some(file), Some(line)) = (words.first(), words.get(1).and_then(|l| l.parse().ok())) else {
                anyhow::bail!("macrobuilder git blame FILE LINE");
            };
            vcs::blame(&root, &rel(file), line)
        }
        "branch" => match words.first() {
            Some(name) => vcs::create_branch(&root, name).map(|_| serde_json::json!({ "ok": true, "branch": name })),
            None => Ok(serde_json::json!({ "branches": vcs::branches(&root)? })),
        },
        "switch" => {
            let name = words.first().ok_or_else(|| anyhow::anyhow!("switch to which branch?"))?;
            vcs::switch(&root, name).map(|_| serde_json::json!({ "ok": true, "branch": name }))
        }
        "stash" => {
            let action = words.first().map(String::as_str).unwrap_or("list");
            Ok(serde_json::json!({ "stash": vcs::stash(&root, action, flag("-m").as_deref())? }))
        }
        "conflicts" => {
            let file = words.first().ok_or_else(|| anyhow::anyhow!("conflicts in which file?"))?;
            let text = std::fs::read_to_string(file)?;
            Ok(serde_json::json!({ "file": file, "conflicts": vcs::conflicts(&text) }))
        }
        "resolve" => {
            let (Some(file), Some(take)) = (words.first(), words.get(1)) else {
                anyhow::bail!("macrobuilder git resolve FILE ours|theirs|both [--index N]");
            };
            let bytes = std::fs::read(file)?;
            let index = flag("--index").and_then(|i| i.parse().ok());
            let steps = vcs::resolve_steps(&String::from_utf8_lossy(&bytes), take, index)?;
            let edit = mc_host::vimedit::FileEdit {
                file: file.into(),
                steps: steps.clone(),
                expect: Some(mc_host::vimedit::content_hash(&bytes)),
                create: false,
            };
            let report = mc_host::vimedit::edit_files(std::slice::from_ref(&edit), false)?;
            if report.ok {
                let agent = mc_host::vimedit::agent_name(flag("--agent").as_deref());
                for f in report.files.iter().filter(|f| f.changed) {
                    mc_host::vimedit::record_with_undo(&agent, f, &steps, report.undo.as_deref())?;
                }
            }
            let left = vcs::conflicts(&std::fs::read_to_string(file)?).len();
            Ok(serde_json::json!({ "ok": report.ok, "file": file, "took": take, "undo": report.undo,
                                   "conflicts_left": left, "error": report.error }))
        }
        other => anyhow::bail!("git {other}? {USAGE}"),
    })();
    match answer {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            0
        }
        Err(err) => fail_json(err),
    }
}

/// `macrobuilder undo [ID] [--file FILE]`: take an AI's edit back (the newest one, of FILE when given).
pub fn undo_cli(args: &[String]) -> i32 {
    let mut id = None;
    let mut file = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--file" => file = it.next().cloned(),
            other if !other.starts_with('-') && id.is_none() => id = Some(other.to_string()),
            other => return fail_json(format!("unknown option {other}: macrobuilder undo [ID] [--file FILE]")),
        }
    }
    let id = match id.or_else(|| mc_host::vimedit::latest_undo(file.as_deref().map(std::path::Path::new))) {
        Some(id) => id,
        None => return fail_json("no AI edit to undo"),
    };
    match mc_host::vimedit::undo(&id) {
        Ok(done) => {
            println!("{}", serde_json::json!({ "ok": true, "undone": done.id, "files": done.files }));
            0
        }
        Err(err) => fail_json(err),
    }
}

/// `macrobuilder outline FILE`: where things are defined, numbered (with the hash).
pub fn outline_cli(args: &[String]) -> i32 {
    let Some(file) = args.first() else {
        eprintln!("macrobuilder outline FILE");
        return 2;
    };
    match mc_host::vimedit::outline(std::path::Path::new(file)) {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            0
        }
        Err(err) => fail_json(err),
    }
}

/// `macrobuilder history [--file FILE] [--limit N]`: the AIs' latest edits, newest first.
pub fn history_cli(args: &[String]) -> i32 {
    let (mut file, mut limit) = (None, 20);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match (arg.as_str(), it.next()) {
            ("--file", Some(f)) => file = Some(std::path::PathBuf::from(f)),
            ("--limit", Some(n)) if n.parse::<usize>().is_ok() => limit = n.parse().unwrap_or(20),
            _ => return fail_json("macrobuilder history [--file FILE] [--limit N]"),
        }
    }
    let entries = mc_host::vimedit::history(file.as_deref(), limit.min(500));
    println!("{}", serde_json::to_string_pretty(&entries).unwrap_or_default());
    0
}

/// `macrobuilder view FILE [--line N] [--context K] [--find TEXT]`
pub fn view_cli(args: &[String]) -> i32 {
    const USAGE: &str = "macrobuilder view FILE [--line N] [--context K] [--find TEXT]";
    let Some(file) = args.first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut line = None;
    let mut context = 20;
    let mut needle = None;
    let mut it = args[1..].iter();
    while let Some(arg) = it.next() {
        let value = it.next();
        match (arg.as_str(), value) {
            ("--find", Some(text)) => needle = Some(text.clone()),
            ("--line", Some(n)) if n.parse::<usize>().is_ok() => line = n.parse().ok(),
            ("--context", Some(n)) if n.parse::<usize>().is_ok() => context = n.parse::<usize>().unwrap_or(20).min(2000),
            _ => {
                eprintln!("{USAGE}");
                return 2;
            }
        }
    }
    let path = std::path::Path::new(file);
    let result = match &needle {
        Some(text) => mc_host::vimedit::find(path, text, 200),
        None => mc_host::vimedit::view(path, line, context),
    };
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            0
        }
        Err(err) => fail_json(err),
    }
}

fn agent_lane(agent: &str) -> (u64, [f32; 3]) {
    let hash = u64::from_str_radix(&mc_host::vimedit::content_hash(agent.as_bytes()), 16).unwrap_or(1);
    // MacroBuilder is built for Claude: every Claude session (`claude:<session>`, `claude-code`) is a warm
    // orange, one shade per session, so the person tells Claude's edits from the other agents' at a glance.
    let hue = if agent.to_ascii_lowercase().starts_with("claude") {
        // (this tint's 318..338 is orange: red ~0.9, green ~0.5-0.65, blue ~0.05; it is not a standard hue wheel)
        (318 + hash % 20) as f32 / 360.0
    } else {
        (hash % 360) as f32 / 360.0
    };
    // A bright, distinct tint per agent (hue from its name).
    let (r, g, b) = (
        0.5 + 0.5 * (std::f32::consts::TAU * hue).cos(),
        0.5 + 0.5 * (std::f32::consts::TAU * (hue + 1.0 / 3.0)).cos(),
        0.5 + 0.5 * (std::f32::consts::TAU * (hue + 2.0 / 3.0)).cos(),
    );
    (hash, [r, g, b])
}

impl WorkbenchLayout {
    /// Undo the newest AI edit (all its files); the open buffers reload. Says what happened.
    pub fn undo_last_ai_edit(&mut self) -> String {
        let Some(id) = mc_host::vimedit::latest_undo(None) else {
            return "[ai] no AI edit to undo".to_string();
        };
        match mc_host::vimedit::undo(&id) {
            Ok(done) => {
                for line in self.reload_changed_files() {
                    say(self, line);
                }
                let names: Vec<String> = done
                    .files
                    .iter()
                    .map(|f| std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                    .collect();
                format!("[ai] undid edit {} ({})", done.id, names.join(", "))
            }
            Err(err) => format!("[ai] {err}"),
        }
    }

    /// The AIs' new edits: each file opens (or reloads) at its changed lines, marked as that AI's,
    /// and the output panel says who changed what. Returns how many edits came in.
    pub fn follow_ai_edits(&mut self) -> usize {
        let entries = self.ai_journal.poll();
        for entry in &entries {
            let path = PathBuf::from(&entry.file);
            let open = self.editor_area.tabs.iter().position(|t| t.path.as_ref().is_some_and(|p| {
                std::fs::canonicalize(p).map(|c| c == path).unwrap_or(false) || *p == path
            }));
            match open {
                Some(index) => {
                    self.editor_area.active_tab = index;
                    for line in self.reload_changed_files() {
                        say(self, line);
                    }
                }
                None => {
                    if let Err(err) = self.open_file(path.clone()) {
                        say(self, format!("[ai] {} edited {}, which can't be opened: {err}", entry.agent, entry.file));
                        continue;
                    }
                    if self.host_view {
                        self.focused = FocusedPart::Host; // following an edit doesn't take the keyboard
                    }
                }
            }
            let (lane, tint) = agent_lane(&entry.agent);
            let lines = match &entry.hunk {
                Some(h) => {
                    let first = h.start.saturating_sub(1);
                    let last = first + h.after.max(1) - 1;
                    self.editor_area.register_agent_lane(lane, tint);
                    self.editor_area.mark_agent_edit(lane, first, last);
                    if let Some(buf) = self.editor_area.active_buffer_mut() {
                        let line = first.min(buf.doc.len_lines().saturating_sub(1));
                        buf.selection = mc_editor::Selection::point(buf.doc.line_to_char(line));
                    }
                    if h.after == 0 { format!("{} (deleted {})", h.start, h.before) } else { format!("{}-{}", h.start, h.start + h.after - 1) }
                }
                None => "?".to_string(),
            };
            let name = std::path::Path::new(&entry.file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            say(self, format!("[ai] {}: {name}:{lines} · {}", entry.agent, entry.summary));
        }
        entries.len()
    }
}

/// `macrobuilder hosts`: what can run inside, and what it can open, on this computer.
pub fn hosts_report() -> serde_json::Value {
    serde_json::json!({ "programs": mc_host::available() })
}

/// `macrobuilder selftest`: host a shell in a real PTY, type into it, read its screen, resize it,
/// close it. What APIPlanner runs to know hosting works here before it promises it.
pub fn selftest() -> serde_json::Value {
    use std::time::{Duration, Instant};

    let mut checks = Vec::new();
    let mut check = |name: &str, ok: bool, detail: String| {
        checks.push(serde_json::json!({ "check": name, "ok": ok, "detail": detail }));
        ok
    };
    let mut hosts = mc_host::HostManager::new();
    let opened = hosts.open("shell", None, None, None, 12, 50);
    if check("pty", opened.is_ok(), opened.as_ref().err().map(ToString::to_string).unwrap_or_default()) {
        let session = hosts.active_mut().expect("just opened");
        let typed = session.write(b"printf 'mc-%s\\n' selftest; stty size\r");
        check("writing", typed.is_ok(), typed.err().map(|e| e.to_string()).unwrap_or_default());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !(session.text().contains("mc-selftest") && session.text().contains("12 50")) {
            session.pump_wait(Duration::from_millis(100));
        }
        let text = session.text();
        check("typing and reading", text.contains("mc-selftest"), String::new());
        check("terminal size", text.contains("12 50"), String::new());
        session.resize(8, 40);
        if let Err(err) = session.write(b"stty size\r") {
            check("writing after resize", false, err.to_string());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !session.text().contains("8 40") {
            session.pump_wait(Duration::from_millis(100));
        }
        check("resize", session.text().contains("8 40"), String::new());
        let closed = hosts.close_active();
        check("close", closed.is_some() && hosts.is_empty(), String::new());
    }
    let installed: Vec<&str> = mc_host::available().iter().filter(|a| a.installed).map(|a| a.program.id).collect();
    let ok = checks.iter().all(|c| c["ok"] == true);
    serde_json::json!({ "ok": ok, "checks": checks, "installed": installed })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_rename_replaces_only_the_lines_it_changed() {
        use mc_host::vimedit::VimStep;
        let before = "mod shop;\n// price()\nfn t() { price() }\n";
        let after = "mod shop;\n// price()\nfn t() { cost() }\n";
        assert_eq!(super::changed_span(before, after), VimStep::Change { from: 3, to: 3, text: "fn t() { cost() }\n".into() });
        assert_eq!(super::changed_span("a\nc\n", "a\nb\nc\n"), VimStep::Append { after: 1, text: "b\n".into() });
        assert_eq!(super::changed_span("only\n", "other\n"), VimStep::Change { from: 1, to: 1, text: "other\n".into() });
    }

    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn every_claude_session_is_orange_and_sessions_differ() {
        let sessions = ["claude:35def25c", "claude:6a858664", "claude-code", "Claude:0001aaaa"];
        for agent in sessions {
            let (_, [r, g, b]) = agent_lane(agent);
            assert!(r > 0.8 && (0.4..0.75).contains(&g) && b < 0.15, "{agent}: {r} {g} {b} is not orange");
        }
        assert_ne!(agent_lane("claude:35def25c").1, agent_lane("claude:6a858664").1, "one shade per session");
    }

    fn workbench() -> WorkbenchLayout {
        let mut registry = CommandRegistry::new();
        register_host_commands(&mut registry);
        WorkbenchLayout::new(registry)
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn ctrl_backslash_opens_a_shell_and_the_chord_controls_the_hosts() {
        let mut wb = workbench();
        wb.focus_hosts();
        assert_eq!(wb.focused, FocusedPart::Host);
        assert!(wb.host_view);
        assert_eq!(wb.hosts.len(), 1);

        let mut chord = false;
        // Plain keys go to the program.
        for c in "echo hosted-ok".chars() {
            assert_eq!(handle_host_key(key(KeyCode::Char(c), KeyModifiers::NONE), &mut wb, &mut chord), HostKey::Sent);
        }
        handle_host_key(key(KeyCode::Enter, KeyModifiers::NONE), &mut wb, &mut chord);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !wb.hosts.active().unwrap().text().contains("\nhosted-ok") {
            wb.hosts.active_mut().unwrap().pump_wait(Duration::from_millis(100));
        }
        assert!(wb.hosts.active().unwrap().text().contains("\nhosted-ok"), "{}", wb.hosts.active().unwrap().text());

        // Ctrl-\ t tiles; Ctrl-\ n gives the keyboard back; nothing reached the shell meanwhile.
        let prefix = key(KeyCode::Char('\\'), KeyModifiers::CONTROL);
        assert_eq!(handle_host_key(prefix, &mut wb, &mut chord), HostKey::Handled);
        handle_host_key(key(KeyCode::Char('t'), KeyModifiers::NONE), &mut wb, &mut chord);
        assert_eq!(wb.hosts.layout, HostLayout::Tiled);
        handle_host_key(prefix, &mut wb, &mut chord);
        handle_host_key(key(KeyCode::Char('n'), KeyModifiers::NONE), &mut wb, &mut chord);
        assert_eq!(wb.focused, FocusedPart::Editor);
        assert!(!wb.host_view);
        assert_eq!(wb.hosts.len(), 1, "the shell keeps running behind the editor");

        // Back in, Ctrl-\ x closes it; with nothing left the editor has the keyboard again.
        wb.focus_hosts();
        handle_host_key(prefix, &mut wb, &mut chord);
        handle_host_key(key(KeyCode::Char('x'), KeyModifiers::NONE), &mut wb, &mut chord);
        assert!(wb.hosts.is_empty());
        assert_eq!(wb.focused, FocusedPart::Editor);
    }

    #[test]
    fn a_hosted_editor_opens_the_file_at_the_cursor_line_and_its_edits_come_back() {
        if mc_host::find("vim").and_then(|p| p.resolve()).is_none() {
            eprintln!("skipped: vim isn't installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-wb-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app.txt");
        std::fs::write(&file, "alpha\nbeta\ngamma\n").unwrap();
        let mut wb = workbench();
        wb.open_file(file.clone()).unwrap();
        // Cursor on line 3, then host vim: it opens there.
        let buf = wb.editor_area.active_buffer_mut().unwrap();
        let at = buf.doc.line_to_char(2);
        buf.selection = mc_editor::Selection::point(at);
        let said = wb.open_host("vim").unwrap();
        assert!(said.ends_with("app.txt:3"), "{said}");
        let vim = wb.hosts.active_mut().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !vim.text().contains("gamma") {
            vim.pump_wait(Duration::from_millis(100));
        }
        vim.write(b"Ahosted\x1b:wq\r").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && wb.hosts.active_mut().unwrap().running() {
            wb.hosts.active_mut().unwrap().pump_wait(Duration::from_millis(50));
        }
        wb.settle_hosts();
        assert_eq!(wb.editor_area.active_buffer().unwrap().text(), "alpha\nbeta\ngammahosted\n");
        assert!(wb.panel.output_lines.iter().any(|l| l.contains("reloaded")));
    }

    #[test]
    fn unsaved_edits_here_are_never_overwritten_by_a_reload() {
        let dir = std::env::temp_dir().join(format!("mc-wb-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("keep.txt");
        std::fs::write(&file, "one\n").unwrap();
        let mut wb = workbench();
        wb.open_file(file.clone()).unwrap();
        wb.editor_area.active_buffer_mut().unwrap().modified = true;
        std::fs::write(&file, "changed elsewhere\n").unwrap();
        let said = wb.reload_changed_files();
        assert_eq!(wb.editor_area.active_buffer().unwrap().text(), "one\n");
        assert!(said[0].contains("unsaved edits here: kept"), "{said:?}");
    }

    #[test]
    fn an_ai_vim_edit_opens_in_the_ide_at_its_lines() {
        if mc_host::vimedit::editor().is_none() {
            eprintln!("skipped: no vim");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-wb-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("journal.jsonl");
        let file = dir.join("svc.rs");
        std::fs::write(&file, "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();
        let mut wb = workbench();
        wb.ai_journal = mc_host::vimedit::JournalFollower::at(journal.clone());
        // An agent edits with vim (as `macrobuilder vim` does), journaling it.
        let steps = [mc_host::vimedit::VimStep::Change { from: 2, to: 2, text: "fn b() -> u8 {\n    7\n}".into() }];
        let seen = mc_host::vimedit::content_hash(&std::fs::read(&file).unwrap());
        let report = mc_host::vimedit::edit(&file, &steps, Some(&seen), false).unwrap();
        mc_host::vimedit::record_at(&journal, "codex", &report, &steps, None).unwrap();

        assert_eq!(wb.follow_ai_edits(), 1);
        let buf = wb.editor_area.active_buffer().unwrap();
        assert_eq!(buf.text(), "fn a() {}\nfn b() -> u8 {\n    7\n}\nfn c() {}\n");
        assert_eq!(buf.doc.char_to_line(buf.selection.primary().cursor()), 1, "the cursor sits on the edit");
        let said = wb.panel.output_lines.last().unwrap();
        assert!(said.starts_with("[ai] codex: svc.rs:2-4"), "{said}");
    }

    #[test]
    fn the_palette_lists_installed_programs_and_the_selftest_passes() {
        let mut registry = CommandRegistry::new();
        register_host_commands(&mut registry);
        assert!(registry.has("macrocoder.host.shell"));
        assert!(registry.has("macrocoder.hosts.tile"));
        let report = selftest();
        assert_eq!(report["ok"], true, "{report:#}");
    }
}
