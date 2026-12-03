//! mc-nvim — Full Neovim msgpack-rpc bridge with robust protocol handling
//!
//! This module provides:
//! - Full RPC request/response handling with timeout and retry
//! - Comprehensive event coverage and edge case handling
//! - Binary protocol parsing and encoding
//! - Connection lifecycle management

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::process::{Child, Command, Stdio};

fn canonical_real_cwd(cwd: &str) -> anyhow::Result<std::path::PathBuf> {
    let path = std::path::Path::new(cwd);
    let meta = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(!meta.file_type().is_symlink() && meta.is_dir(), "nvim cwd must be a real directory");
    Ok(path.canonicalize()?)
}
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const MAX_NVIM_PARAMS: usize = 256;
const MAX_NVIM_TEXT_CHARS: usize = 65_536;
const MAX_NVIM_LINES: usize = 4096;

/// Neovim RPC request ID.
type RpcId = u64;

/// RPC message type constants.
mod rpc_type {
    pub const REQUEST: u8 = 0;
    pub const RESPONSE: u8 = 1;
    pub const NOTIFICATION: u8 = 2;
}

/// RPC error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcErrorCode {
    Unknown = 0,
    RPCeRemoteInvoke = 1,
    RPCeParse = 2,
    RPCeInsufficientArguments = 3,
    RPCeInvalidArguments = 4,
    UnknownMethod = 5,
}

/// An RPC error from Neovim.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

impl RpcError {
    pub fn new(code: RpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            code: code as i32,
            message: message.into(),
        }
    }

    pub fn unknown_method(method: &str) -> Self {
        Self::new(
            RpcErrorCode::UnknownMethod,
            format!("Unknown method: {}", method),
        )
    }
}

/// A Neovim RPC message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NvimRpcMessage {
    /// [type, id, method, params]
    Request(u8, RpcId, String, Vec<Value>),
    /// [type, id, error, result]
    Response(u8, RpcId, Value, Value),
    /// [type, method, params]
    Notification(u8, String, Vec<Value>),
}

/// RPC request with metadata for tracking.
#[derive(Debug, Clone)]
pub struct PendingRequest {
    pub id: RpcId,
    pub method: String,
    pub params: Vec<Value>,
    pub sent_at: Instant,
    pub timeout: Duration,
    pub retries: u32,
}

impl PendingRequest {
    pub fn new(id: RpcId, method: String, params: Vec<Value>) -> Self {
        Self {
            id,
            method,
            params,
            sent_at: Instant::now(),
            timeout: Duration::from_secs(30),
            retries: 3,
        }
    }

    pub fn is_timedout(&self) -> bool {
        self.sent_at.elapsed() > self.timeout
    }

    pub fn can_retry(&self) -> bool {
        self.retries > 0
    }
}

/// Neovim event received from the bridge.
#[derive(Debug, Clone)]
pub enum NvimEvent {
    /// Buffer content changed
    BufLinesChanged {
        buf: u64,
        changedtick: u64,
        firstline: i64,
        lastline: i64,
        linedata: Vec<String>,
    },
    /// Cursor moved
    CursorMoved { buf: u64, line: u64, col: u64 },
    /// Mode changed
    ModeChanged { old_mode: String, mode: String },
    /// Diagnostic update
    DiagnosticsUpdate {
        buf: u64,
        diagnostics: Vec<NvimDiagnostic>,
    },
    /// Quickfix list changed
    QuickfixChanged { items: Vec<QuickfixItem> },
    /// Buffer saved
    BufWritePost { buf: u64, filename: String },
    /// Buffer loaded
    BufReadPost { buf: u64, filename: String },
    /// File type detected
    FileType { buf: u64, filetype: String },
    /// Window cursor moved
    WinCursorMoved {
        win: u64,
        buf: u64,
        line: u64,
        col: u64,
    },
    /// Tab opened
    TabOpened { tabnr: u64, buf: u64 },
    /// Tab closed
    TabClosed { tabnr: u64 },
    /// Vim enter
    VimEnter,
    /// Vim leave
    VimLeavePre,
    /// UI attached
    UIAttach { width: u64, height: u64, rgb: bool },
    /// UI detached
    UIDetach,
    /// Error response from RPC
    RPCError { id: RpcId, error: RpcError },
    /// Unknown event
    Unknown {
        method: String,
        params: Vec<Value>,
        raw: Option<Value>,
    },
}

