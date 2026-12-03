//! mc-lsp — LSP client with real stdio transport (ported from helix-lsp)
//!
//! Provides LSP client + transport for connecting to language servers.
//! stdio transport: spawns the server, sends LSP JSON-RPC messages over stdin,
//! reads responses from stdout.

pub mod query;
pub mod repair;
pub mod transport;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_DIAGNOSTICS_PER_FILE: usize = 2048;

pub use repair::{
    AIRepairResult, RepairLoop, RepairOrchestrator, RepairSeverity, RepairStatus, RepairTarget,
};
pub use transport::{LspMessage, LspTransport};

#[derive(Debug, Clone)]
enum RequestKind {
    Initialize,
    Completion { path: PathBuf },
    Definition { path: PathBuf },
    Hover { path: PathBuf },
}

/// LSP position in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// LSP range in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspRange {
    pub start: Position,
    pub end: Position,
}

/// LSP diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

/// LSP diagnostic.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub range: LspRange,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: Option<String>,
}

/// LSP completion item.
#[derive(Debug, Clone)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub kind: CompletionItemKind,
    pub insert_text: Option<String>,
}

/// LSP completion item kinds.
#[derive(Debug, Clone, Copy)]
pub enum CompletionItemKind {
    Text = 1,
    Method = 2,
    Function = 3,
    Constructor = 4,
    Field = 5,
    Variable = 6,
    Class = 7,
    Interface = 8,
    Module = 9,
    Property = 10,
    Unit = 11,
    Value = 12,
    Enum = 13,
    Keyword = 14,
    Snippet = 15,
    Color = 16,
    File = 17,
    Reference = 18,
    Folder = 19,
    EnumMember = 20,
    Constant = 21,
    Struct = 22,
    Event = 23,
    Operator = 24,
    TypeParameter = 25,
}

/// LSP location.
#[derive(Debug, Clone)]
pub struct Location {
    pub uri: String,
    pub range: LspRange,
}

/// LSP client — connects to a language server.
pub struct LspClient {
    name: String,
    command: String,
    diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
    doc_versions: HashMap<PathBuf, i32>,
    completions_cache: HashMap<PathBuf, Vec<CompletionItem>>,
    definition_cache: HashMap<PathBuf, Location>,
    hover_cache: HashMap<PathBuf, String>,
    transport: Option<LspTransport>,
    request_map: HashMap<u64, RequestKind>,
    running: bool,
}

