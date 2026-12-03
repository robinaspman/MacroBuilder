//! mc-terminal — PTY session management for MacroCoder IDE
//!
//! Per-tab terminal sessions: vim, nvim, build shell, test shell.
//! Supports:
//! - Spawn/capture child process output
//! - Session persistence (save/restore commands per workspace)
//! - Named sessions (vim, nvim, build, test)
//! - Sandbox command allowlist for safety
//! - Action logging for audit/replay

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use mc_rpc::terminal::{TermId, TerminalProfile};
use serde::{Deserialize, Serialize};

const READ_BUFFER_SIZE: usize = 0x10_0000;

const MAX_TERMINAL_AUDIT_BYTES: usize = 1024 * 1024;
const MAX_TERMINAL_COMMAND_HISTORY: usize = 512;
const MAX_TERMINAL_INPUT_BYTES: usize = 64 * 1024;
const MAX_TERMINAL_ACTION_LOG: usize = 4096;

fn terminal_epoch_secs() -> String {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_secs().to_string(),
        Err(_) => "0".to_string(),
    }
}

fn bound_terminal_text(input: &str, max_bytes: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_bytes));
    for ch in input.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            out.push_str("...[truncated]");
            break;
        }
        out.push(if ch.is_control() && ch != '\n' && ch != '\t' { ' ' } else { ch });
    }
    out
}


fn validate_child_program(program: &str) -> anyhow::Result<()> {
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.as_bytes().contains(&0)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || !trimmed.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        anyhow::bail!("unsafe terminal child program rejected");
    }
    Ok(())
}

fn is_safe_env_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(key, "LD_PRELOAD" | "LD_LIBRARY_PATH" | "DYLD_INSERT_LIBRARIES" | "BASH_ENV" | "ENV" | "RUSTC_WRAPPER")
}

fn is_safe_env_value(value: &str) -> bool {
    value.len() <= 4096 && !value.as_bytes().contains(&0)
}

fn canonical_real_dir(path: &str) -> anyhow::Result<std::path::PathBuf> {
    let p = std::path::Path::new(path);
    let meta = std::fs::symlink_metadata(p)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        anyhow::bail!("terminal cwd must be a real directory");
    }
    Ok(p.canonicalize()?)
}

fn write_terminal_text_atomic(path: &std::path::Path, contents: &str) -> anyhow::Result<()> {
    use std::io::Write;
    if contents.len() > MAX_TERMINAL_AUDIT_BYTES {
        anyhow::bail!("terminal audit artifact exceeds size limit");
    }
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("terminal audit target has no parent"))?;
    reject_terminal_symlink_components(parent)?;
    std::fs::create_dir_all(parent)?;
    reject_terminal_symlink_components(parent)?;
    let canonical_parent = parent.canonicalize()?;
    let parent_meta = std::fs::symlink_metadata(parent)?;
    if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() {
        anyhow::bail!("unsafe terminal audit parent rejected");
    }
    let file_name = path.file_name().ok_or_else(|| anyhow::anyhow!("terminal audit target has no filename"))?;
    let final_path = canonical_parent.join(file_name);
    if final_path.exists() {
        let meta = std::fs::symlink_metadata(&final_path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            anyhow::bail!("unsafe terminal audit target rejected");
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let tmp = canonical_parent.join(format!(".{}.{}.{}.tmp", file_name.to_string_lossy(), std::process::id(), stamp));
    reject_terminal_symlink_components(&tmp)?;
    if tmp.exists() {
        anyhow::bail!("terminal audit temp path already exists");
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write_result = (|| -> anyhow::Result<()> {
        let mut file = opts.open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &final_path)?;
        if let Ok(parent_file) = std::fs::OpenOptions::new().read(true).open(&canonical_parent) {
            let _ = parent_file.sync_all();
        }
        Ok(())
    })();
    if let Err(err) = write_result {
        cleanup_terminal_temp(&tmp)?;
        return Err(err);
    }
    Ok(())
}

fn reject_terminal_symlink_components(path: &std::path::Path) -> anyhow::Result<()> {
    let mut cursor = std::path::PathBuf::new();
    for component in path.components() {
        cursor.push(component.as_os_str());
        if cursor.exists() {
            let meta = std::fs::symlink_metadata(&cursor)?;
            if meta.file_type().is_symlink() {
                anyhow::bail!("terminal audit symlink component rejected");
            }
        }
    }
    Ok(())
}

fn cleanup_terminal_temp(path: &std::path::Path) -> anyhow::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => Ok(std::fs::remove_file(path)?),
        Ok(_) => anyhow::bail!("refused to remove unsafe terminal audit temp"),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}