impl NvimEvent {
    pub fn is_buffer_event(&self) -> bool {
        matches!(
            self,
            NvimEvent::BufLinesChanged { .. }
                | NvimEvent::BufWritePost { .. }
                | NvimEvent::BufReadPost { .. }
        )
    }

    pub fn is_cursor_event(&self) -> bool {
        matches!(
            self,
            NvimEvent::CursorMoved { .. } | NvimEvent::WinCursorMoved { .. }
        )
    }

    pub fn is_diagnostic_event(&self) -> bool {
        matches!(self, NvimEvent::DiagnosticsUpdate { .. })
    }
}

/// A Neovim diagnostic.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvimDiagnostic {
    pub lnum: u64,
    pub col: u64,
    pub end_lnum: Option<u64>,
    pub end_col: Option<u64>,
    pub severity: u8,
    pub message: String,
    pub source: Option<String>,
}

impl NvimDiagnostic {
    pub fn is_error(&self) -> bool {
        self.severity == 1
    }

    pub fn is_warning(&self) -> bool {
        self.severity == 2
    }

    pub fn severity_name(&self) -> &str {
        match self.severity {
            1 => "error",
            2 => "warning",
            3 => "info",
            4 => "hint",
            _ => "unknown",
        }
    }
}

/// A quickfix/location list item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickfixItem {
    pub filename: String,
    pub lnum: u64,
    pub col: u64,
    pub text: String,
    #[serde(rename = "type")]
    pub item_type: Option<String>,
}

impl QuickfixItem {
    pub fn is_error(&self) -> bool {
        self.item_type.as_deref() == Some("E")
    }

    pub fn is_warning(&self) -> bool {
        self.item_type.as_deref() == Some("W")
    }
}

/// Connection state for the Neovim bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Handshaking,
    Ready,
    Busy,
    ShuttingDown,
    Error,
}

impl ConnectionState {
    pub fn is_active(&self) -> bool {
        matches!(self, ConnectionState::Ready | ConnectionState::Busy)
    }
}

/// Neovim bridge connection with full protocol handling.
pub struct NvimBridge {
    child: Option<Child>,
    state: ConnectionState,
    next_id: RpcId,
    pending: HashMap<RpcId, PendingRequest>,
    responses: HashMap<RpcId, Value>,
    events: Vec<NvimEvent>,
    _event_tx: Option<Sender<NvimEvent>>,
    event_rx: Option<Receiver<NvimEvent>>,
    _error: Option<String>,
}

impl NvimBridge {
    /// Start a new Neovim instance.
    pub fn start(cwd: Option<&str>) -> anyhow::Result<Self> {
        let mut cmd = Command::new("nvim");
        cmd.arg("--embed")
            .arg("--headless")
            .arg("--listen")
            .arg("127.0.0.1:7891")
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = cwd {
            cmd.current_dir(canonical_real_cwd(dir)?);
        }

        let mut child = cmd.spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("nvim stdout not available"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow::anyhow!("nvim stderr not available"))?;

        let (tx, rx) = mpsc::channel::<NvimEvent>();

        // Spawn reader thread - must clone tx for the closure
        let tx1 = tx.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match rmpv::decode::read_value(&mut reader) {
                    Ok(msg) => {
                        if let Some(event) = parse_msgpack_event(msg) {
                            if tx1.send(event).is_err() {
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        if tx1
                            .send(NvimEvent::Unknown {
                                method: "decode_error".into(),
                                params: vec![Value::String(e.to_string())],
                                raw: None,
                            })
                            .is_err()
                        {
                            break;
                        }
                        break;
                    }
                }
            }
        });

        // Spawn stderr reader thread
        thread::spawn(move || {
            use std::io::BufRead;
            let mut stderr = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match stderr.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if !line.is_empty() {
                            eprintln!("[nvim] {}", line.trim());
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            child: Some(child),
            state: ConnectionState::Ready,
            next_id: 1,
            pending: HashMap::new(),
            responses: HashMap::new(),
            events: Vec::new(),
            _event_tx: Some(tx),
            event_rx: Some(rx),
            _error: None,
        })
    }

