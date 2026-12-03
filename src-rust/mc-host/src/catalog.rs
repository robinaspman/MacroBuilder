//! The other IDEs MacroBuilder works with. Terminal ones (editors, coding agents, git tools) run
//! inside it, each in a pane of its own; graphical ones can't draw inside a terminal, so
//! MacroBuilder drives them instead: they open the same file at the same line.

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    /// A shell: the user's own.
    Shell,
    /// A terminal editor: opens the current file at the current line.
    Editor,
    /// A coding agent with a terminal UI: works on the project folder.
    Agent,
    /// A terminal tool (git UIs and the like): works on the project folder.
    Tool,
    /// A graphical IDE: can't be hosted in a terminal; MacroBuilder opens files in it.
    Gui,
}

/// How a program is told which file (and line) to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenStyle {
    /// `prog +LINE FILE` (vim, Neovim, nano, Emacs, Kakoune)
    PlusLine,
    /// `prog FILE:LINE` (Helix, Micro, Zed)
    FileColon,
    /// `prog -g FILE:LINE` (VS Code and its family)
    GotoFlag,
    /// The project folder only (agents, tools, shells): they find their own way around.
    Folder,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostProgram {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: HostKind,
    /// Commands that start it, first found on PATH wins.
    pub commands: &'static [&'static str],
    /// Arguments always passed (Emacs needs -nw to stay in the terminal).
    pub args: &'static [&'static str],
    pub open: OpenStyle,
}

const fn program(
    id: &'static str,
    name: &'static str,
    kind: HostKind,
    commands: &'static [&'static str],
    args: &'static [&'static str],
    open: OpenStyle,
) -> HostProgram {
    HostProgram { id, name, kind, commands, args, open }
}

static CATALOG: &[HostProgram] = &[
    program("shell", "Shell", HostKind::Shell, &[], &[], OpenStyle::Folder),
    program("nvim", "Neovim", HostKind::Editor, &["nvim"], &[], OpenStyle::PlusLine),
    program("vim", "Vim", HostKind::Editor, &["vim", "vi"], &[], OpenStyle::PlusLine),
    program("helix", "Helix", HostKind::Editor, &["hx", "helix"], &[], OpenStyle::FileColon),
    program("kakoune", "Kakoune", HostKind::Editor, &["kak"], &[], OpenStyle::PlusLine),
    program("micro", "Micro", HostKind::Editor, &["micro"], &[], OpenStyle::FileColon),
    program("emacs", "Emacs", HostKind::Editor, &["emacs"], &["-nw"], OpenStyle::PlusLine),
    program("nano", "nano", HostKind::Editor, &["nano"], &[], OpenStyle::PlusLine),
    program("opencode", "OpenCode", HostKind::Agent, &["opencode"], &[], OpenStyle::Folder),
    program("claude-code", "Claude Code", HostKind::Agent, &["claude"], &[], OpenStyle::Folder),
    program("codex", "Codex CLI", HostKind::Agent, &["codex"], &[], OpenStyle::Folder),
    program("gemini-cli", "Gemini CLI", HostKind::Agent, &["gemini"], &[], OpenStyle::Folder),
    program("aider", "Aider", HostKind::Agent, &["aider"], &[], OpenStyle::Folder),
    program("lazygit", "lazygit", HostKind::Tool, &["lazygit"], &[], OpenStyle::Folder),
    program("vscode", "VS Code", HostKind::Gui, &["code", "codium"], &[], OpenStyle::GotoFlag),
    program("cursor", "Cursor", HostKind::Gui, &["cursor"], &[], OpenStyle::GotoFlag),
    program("windsurf", "Windsurf", HostKind::Gui, &["windsurf"], &[], OpenStyle::GotoFlag),
    program("kiro", "Kiro", HostKind::Gui, &["kiro"], &[], OpenStyle::GotoFlag),
    program("zed", "Zed", HostKind::Gui, &["zed", "zeditor"], &[], OpenStyle::FileColon),
];

pub fn catalog() -> &'static [HostProgram] {
    CATALOG
}

pub fn find(id: &str) -> Option<&'static HostProgram> {
    let id = id.trim().to_ascii_lowercase();
    CATALOG.iter().find(|p| p.id == id || p.commands.contains(&id.as_str()) || p.name.eq_ignore_ascii_case(&id))
}

/// Folders searched besides PATH: where user-level installers put programs, so a program the user
/// installed is found even when MacroBuilder was started with a narrow PATH (a desktop launcher).
fn extra_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    [".local/bin", ".cargo/bin", ".opencode/bin", ".npm-global/bin", "bin"]
        .iter()
        .map(|d| home.join(d))
        .collect()
}