/// Session type — controls behavior and allowlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionType {
    Shell,
    Vim,
    Nvim,
    Build,
    Test,
    Custom(String),
}

impl SessionType {
    pub fn label(&self) -> &str {
        match self {
            Self::Shell => "shell",
            Self::Vim => "vim",
            Self::Nvim => "nvim",
            Self::Build => "build",
            Self::Test => "test",
            Self::Custom(name) => name,
        }
    }
}

/// Sandbox allowlist for external editor commands.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxConfig {
    pub allowed_commands: Vec<String>,
    pub log_dir: Option<String>,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            allowed_commands: vec![
                "vim".into(),
                "nvim".into(),
                "git".into(),
                "cargo".into(),
                "rustc".into(),
                "make".into(),
                "ls".into(),
                "cat".into(),
                "grep".into(),
                "find".into(),
                "diff".into(),
                "patch".into(),
                "sh".into(),
                "bash".into(),
            ],
            log_dir: None,
        }
    }
}

impl SandboxConfig {
    pub fn is_allowed(&self, command: &str) -> bool {
        self.allowed_commands.iter().any(|c| c == command)
    }
}

/// A persisted terminal session record (for workspace recovery).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub term_id: TermId,
    pub session_type: SessionType,
    pub command: String,
    pub cwd: String,
    pub timestamp: String,
}

/// Action log entry for audit/replay.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionLogEntry {
    pub session_id: TermId,
    pub action: String,
    pub timestamp: String,
    pub success: bool,
}

/// A terminal instance (wraps Child process + state).
pub struct Terminal {
    term_id: TermId,
    session_type: SessionType,
    child: Child,
    command_history: Vec<String>,
}

impl Terminal {
    pub fn new(
        term_id: TermId,
        profile: TerminalProfile,
        _width: usize,
        _height: usize,
    ) -> anyhow::Result<Terminal> {
        let shell = profile.command.unwrap_or_else(|| "sh".to_string());
        validate_child_program(&shell)?;
        let mut cmd = Command::new(&shell);

        if let Some(args) = profile.arguments {
            if args.iter().any(|arg| arg.len() > 4096 || arg.as_bytes().contains(&0)) {
                anyhow::bail!("unsafe terminal argument rejected");
            }
            cmd.args(&args);
        } else {
            cmd.arg("-c").arg("exec $SHELL");
        }

        if let Some(dir) = &profile.workdir {
            if std::path::Path::new(dir).exists() {
                cmd.current_dir(canonical_real_dir(dir)?);
            }
        }

        cmd.env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1");
        if let Some(env) = profile.env {
            for (key, value) in env {
                if is_safe_env_key(&key) && is_safe_env_value(&value) {
                    cmd.env(key, value);
                }
            }
        }

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let child = cmd.spawn()?;

        Ok(Terminal {
            term_id,
            session_type: SessionType::Shell,
            child,
            command_history: Vec::new(),
        })
    }

    /// Spawn a terminal with a specific program and args.
    pub fn spawn(
        term_id: TermId,
        session_type: SessionType,
        program: &str,
        args: &[&str],
        cwd: Option<&str>,
    ) -> anyhow::Result<Terminal> {
        validate_child_program(program)?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1");
        if let Some(dir) = cwd {
            cmd.current_dir(canonical_real_dir(dir)?);
        }
        let child = cmd.spawn()?;

        Ok(Terminal {
            term_id,
            session_type,
            child,
            command_history: Vec::new(),
        })
    }