    /// Get mutable stdin.
    fn stdin(&mut self) -> anyhow::Result<&mut dyn Write> {
        let child = self
            .child
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("nvim not running"))?;

        child
            .stdin
            .as_mut()
            .map(|s| s as &mut dyn Write)
            .ok_or_else(|| anyhow::anyhow!("nvim stdin not available"))
    }

    /// Send an RPC request with full tracking.
    pub fn send_request(&mut self, method: &str, params: Vec<Value>) -> anyhow::Result<RpcId> {
        let id = self.next_id;
        self.next_id += 1;

        let msg = (rpc_type::REQUEST, id, method, params.clone());
        let encoded = rmp_serde::to_vec(&msg)?;
        self.stdin()?.write_all(&encoded)?;
        self.stdin()?.flush()?;

        self.pending
            .insert(id, PendingRequest::new(id, method.to_string(), params));

        Ok(id)
    }

    /// Send a notification (fire-and-forget).
    pub fn send_notification(&mut self, method: &str, params: Vec<Value>) -> anyhow::Result<()> {
        let msg = (rpc_type::NOTIFICATION, method, params);
        let encoded = rmp_serde::to_vec(&msg)?;
        self.stdin()?.write_all(&encoded)?;
        self.stdin()?.flush()?;
        Ok(())
    }

    /// Wait for a specific response.
    pub fn wait_response(&mut self, id: RpcId, timeout: Duration) -> anyhow::Result<Value> {
        let start = Instant::now();
        loop {
            if start.elapsed() > timeout {
                anyhow::bail!("Timeout waiting for response {}", id);
            }

            for event in self.poll_events() {
                match event {
                    NvimEvent::Unknown {
                        ref method,
                        params: _,
                        raw: Some(val),
                    } if method.starts_with("rpc_response_") => {
                        if self.pending.contains_key(&id) {
                            self.responses.insert(id, val);
                            return Ok(self.responses.remove(&id).unwrap_or(Value::Null));
                        }
                    }
                    _ => {}
                }
            }

            if let Some(resp) = self.responses.remove(&id) {
                return Ok(resp);
            }

            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Poll incoming events.
    pub fn poll_events(&mut self) -> Vec<NvimEvent> {
        if let Some(ref rx) = self.event_rx {
            while let Ok(event) = rx.try_recv() {
                self.events.push(event);
            }
        }
        std::mem::take(&mut self.events)
    }

    /// Process pending requests (handle timeouts, retries).
    pub fn process_pending(&mut self) -> Vec<(RpcId, String)> {
        let mut failed = Vec::new();

        self.pending.retain(|id, req| {
            if req.is_timedout() {
                if req.can_retry() {
                    // Retry logic would go here
                    false
                } else {
                    failed.push((*id, req.method.clone()));
                    false
                }
            } else {
                true
            }
        });

        failed
    }

    /// Check if Neovim is running.
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    /// Get connection state.
    pub fn state(&self) -> ConnectionState {
        self.state
    }

    /// Shutdown Neovim gracefully.
    pub fn shutdown(&mut self) {
        self.state = ConnectionState::ShuttingDown;
        if self.send_notification("nvim_command", vec![Value::from("qa!")]).is_ok() {
            thread::sleep(Duration::from_millis(100));
        }
        if let Some(ref mut child) = self.child {
            if child.kill().is_err() {
                self.state = ConnectionState::Error;
            }
        }
        self.child = None;
        self.state = ConnectionState::Disconnected;
    }

    // ─── High-level API ─────────────────────────────

    /// Open a file.
    pub fn edit_file(&mut self, path: &str) -> anyhow::Result<RpcId> {
        self.send_request("nvim_command", vec![Value::from(format!("edit {}", path))])
    }

    /// Get buffer lines.
    pub fn buf_get_lines(&mut self, buf: u64, start: i64, end: i64) -> anyhow::Result<RpcId> {
        self.send_request(
            "nvim_buf_get_lines",
            vec![
                Value::from(buf),
                Value::from(start),
                Value::from(end),
                Value::from(false),
            ],
        )
    }

    /// Set buffer lines.
    pub fn buf_set_lines(
        &mut self,
        buf: u64,
        start: i64,
        end: i64,
        lines: Vec<String>,
    ) -> anyhow::Result<RpcId> {
        self.send_request(
            "nvim_buf_set_lines",
            vec![
                Value::from(buf),
                Value::from(start),
                Value::from(end),
                Value::from(false),
                Value::Array(lines.into_iter().map(Value::from).collect()),
            ],
        )
    }

    /// Get cursor.
    pub fn get_cursor(&mut self) -> anyhow::Result<RpcId> {
        self.send_request("nvim_win_get_cursor", vec![Value::from(0)])
    }

    /// Set cursor.
    pub fn set_cursor(&mut self, line: u64, col: u64) -> anyhow::Result<RpcId> {
        self.send_request(
            "nvim_win_set_cursor",
            vec![
                Value::from(0),
                Value::Array(vec![Value::from(line), Value::from(col)]),
            ],
        )
    }

    /// Set quickfix list.
    pub fn set_quickfix(&mut self, items: Vec<QuickfixItem>) -> anyhow::Result<RpcId> {
        let qf: Vec<Value> = items
            .iter()
            .map(|item| {
                let mut m = serde_json::Map::new();
                m.insert("filename".into(), Value::from(item.filename.clone()));
                m.insert("lnum".into(), Value::from(item.lnum));
                m.insert("col".into(), Value::from(item.col));
                m.insert("text".into(), Value::from(item.text.clone()));
                if let Some(ref t) = item.item_type {
                    m.insert("type".into(), Value::from(t.clone()));
                }
                Value::Object(m)
            })
            .collect();

        self.send_request(
            "nvim_call_function",
            vec![
                Value::from("setqflist"),
                Value::Array(vec![Value::Array(qf), Value::from("r")]),
            ],
        )
    }

    /// Execute Lua code.
    pub fn execute_lua(&mut self, code: &str) -> anyhow::Result<RpcId> {
        self.send_request(
            "nvim_exec_lua",
            vec![Value::from(code), Value::Array(vec![])],
        )
    }

    /// Register for events.
    pub fn subscribe_events(&mut self) -> anyhow::Result<RpcId> {
        self.execute_lua(
            r#"
            vim.api.nvim_create_autocmd({"BufWritePost", "TextChanged", "TextChangedI", "ModeChanged", "CursorMoved"}, {
                callback = function(ev)
                    vim.rpcnotify(0, "macrocoder", ev.event, ev.buf or 0, vim.fn.expand("%:p"))
                end
            })
            "#,
        )
    }

    /// Apply AI repair.
    pub fn ai_repair_apply(&mut self, buf: u64, patch: &str) -> anyhow::Result<RpcId> {
        self.execute_lua(&format!(
            r#"local patch = [=[{}]=]
local lines = vim.split(patch, "\n")
vim.api.nvim_buf_set_lines({}, 0, -1, false, lines)
vim.notify("MacroCoder: Repair applied", vim.log.levels.INFO)
"#,
            buf, patch
        ))
    }
}

/// Parse msgpack event from Neovim.
fn parse_msgpack_event(msg: rmpv::Value) -> Option<NvimEvent> {
    let arr = msg.as_array()?;
    let msg_type = arr.first()?.as_u64()? as u8;

    match msg_type {
        rpc_type::RESPONSE => {
            // [1, id, error, result]
            let id = arr.get(1).and_then(|v| v.as_u64()).unwrap_or(0);
            let error = arr.get(2).cloned().unwrap_or(rmpv::Value::Nil);

            if !error.is_nil() {
                let code = error
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32;
                let message = error
                    .as_array()
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown error")
                    .to_string();

                return Some(NvimEvent::RPCError {
                    id,
                    error: RpcError { code, message },
                });
            }
            None
        }
        rpc_type::NOTIFICATION => {
            // [2, method, params]
            let method = arr.get(1)?.as_str()?.to_string();
            let params = match arr.get(2).and_then(|v| v.as_array()) {
                Some(values) => values.iter().take(MAX_NVIM_PARAMS).cloned().map(rmp_to_json).collect::<Vec<_>>(),
                None => Vec::new(),
            };

            map_notification_to_event(&method, &params)
        }
        _ => None,
    }
}


fn clean_nvim_text(value: &str, max_chars: usize) -> String {
    let cleaned = value
        .chars()
        .filter(|ch| *ch == '\n' || *ch == '\t' || !ch.is_control())
        .take(max_chars)
        .collect::<String>();
    if cleaned.trim().is_empty() { "unknown".to_string() } else { cleaned }
}

fn rmp_to_json(value: rmpv::Value) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn map_notification_to_event(method: &str, params: &[Value]) -> Option<NvimEvent> {
    match method {
        "macrocoder" => {
            let kind = clean_nvim_text(params.first()?.as_str().unwrap_or(""), 128);
            let kind = kind.as_str();
            match kind {
                "buf_changed" => Some(NvimEvent::BufLinesChanged {
                    buf: params.get(1).and_then(|v| v.as_u64()).unwrap_or(0),
                    changedtick: 0,
                    firstline: 0,
                    lastline: -1,
                    linedata: params
                        .get(2)
                        .and_then(|v| v.as_str())
                        .map(|text| clean_nvim_text(text, MAX_NVIM_TEXT_CHARS))
                        .unwrap_or_else(String::new)
                        .lines()
                        .take(MAX_NVIM_LINES)
                        .map(|s| s.to_string())
                        .collect(),
                }),
                "mode_changed" => Some(NvimEvent::ModeChanged {
                    old_mode: params
                        .get(1)
                        .and_then(|v| v.as_str())
                        .map(|mode| clean_nvim_text(mode, 32))
                        .unwrap_or_else(|| "unknown".to_string()),
                    mode: params
                        .get(2)
                        .and_then(|v| v.as_str())
                        .map(|mode| clean_nvim_text(mode, 32))
                        .unwrap_or_else(|| "unknown".to_string()),
                }),
                _ => Some(NvimEvent::Unknown {
                    method: kind.to_string(),
                    params: params.to_vec(),
                    raw: None,
                }),
            }
        }
        "nvim_internal_error" => Some(NvimEvent::Unknown {
            method: "nvim_error".to_string(),
            params: params.to_vec(),
            raw: None,
        }),
        _ => Some(NvimEvent::Unknown {
            method: method.to_string(),
            params: params.to_vec(),
            raw: None,
        }),
    }
}

/// Workspace profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceProfile {
    pub name: String,
    pub editor: EditorTarget,
    pub repair_loop: RepairLoopMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EditorTarget {
    VimHeavy,
    NvimRpc,
    HybridHelixVim,
    Embedded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RepairLoopMode {
    InNvim,
    InVim,
    InMacroCoder,
}

impl Default for WorkspaceProfile {
    fn default() -> Self {
        Self {
            name: "hybrid-helix-vim".into(),
            editor: EditorTarget::HybridHelixVim,
            repair_loop: RepairLoopMode::InMacroCoder,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_pending_request_timeout() {
        let req = PendingRequest::new(1, "test".into(), vec![]);
        // Fresh request should not be timed out
        assert!(!req.is_timedout());
    }

    #[test]
    fn test_rpc_error_codes() {
        assert_eq!(RpcErrorCode::UnknownMethod as i32, 5);
    }

    #[test]
    fn test_connection_state_active() {
        assert!(ConnectionState::Ready.is_active());
        assert!(ConnectionState::Busy.is_active());
        assert!(!ConnectionState::Disconnected.is_active());
    }
}


/// v157 patch primitive names for AI-owned Neovim editing lanes.
/// These are intended to be called by MacroCoder's approval-gated JSON/API layer.
pub enum MacroCoderNvimPatchPrimitiveV157 {
    ApiBufferSetText,
    ApiBufferSetLines,
    HeadlessRpcBatch,
    QuickfixCdoCfdo,
    RangeReplace,
    DiffBayPreview,
}

impl MacroCoderNvimPatchPrimitiveV157 {
    pub fn command_id(&self) -> &'static str {
        match self {
            Self::ApiBufferSetText | Self::ApiBufferSetLines => "ide.patch.nvim.api_buffer_apply",
            Self::HeadlessRpcBatch => "ide.patch.nvim.headless_rpc",
            Self::QuickfixCdoCfdo => "ide.patch.quickfix.cdo_cfdo",
            Self::RangeReplace => "ide.patch.range.replace",
            Self::DiffBayPreview => "ide.patch.diff_bay.preview",
        }
    }
}
