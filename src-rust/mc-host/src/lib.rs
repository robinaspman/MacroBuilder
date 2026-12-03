//! mc-host: other IDEs inside MacroBuilder.
//!
//! Each hosted program (an editor like Neovim or Helix, a coding agent like Claude Code, Codex or
//! OpenCode, a git tool, a shell) runs in its own pseudo-terminal ([`pty`]); a terminal emulator
//! (vt100) keeps its screen, and [`render`] draws that screen into a pane of the workbench. Any
//! number run at once ([`HostManager`]): one at a time as tabs, or tiled side by side. Keys go to
//! the focused one exactly as a terminal would send them ([`keys`]). Graphical IDEs can't draw in a
//! terminal; [`catalog::open_external`] opens the same file at the same line in them instead.

// mc-host builds in two workspaces (the IDE's, edition 2024, and the unified `macrocoder` one, older):
// no let-chains, so the nested `if let`s clippy would collapse into them stay nested.
#![allow(clippy::collapsible_if)]

pub mod catalog;
pub mod confine;
pub mod keys;
pub mod pty;
pub mod queries;
pub mod render;
pub mod search;
pub mod vcs;
pub mod vimedit;

use std::path::{Path, PathBuf};
use std::time::Duration;

use crossterm::event::KeyEvent;

pub use catalog::{available, catalog, find, HostKind, HostProgram};

/// The command that runs MacroBuilder's own subcommands (`vim`, `view`, `ai-guide`): this program,
/// or, inside MacroCoder's unified `macrocoder` binary (where the IDE is one mode), its `macrobuilder`
/// alias (`macrocoder-ide` is the pre-split name of the same alias).
pub fn ide_command() -> String {
    let Ok(exe) = std::env::current_exe() else { return "macrobuilder".to_string() };
    if exe.file_name().is_some_and(|n| n == "macrocoder") {
        for name in ["macrobuilder", "macrocoder-ide"] {
            let alias = exe.with_file_name(name);
            if alias.is_file() {
                return alias.display().to_string();
            }
        }
        return format!("{} ide", exe.display());
    }
    exe.display().to_string()
}

/// Lines of scrollback kept per hosted program.
const SCROLLBACK: usize = 2000;

pub struct HostedSession {
    pub id: u64,
    pub program: &'static HostProgram,
    pub title: String,
    pub file: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    pty: pty::Pty,
    parser: vt100::Parser,
    size: (u16, u16),
}

impl HostedSession {
    fn start(
        id: u64,
        program: &'static HostProgram,
        file: Option<&Path>,
        line: Option<usize>,
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
    ) -> anyhow::Result<Self> {
        if !program.hostable() {
            anyhow::bail!("{} is a graphical IDE: it opens in its own window, not inside MacroBuilder", program.name);
        }
        let path = program
            .resolve()
            .ok_or_else(|| anyhow::anyhow!("{} isn't installed (none of {} on PATH)", program.name, program.commands.join(", ")))?;
        let args = program.launch_args(file, line);
        // Who the program is (its vim edits are journaled under that name) and where MacroBuilder
        // is, so an agent inside can run `$MACROCODER_IDE vim …` / `ai-guide`.
        let mut env = vec![("MACROCODER_IDE_HOSTED".to_string(), program.id.to_string())];
        env.push(("MACROCODER_IDE".to_string(), ide_command()));
        let (rows, cols) = (rows.max(2), cols.max(10));
        let pty = pty::Pty::spawn(&path, &args, cwd, &env, rows, cols)?;
        let title = match file.and_then(|f| f.file_name()) {
            Some(name) => format!("{} · {}", program.name, name.to_string_lossy()),
            None => program.name.to_string(),
        };
        Ok(Self {
            id,
            program,
            title,
            file: file.map(Path::to_path_buf),
            cwd: cwd.map(Path::to_path_buf),
            pty,
            parser: vt100::Parser::new(rows, cols, SCROLLBACK),
            size: (rows, cols),
        })
    }

    /// Take in what the program printed; true when its screen changed.
    pub fn pump(&mut self) -> bool {
        let bytes = self.pty.drain();
        self.take_in(&bytes)
    }

    /// Wait up to ``timeout`` for output and take it in (scripted drivers and tests).
    pub fn pump_wait(&mut self, timeout: Duration) -> bool {
        let bytes = self.pty.wait_output(timeout);
        self.take_in(&bytes)
    }

    /// Output into the emulator, answering the terminal's questions on the way (each one at the
    /// moment it was asked: a cursor-position answer is where the cursor was then).
    fn take_in(&mut self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let mut done = 0;
        for (end, query) in queries::find(bytes) {
            self.parser.process(&bytes[done..end]);
            done = end;
            let reply = queries::answer(query, self.parser.screen().cursor_position());
            if let Err(err) = self.pty.write(&reply) {
                log::debug!("hosted {}: couldn't answer {query:?}: {err}", self.program.id);
            }
        }
        self.parser.process(&bytes[done..]);
        true
    }

    pub fn key(&mut self, key: KeyEvent) -> anyhow::Result<()> {
        let bytes = keys::encode_key(key, self.parser.screen().application_cursor());
        if bytes.is_empty() {
            return Ok(());
        }
        self.pty.write(&bytes)
    }

    pub fn paste(&mut self, text: &str) -> anyhow::Result<()> {
        let bytes = keys::encode_paste(text, self.parser.screen().bracketed_paste());
        self.pty.write(&bytes)
    }