    /// Spawn nvim --embed for RPC bridge.
    pub fn spawn_nvim_embed(term_id: TermId, cwd: Option<&str>) -> anyhow::Result<Terminal> {
        Self::spawn(
            term_id,
            SessionType::Nvim,
            "nvim",
            &["--embed", "--headless"],
            cwd,
        )
    }

    /// Spawn vim with a file.
    pub fn spawn_vim(term_id: TermId, file: &str, cwd: Option<&str>) -> anyhow::Result<Terminal> {
        Self::spawn(term_id, SessionType::Vim, "vim", &[file], cwd)
    }

    pub fn run<F>(&mut self, on_output: F)
    where
        F: Fn(TermId, Vec<u8>) + Send + Sync + 'static,
    {
        let term_id = self.term_id;
        let on_output = Arc::new(on_output);

        let stdout = match self.child.stdout.take() {
            Some(s) => s,
            None => {
                log::warn!("Terminal child process has no stdout, closing read loop");
                return;
            }
        };
        let on_output_clone = on_output.clone();

        let _reader = std::thread::spawn(move || {
            let mut stdout = stdout;
            let mut buf = [0u8; READ_BUFFER_SIZE];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        on_output_clone(term_id, buf[..n].to_vec());
                    }
                    Err(_) => break,
                }
            }
        });

        loop {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(Some(_status)) = self.child.try_wait() {
                break;
            }
        }
    }

    pub fn send_input(&mut self, data: Vec<u8>) -> anyhow::Result<()> {
        if data.len() > MAX_TERMINAL_INPUT_BYTES || data.iter().any(|b| *b == 0) {
            anyhow::bail!("terminal input rejected by bounds guard");
        }
        if let Some(ref mut stdin) = self.child.stdin {
            stdin.write_all(&data)?;
            stdin.flush()?;
        }
        Ok(())
    }

    pub fn write_str(&mut self, input: &str) -> anyhow::Result<()> {
        let bounded = bound_terminal_text(input, MAX_TERMINAL_INPUT_BYTES);
        self.send_input(bounded.as_bytes().to_vec())?;
        self.command_history.push(bounded);
        if self.command_history.len() > MAX_TERMINAL_COMMAND_HISTORY {
            let excess = self.command_history.len().saturating_sub(MAX_TERMINAL_COMMAND_HISTORY);
            self.command_history.drain(0..excess);
        }
        Ok(())
    }

    pub fn resize(&mut self, _width: u16, _height: u16) -> anyhow::Result<()> {
        Ok(())
    }

    pub fn is_running(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => false,
            Ok(None) => true,
            Err(_) => false,
        }
    }

    pub fn wait(&mut self) -> anyhow::Result<std::process::ExitStatus> {
        Ok(self.child.wait()?)
    }

    pub fn shutdown(&mut self) {
        if let Err(err) = self.child.kill() {
            log::warn!("terminal child kill failed for {:?}: {}", self.term_id, err);
        }
    }

    pub fn term_id(&self) -> TermId {
        self.term_id
    }

    pub fn session_type(&self) -> &SessionType {
        &self.session_type
    }

    pub fn command_history(&self) -> &[String] {
        &self.command_history
    }

    pub fn to_record(&self) -> SessionRecord {
        SessionRecord {
            term_id: self.term_id,
            session_type: self.session_type.clone(),
            command: self.command_history.last().cloned().unwrap_or_else(|| "<empty>".to_string()),
            cwd: String::new(),
            timestamp: terminal_epoch_secs(),
        }
    }
}

/// Terminal session manager — manages multiple per-tab sessions.
pub struct TerminalManager {
    next_id: u64,
    terminals: HashMap<TermId, Terminal>,
    sandbox: SandboxConfig,
    action_log: Vec<ActionLogEntry>,
}