impl LspClient {
    pub fn new(name: &str, command: &str) -> Self {
        Self {
            name: name.to_string(),
            command: command.to_string(),
            diagnostics: HashMap::new(),
            doc_versions: HashMap::new(),
            completions_cache: HashMap::new(),
            definition_cache: HashMap::new(),
            hover_cache: HashMap::new(),
            transport: None,
            request_map: HashMap::new(),
            running: false,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Start the language server process.
    pub fn start(&mut self) -> anyhow::Result<()> {
        log::info!("Starting LSP client: {} ({})", self.name, self.command);
        let mut parts = self.command.split_whitespace();
        let program = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("empty LSP command for {}", self.name))?;
        let args: Vec<&str> = parts.collect();
        let mut transport = LspTransport::spawn(program, &args)?;
        let root = std::env::current_dir()
            .map(|p| path_to_uri(&p))
            .unwrap_or_else(|err| {
                log::warn!("failed to resolve current directory for LSP root: {}", err);
                "file:///".to_string()
            });
        let init_id = transport.initialize(&root)?;
        self.request_map.insert(init_id, RequestKind::Initialize);
        transport.initialized()?;
        self.transport = Some(transport);
        self.running = true;
        Ok(())
    }

    /// Stop the language server process.
    pub fn stop(&mut self) {
        log::info!("Stopping LSP client: {}", self.name);
        if let Some(transport) = self.transport.as_mut() {
            if let Err(err) = transport.shutdown() {
                log::warn!("LSP transport shutdown failed for {}: {}", self.name, err);
            }
        }
        self.transport = None;
        self.request_map.clear();
        self.completions_cache.clear();
        self.definition_cache.clear();
        self.hover_cache.clear();
        self.doc_versions.clear();
        self.running = false;
    }

    /// Get diagnostics for a file.
    pub fn diagnostics(&self, path: &Path) -> &[Diagnostic] {
        self.diagnostics
            .get(path)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Update diagnostics for a file.
    pub fn update_diagnostics(&mut self, path: PathBuf, diags: Vec<Diagnostic>) {
        self.diagnostics.insert(path, diags);
    }

    pub fn open_document(&mut self, path: &Path, language: &str, text: &str) -> anyhow::Result<()> {
        let uri = path_to_uri(path);
        let version = self.doc_versions.entry(path.to_path_buf()).or_insert(1);
        if let Some(transport) = self.transport.as_mut() {
            transport.did_open(&uri, language, *version, text)?;
            return Ok(());
        }
        anyhow::bail!("LSP transport not running")
    }

    pub fn did_change_document(&mut self, path: &Path, text: &str) -> anyhow::Result<()> {
        let uri = path_to_uri(path);
        let version = self.doc_versions.entry(path.to_path_buf()).or_insert(1);
        *version += 1;
        if let Some(transport) = self.transport.as_mut() {
            transport.did_change(&uri, *version, text)?;
            return Ok(());
        }
        anyhow::bail!("LSP transport not running")
    }

    /// Request completions for a position.
    pub fn completions(&mut self, path: &Path, pos: Position) -> Vec<CompletionItem> {
        if let Some(transport) = self.transport.as_mut() {
            let uri = path_to_uri(path);
            if let Ok(id) = transport.completion(&uri, pos.line, pos.character) {
                self.request_map.insert(
                    id,
                    RequestKind::Completion {
                        path: path.to_path_buf(),
                    },
                );
                if let Err(err) = self.await_response(id, Duration::from_secs(2)) {
                    log::debug!("LSP response wait failed for request {}: {}", id, err);
                }
                if let Some(items) = self.completions_cache.get(path) {
                    return items.clone();
                }
            }
        }
        Vec::new()
    }

    /// Request go-to-definition.
    pub fn definition(&mut self, path: &Path, pos: Position) -> Option<Location> {
        if let Some(transport) = self.transport.as_mut() {
            let uri = path_to_uri(path);
            if let Ok(id) = transport.definition(&uri, pos.line, pos.character) {
                self.request_map.insert(
                    id,
                    RequestKind::Definition {
                        path: path.to_path_buf(),
                    },
                );
                if let Err(err) = self.await_response(id, Duration::from_secs(2)) {
                    log::debug!("LSP response wait failed for request {}: {}", id, err);
                }
                return self.definition_cache.get(path).cloned();
            }
        }
        None
    }

    /// Request hover information.
    pub fn hover(&mut self, path: &Path, pos: Position) -> Option<String> {
        if let Some(transport) = self.transport.as_mut() {
            let uri = path_to_uri(path);
            if let Ok(id) = transport.hover(&uri, pos.line, pos.character) {
                self.request_map.insert(
                    id,
                    RequestKind::Hover {
                        path: path.to_path_buf(),
                    },
                );
                if let Err(err) = self.await_response(id, Duration::from_secs(2)) {
                    log::debug!("LSP response wait failed for request {}: {}", id, err);
                }
                return self.hover_cache.get(path).cloned();
            }
        }
        None
    }

    fn await_response(&mut self, target_id: u64, timeout: Duration) -> anyhow::Result<()> {
        let start = Instant::now();
        while start.elapsed() < timeout {
            let msg = {
                let transport = self
                    .transport
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("LSP transport missing"))?;
                transport.read_message()?
            };

            if let Some(method) = msg.method.as_deref() {
                if method == "textDocument/publishDiagnostics" {
                    if let Some(params) = msg.params {
                        self.handle_diagnostics_notification(&params);
                    }
                }
                continue;
            }

            if let Some(id) = msg.id {
                if let Some(kind) = self.request_map.remove(&id) {
                    if let Some(result) = msg.result {
                        self.handle_response(kind.clone(), result);
                    }
                    if id == target_id {
                        return Ok(());
                    }
                }
            }
        }
        anyhow::bail!("timed out waiting for LSP response {}", target_id)
    }

    fn handle_response(&mut self, kind: RequestKind, result: serde_json::Value) {
        match kind {
            RequestKind::Completion { path } => {
                if let Some(items) = parse_completion_result(&result) {
                    self.completions_cache.insert(path, items);
                }
            }
            RequestKind::Definition { path } => {
                if let Some(loc) = parse_definition_result(&result) {
                    self.definition_cache.insert(path, loc);
                }
            }
            RequestKind::Hover { path } => {
                if let Some(text) = parse_hover_result(&result) {
                    self.hover_cache.insert(path, text);
                }
            }
            RequestKind::Initialize => {}
        }
    }

    fn handle_diagnostics_notification(&mut self, params: &serde_json::Value) {
        let Some(uri) = params.get("uri").and_then(|v| v.as_str()) else {
            return;
        };
        let Some(path) = uri_to_path(uri) else {
            return;
        };
        let diagnostics = match params.get("diagnostics").and_then(|v| v.as_array()) {
            Some(arr) => arr.iter().take(MAX_DIAGNOSTICS_PER_FILE).filter_map(parse_diagnostic).collect::<Vec<Diagnostic>>(),
            None => Vec::new(),
        };
        self.diagnostics.insert(path, diagnostics);
    }
}

fn path_to_uri(path: &Path) -> String {
    match path.to_str() {
        Some(path) => format!("file://{}", path),
        None => {
            log::warn!("refusing lossy file URI for non-UTF8 LSP path: {:?}", path);
            "file:///non-utf8-path".to_string()
        }
    }
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    uri.strip_prefix("file://").map(PathBuf::from)
}

fn parse_diagnostic(value: &serde_json::Value) -> Option<Diagnostic> {
    let range = value.get("range")?;
    let start = range.get("start")?;
    let end = range.get("end")?;
    let severity_num = value.get("severity").and_then(|v| v.as_u64()).unwrap_or(3);
    let severity = match severity_num {
        1 => DiagnosticSeverity::Error,
        2 => DiagnosticSeverity::Warning,
        4 => DiagnosticSeverity::Hint,
        _ => DiagnosticSeverity::Information,
    };
    Some(Diagnostic {
        range: LspRange {
            start: Position {
                line: start.get("line")?.as_u64()? as u32,
                character: start.get("character")?.as_u64()? as u32,
            },
            end: Position {
                line: end.get("line")?.as_u64()? as u32,
                character: end.get("character")?.as_u64()? as u32,
            },
        },
        severity,
        message: value.get("message")?.as_str()?.to_string(),
        source: value
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    })
}

fn parse_completion_result(result: &serde_json::Value) -> Option<Vec<CompletionItem>> {
    let items = if let Some(arr) = result.as_array() {
        arr
    } else {
        result.get("items")?.as_array()?
    };
    let mapped = items
        .iter()
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?.to_string();
            Some(CompletionItem {
                label,
                detail: item
                    .get("detail")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                documentation: item
                    .get("documentation")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                kind: CompletionItemKind::Text,
                insert_text: item
                    .get("insertText")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            })
        })
        .collect::<Vec<_>>();
    Some(mapped)
}