    /// Raw bytes to the program (a scripted driver typing for the user).
    pub fn write(&mut self, bytes: &[u8]) -> anyhow::Result<()> {
        self.pty.write(bytes)
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(10));
        if (rows, cols) == self.size {
            return;
        }
        self.size = (rows, cols);
        self.parser.screen_mut().set_size(rows, cols);
        if let Err(err) = self.pty.resize(rows, cols) {
            log::warn!("hosted {}: {err}", self.program.id);
        }
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// The visible text (what a test or an agent reads).
    pub fn text(&self) -> String {
        self.parser.screen().contents()
    }

    pub fn exit_code(&mut self) -> Option<i32> {
        self.pty.exit_code()
    }

    pub fn running(&mut self) -> bool {
        self.exit_code().is_none()
    }

    pub fn pid(&self) -> u32 {
        self.pty.pid()
    }

    fn close(&mut self) {
        self.pty.close(Duration::from_millis(500));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostLayout {
    /// One hosted program fills the area; the others wait in tabs.
    Tabs,
    /// Every hosted program at once, side by side.
    Tiled,
}

/// The hosted programs of one MacroBuilder window.
pub struct HostManager {
    sessions: Vec<HostedSession>,
    active: usize,
    pub layout: HostLayout,
    next_id: u64,
}

impl Default for HostManager {
    fn default() -> Self {
        Self::new()
    }
}

/// What a hosted program is (for status lines and the IDE's own lists).
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionInfo {
    pub id: u64,
    pub program: &'static str,
    pub title: String,
    pub active: bool,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub pid: u32,
}

impl HostManager {
    pub fn new() -> Self {
        Self { sessions: Vec::new(), active: 0, layout: HostLayout::Tabs, next_id: 1 }
    }

    /// Start a program from the catalog (by id, command or name) and make it the active one.
    pub fn open(
        &mut self,
        program: &str,
        file: Option<&Path>,
        line: Option<usize>,
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
    ) -> anyhow::Result<u64> {
        let program = catalog::find(program).ok_or_else(|| {
            anyhow::anyhow!(
                "no program {program:?} to host; known: {}",
                catalog::catalog().iter().filter(|p| p.hostable()).map(|p| p.id).collect::<Vec<_>>().join(", ")
            )
        })?;
        let id = self.next_id;
        let session = HostedSession::start(id, program, file, line, cwd, rows, cols)?;
        self.next_id += 1;
        self.sessions.push(session);
        self.active = self.sessions.len() - 1;
        Ok(id)
    }

    /// Take in every program's output; true when any screen changed.
    pub fn pump_all(&mut self) -> bool {
        let mut changed = false;
        for session in &mut self.sessions {
            changed |= session.pump();
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn active(&self) -> Option<&HostedSession> {
        self.sessions.get(self.active)
    }

    pub fn active_mut(&mut self) -> Option<&mut HostedSession> {
        self.sessions.get_mut(self.active)
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn sessions(&self) -> &[HostedSession] {
        &self.sessions
    }

    pub fn sessions_mut(&mut self) -> &mut [HostedSession] {
        &mut self.sessions
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut HostedSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    pub fn focus(&mut self, id: u64) -> bool {
        match self.sessions.iter().position(|s| s.id == id) {
            Some(index) => {
                self.active = index;
                true
            }
            None => false,
        }
    }

    pub fn next(&mut self) {
        if !self.sessions.is_empty() {
            self.active = (self.active + 1) % self.sessions.len();
        }
    }

    pub fn prev(&mut self) {
        if !self.sessions.is_empty() {
            self.active = (self.active + self.sessions.len() - 1) % self.sessions.len();
        }
    }

    pub fn toggle_layout(&mut self) -> HostLayout {
        self.layout = match self.layout {
            HostLayout::Tabs => HostLayout::Tiled,
            HostLayout::Tiled => HostLayout::Tabs,
        };
        self.layout
    }

    /// Close the active program (and everything it started). Returns what was closed.
    pub fn close_active(&mut self) -> Option<SessionInfo> {
        if self.sessions.is_empty() {
            return None;
        }
        let mut session = self.sessions.remove(self.active);
        let info = Self::info_of(&mut session, false);
        session.close();
        if self.active >= self.sessions.len() {
            self.active = self.sessions.len().saturating_sub(1);
        }
        Some(info)
    }

    /// Files the hosted programs that exited were editing: MacroBuilder reloads them.
    pub fn take_finished_files(&mut self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for session in &mut self.sessions {
            if session.file.is_some() && session.exit_code().is_some() {
                if let Some(file) = session.file.take() {
                    files.push(file);
                }
            }
        }
        files
    }

    fn info_of(session: &mut HostedSession, active: bool) -> SessionInfo {
        let exit_code = session.exit_code();
        SessionInfo {
            id: session.id,
            program: session.program.id,
            title: session.title.clone(),
            active,
            running: exit_code.is_none(),
            exit_code,
            pid: session.pid(),
        }
    }

    pub fn infos(&mut self) -> Vec<SessionInfo> {
        let active = self.active;
        self.sessions.iter_mut().enumerate().map(|(i, s)| Self::info_of(s, i == active)).collect()
    }

    pub fn close_all(&mut self) {
        for session in &mut self.sessions {
            session.close();
        }
        self.sessions.clear();
        self.active = 0;
    }
}

impl Drop for HostManager {
    fn drop(&mut self) {
        self.close_all();
    }
}