impl TerminalManager {
    pub fn new(sandbox: SandboxConfig) -> Self {
        Self {
            next_id: 1,
            terminals: HashMap::new(),
            sandbox,
            action_log: Vec::new(),
        }
    }

    fn next_id(&mut self) -> TermId {
        let id = self.next_id;
        self.next_id += 1;
        TermId(id)
    }

    /// Spawn a shell session.
    pub fn spawn_shell(&mut self, cwd: Option<&str>) -> anyhow::Result<TermId> {
        let id = self.next_id();
        let terminal = Terminal::spawn(id, SessionType::Shell, "bash", &[], cwd)?;
        self.terminals.insert(id, terminal);
        self.log_action(id, "spawn_shell", true);
        Ok(id)
    }

    /// Spawn a vim session with a file.
    pub fn spawn_vim(&mut self, file: &str, cwd: Option<&str>) -> anyhow::Result<TermId> {
        if !self.sandbox.is_allowed("vim") {
            return Err(anyhow::anyhow!("vim not in sandbox allowlist"));
        }
        let id = self.next_id();
        let terminal = Terminal::spawn_vim(id, file, cwd)?;
        self.terminals.insert(id, terminal);
        self.log_action(id, &format!("spawn_vim:{}", file), true);
        Ok(id)
    }

    /// Spawn an embedded Neovim (--embed) for RPC bridge.
    pub fn spawn_nvim_embed(&mut self, cwd: Option<&str>) -> anyhow::Result<TermId> {
        if !self.sandbox.is_allowed("nvim") {
            return Err(anyhow::anyhow!("nvim not in sandbox allowlist"));
        }
        let id = self.next_id();
        let terminal = Terminal::spawn_nvim_embed(id, cwd)?;
        self.terminals.insert(id, terminal);
        self.log_action(id, "spawn_nvim_embed", true);
        Ok(id)
    }

    /// Spawn a build session.
    pub fn spawn_build(&mut self, command: &str, cwd: Option<&str>) -> anyhow::Result<TermId> {
        let id = self.next_id();
        let terminal = Terminal::spawn(id, SessionType::Build, "bash", &["-c", command], cwd)?;
        self.terminals.insert(id, terminal);
        self.log_action(id, &format!("spawn_build:{}", command), true);
        Ok(id)
    }

    /// Spawn a test session.
    pub fn spawn_test(&mut self, command: &str, cwd: Option<&str>) -> anyhow::Result<TermId> {
        let id = self.next_id();
        let terminal = Terminal::spawn(id, SessionType::Test, "bash", &["-c", command], cwd)?;
        self.terminals.insert(id, terminal);
        self.log_action(id, &format!("spawn_test:{}", command), true);
        Ok(id)
    }

    /// Get a terminal by ID.
    pub fn get(&mut self, id: TermId) -> Option<&mut Terminal> {
        self.terminals.get_mut(&id)
    }

    /// Kill and remove a terminal.
    pub fn kill_terminal(&mut self, id: TermId) -> anyhow::Result<()> {
        if let Some(terminal) = self.terminals.get_mut(&id) {
            terminal.shutdown();
            self.terminals.remove(&id);
            self.log_action(id, "kill", true);
        }
        Ok(())
    }

    /// List all active terminal IDs.
    pub fn terminal_ids(&self) -> Vec<TermId> {
        self.terminals.keys().copied().collect()
    }

    /// List session labels.
    pub fn terminal_labels(&self) -> Vec<(TermId, &str)> {
        self.terminals
            .iter()
            .map(|(id, t)| (*id, t.session_type.label()))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.terminals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.terminals.is_empty()
    }

    /// Export all sessions for persistence.
    pub fn export_records(&self) -> Vec<SessionRecord> {
        self.terminals.values().map(|t| t.to_record()).collect()
    }

    /// Get action log.
    pub fn action_log(&self) -> &[ActionLogEntry] {
        &self.action_log
    }