fn parse_definition_result(result: &serde_json::Value) -> Option<Location> {
    let first = if let Some(arr) = result.as_array() {
        arr.first()?
    } else {
        result
    };
    let uri = first.get("uri")?.as_str()?.to_string();
    let range = first.get("range")?;
    let start = range.get("start")?;
    Some(Location {
        uri,
        range: LspRange {
            start: Position {
                line: start.get("line")?.as_u64()? as u32,
                character: start.get("character")?.as_u64()? as u32,
            },
            end: Position {
                line: range.get("end")?.get("line")?.as_u64()? as u32,
                character: range.get("end")?.get("character")?.as_u64()? as u32,
            },
        },
    })
}

fn parse_hover_result(result: &serde_json::Value) -> Option<String> {
    let text = if let Some(contents) = result.get("contents") {
        if let Some(s) = contents.as_str() {
            s.to_string()
        } else if let Some(v) = contents.get("value").and_then(|v| v.as_str()) {
            v.to_string()
        } else {
            contents.to_string()
        }
    } else {
        return None;
    };
    Some(text)
}

/// LSP manager — manages multiple language clients.
pub struct LspManager {
    clients: HashMap<String, LspClient>,
}

impl LspManager {
    pub fn new() -> Self {
        Self {
            clients: HashMap::new(),
        }
    }