/// A command on PATH (never one in an sbin folder: those are system daemons, `/usr/sbin/zed` is ZFS's).
pub fn which(command: &str) -> Option<PathBuf> {
    if command.is_empty() || command.contains('/') || command.contains('\0') {
        return None;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(extra_dirs())
        .filter(|dir| dir.file_name().is_none_or(|n| n != "sbin"))
        .map(|dir| dir.join(command))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// The user's shell ($SHELL when it is a real program, else sh).
pub fn shell() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && is_executable(p))
        .or_else(|| which("bash"))
        .unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

impl HostProgram {
    /// Where it is installed, if it is.
    pub fn resolve(&self) -> Option<PathBuf> {
        if self.kind == HostKind::Shell {
            return Some(shell());
        }
        self.commands.iter().find_map(|c| which(c))
    }

    pub fn hostable(&self) -> bool {
        self.kind != HostKind::Gui
    }

    /// The arguments that open ``file`` at ``line`` (1-based) the way this program expects.
    pub fn launch_args(&self, file: Option<&Path>, line: Option<usize>) -> Vec<String> {
        let mut args: Vec<String> = self.args.iter().map(|a| a.to_string()).collect();
        let Some(file) = file else {
            return args;
        };
        let file = file.display().to_string();
        let line = line.filter(|l| *l > 0);
        match (self.open, line) {
            (OpenStyle::Folder, _) => {}
            (OpenStyle::PlusLine, Some(line)) => args.extend([format!("+{line}"), file]),
            (OpenStyle::FileColon, Some(line)) => args.push(format!("{file}:{line}")),
            (OpenStyle::GotoFlag, Some(line)) => args.extend(["-g".to_string(), format!("{file}:{line}")]),
            (_, None) => args.push(file),
        }
        args
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Available {
    #[serde(flatten)]
    pub program: HostProgram,
    pub path: Option<String>,
    pub installed: bool,
    pub hosted: bool,
}

/// Every program in the catalog, and whether (and where) it is installed here.
pub fn available() -> Vec<Available> {
    CATALOG
        .iter()
        .map(|p| {
            let path = p.resolve();
            Available {
                program: p.clone(),
                installed: path.is_some(),
                path: path.map(|p| p.display().to_string()),
                hosted: p.hostable(),
            }
        })
        .collect()
}

/// Open a file in a graphical IDE (detached: it outlives MacroBuilder, like any program the user starts).
pub fn open_external(program: &HostProgram, file: Option<&Path>, line: Option<usize>, cwd: Option<&Path>) -> anyhow::Result<u32> {
    let path = program
        .resolve()
        .ok_or_else(|| anyhow::anyhow!("{} isn't installed (none of {} on PATH)", program.name, program.commands.join(", ")))?;
    let mut command = std::process::Command::new(path);
    command
        .args(program.launch_args(file, line))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    // SAFETY: setsid between fork and exec only: the IDE gets its own session and survives us.
    unsafe {
        use std::os::unix::process::CommandExt;
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok(child.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_opens_a_file_at_a_line_its_own_way() {
        let file = Path::new("/p/src/main.rs");
        let args = |id: &str| find(id).expect(id).launch_args(Some(file), Some(42));
        assert_eq!(args("vim"), ["+42", "/p/src/main.rs"]);
        assert_eq!(args("helix"), ["/p/src/main.rs:42"]);
        assert_eq!(args("emacs"), ["-nw", "+42", "/p/src/main.rs"]);
        assert_eq!(args("vscode"), ["-g", "/p/src/main.rs:42"]);
        assert_eq!(args("zed"), ["/p/src/main.rs:42"]);
        assert!(args("claude-code").is_empty(), "an agent works on the folder, not a file");
        assert_eq!(find("nvim").unwrap().launch_args(Some(file), None), ["/p/src/main.rs"]);
    }

    #[test]
    fn programs_are_found_by_id_command_or_name() {
        assert_eq!(find("hx").unwrap().id, "helix");
        assert_eq!(find("Claude Code").unwrap().id, "claude-code");
        assert_eq!(find("CODE").unwrap().id, "vscode");
        assert!(find("not-an-ide").is_none());
    }

    #[test]
    fn ids_are_unique_and_gui_ides_are_not_hosted() {
        let mut ids: Vec<_> = catalog().iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), catalog().len());
        assert!(!find("cursor").unwrap().hostable());
        assert!(find("opencode").unwrap().hostable());
    }

    #[test]
    fn which_refuses_paths_and_the_shell_always_resolves() {
        assert!(which("../bin/sh").is_none());
        assert!(which("").is_none());
        assert!(find("shell").unwrap().resolve().is_some());
    }
}