    /// Write action log to disk.
    pub fn write_action_log(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(&self.action_log)?;
        write_terminal_text_atomic(path, &json)?;
        Ok(())
    }

    fn log_action(&mut self, session_id: TermId, action: &str, success: bool) {
        self.action_log.push(ActionLogEntry {
            session_id,
            action: action.to_string(),
            timestamp: terminal_epoch_secs(),
            success,
        });
        if self.action_log.len() > MAX_TERMINAL_ACTION_LOG {
            let excess = self.action_log.len().saturating_sub(MAX_TERMINAL_ACTION_LOG);
            self.action_log.drain(0..excess);
        }
    }
}

impl Default for TerminalManager {
    fn default() -> Self {
        Self::new(SandboxConfig::default())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_sandbox_allowlist()  -> Result<(), Box<dyn std::error::Error>> {
        let sandbox = SandboxConfig::default();
        assert!(sandbox.is_allowed("vim"));
        assert!(sandbox.is_allowed("nvim"));
        assert!(sandbox.is_allowed("cargo"));
        assert!(sandbox.is_allowed("git"));
        assert!(!sandbox.is_allowed("rm"));
        assert!(!sandbox.is_allowed("curl"));
    
        Ok(())}

    #[test]
    fn test_session_type_label()  -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(SessionType::Shell.label(), "shell");
        assert_eq!(SessionType::Vim.label(), "vim");
        assert_eq!(SessionType::Nvim.label(), "nvim");
        assert_eq!(SessionType::Build.label(), "build");
        assert_eq!(SessionType::Test.label(), "test");
    
        Ok(())}

    #[test]
    fn test_manager_basic()  -> Result<(), Box<dyn std::error::Error>> {
        let mut mgr = TerminalManager::default();
        let id = mgr.spawn_shell(None)?;
        assert_eq!(mgr.len(), 1);
        assert!(!mgr.is_empty());
        assert_eq!(mgr.terminal_ids(), vec![id]);
        mgr.kill_terminal(id)?;
        assert_eq!(mgr.len(), 0);
    
        Ok(())}

    #[test]
    fn test_action_log()  -> Result<(), Box<dyn std::error::Error>> {
        let mut mgr = TerminalManager::default();
        let id = mgr.spawn_shell(None)?;
        assert_eq!(mgr.action_log().len(), 1);
        assert_eq!(mgr.action_log().first().ok_or("missing first action")?.action, "spawn_shell");
        mgr.kill_terminal(id)?;
        assert_eq!(mgr.action_log().len(), 2);
    
        Ok(())}

    #[test]
    fn test_export_records()  -> Result<(), Box<dyn std::error::Error>> {
        let mut mgr = TerminalManager::default();
        let _id = mgr.spawn_shell(None)?;
        let records = mgr.export_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records.first().ok_or("missing first terminal record")?.session_type, SessionType::Shell);
    
        Ok(())}

    #[test]
    fn test_nvim_blocked_by_sandbox()  -> Result<(), Box<dyn std::error::Error>> {
        let sandbox = SandboxConfig {
            allowed_commands: vec!["vim".into()],
            ..Default::default()
        };
        let mut mgr = TerminalManager::new(sandbox);
        let result = mgr.spawn_nvim_embed(None);
        assert!(result.is_err());
    
        Ok(())}

    #[test]
    fn test_terminal_spawn()  -> Result<(), Box<dyn std::error::Error>> {
        let profile = TerminalProfile::default();
        let mut terminal = Terminal::new(TermId(1), profile, 80, 24)?;
        assert!(terminal.is_running());
        terminal.shutdown();
    
        Ok(())}

    #[test]
    fn test_terminal_labels()  -> Result<(), Box<dyn std::error::Error>> {
        let mut mgr = TerminalManager::default();
        let id1 = mgr.spawn_shell(None)?;
        let labels = mgr.terminal_labels();
        assert_eq!(labels.first().ok_or("missing terminal label")?.1, "shell");
        mgr.kill_terminal(id1)?;
    
        Ok(())}
}