    pub fn register(&mut self, language: &str, client: LspClient) {
        self.clients.insert(language.to_string(), client);
    }

    pub fn get(&self, language: &str) -> Option<&LspClient> {
        self.clients.get(language)
    }

    pub fn get_mut(&mut self, language: &str) -> Option<&mut LspClient> {
        self.clients.get_mut(language)
    }

    pub fn start_all(&mut self) -> anyhow::Result<()> {
        for (lang, client) in self.clients.iter_mut() {
            log::info!("Starting LSP for {}", lang);
            client.start()?;
        }
        Ok(())
    }

    pub fn stop_all(&mut self) {
        for client in self.clients.values_mut() {
            client.stop();
        }
    }

    pub fn open_document(
        &mut self,
        language: &str,
        path: &Path,
        text: &str,
    ) -> anyhow::Result<()> {
        let client = self
            .clients
            .get_mut(language)
            .ok_or_else(|| anyhow::anyhow!("no LSP registered for {}", language))?;
        client.open_document(path, language, text)
    }

    pub fn did_change_document(
        &mut self,
        language: &str,
        path: &Path,
        text: &str,
    ) -> anyhow::Result<()> {
        let client = self
            .clients
            .get_mut(language)
            .ok_or_else(|| anyhow::anyhow!("no LSP registered for {}", language))?;
        client.did_change_document(path, text)
    }
}

impl Default for LspManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_lsp_client_basic()  -> Result<(), Box<dyn std::error::Error>> {
        let mut client = LspClient::new("rust-analyzer", "rust-analyzer");
        assert!(!client.is_running());
        client.start()?;
        assert!(client.is_running());
        client.stop();
        assert!(!client.is_running());
    
        Ok(())}

    #[test]
    fn test_lsp_manager()  -> Result<(), Box<dyn std::error::Error>> {
        let mut manager = LspManager::new();
        manager.register("rust", LspClient::new("rust-analyzer", "rust-analyzer"));
        manager.register("python", LspClient::new("pyright", "pyright"));

        assert!(manager.get("rust").is_some());
        assert!(manager.get("python").is_some());
        assert!(manager.get("go").is_none());
    
        Ok(())}

    #[test]
    fn test_diagnostics()  -> Result<(), Box<dyn std::error::Error>> {
        let mut client = LspClient::new("rust-analyzer", "rust-analyzer");
        let path = Path::new("/test.rs");

        client.update_diagnostics(
            path.to_path_buf(),
            vec![Diagnostic {
                range: LspRange {
                    start: Position {
                        line: 0,
                        character: 0,
                    },
                    end: Position {
                        line: 0,
                        character: 5,
                    },
                },
                severity: DiagnosticSeverity::Error,
                message: "missing semicolon".into(),
                source: Some("rust-analyzer".into()),
            }],
        );

        let diags = client.diagnostics(path);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.first().ok_or("missing diagnostic")?.message, "missing semicolon");
    
        Ok(())}
}
