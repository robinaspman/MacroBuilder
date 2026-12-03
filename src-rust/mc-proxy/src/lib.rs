//! mc-proxy — Remote proxy (adapted from lapce-proxy)
//!
//! The proxy runs on a remote server (e.g., Hetzner) and handles:
//! - Buffer management and sync
//! - File system operations
//! - LSP client connections
//! - Terminal management

use mc_editor::Buffer;
use mc_rpc::{BufferId, BusFrame, FileNodeItem, TermId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const MAX_PROXY_TEXT_BYTES: usize = 512 * 1024;
const MAX_PROXY_SEARCH_MATCHES: usize = 8192;

fn safe_env_path(name: &str) -> Option<PathBuf> {
    std::env::var(name).ok().and_then(|value| {
        if value.is_empty() || value.len() > 4096 || value.as_bytes().contains(&0) {
            None
        } else {
            Some(PathBuf::from(value))
        }
    })
}


fn reject_symlink_components(path: &Path) -> std::io::Result<()> {
    let mut cursor = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => cursor.push(component.as_os_str()),
            Component::Normal(part) => {
                cursor.push(part);
                if cursor.exists() {
                    let meta = std::fs::symlink_metadata(&cursor)?;
                    if meta.file_type().is_symlink() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "symlink path component rejected",
                        ));
                    }
                }
            }
            Component::ParentDir => {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "parent traversal rejected"));
            }
        }
    }
    Ok(())
}

fn read_proxy_text_bounded(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    reject_symlink_components(path)?;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if meta.len() > MAX_PROXY_TEXT_BYTES as u64 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file exceeds proxy read limit"));
    }
    let file = std::fs::OpenOptions::new().read(true).open(path)?;
    let after = file.metadata()?;
    if !after.is_file() || after.len() > MAX_PROXY_TEXT_BYTES as u64 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file changed during read"));
    }
    let mut buf = Vec::new();
    file.take(MAX_PROXY_TEXT_BYTES as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > MAX_PROXY_TEXT_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "streaming read limit exceeded"));
    }
    String::from_utf8(buf).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "file is not UTF-8"))
}

fn write_proxy_text_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    if contents.len() > MAX_PROXY_TEXT_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "proxy write exceeds limit"));
    }
    if let Some(parent) = path.parent() {
        reject_symlink_components(parent)?;
        std::fs::create_dir_all(parent)?;
        reject_symlink_components(parent)?;
    }
    if path.exists() {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "unsafe proxy write target"));
        }
    }
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), proxy_epoch_millis()));
    reject_symlink_components(&tmp)?;
    if std::fs::symlink_metadata(&tmp).map(|meta| meta.file_type().is_symlink()).unwrap_or(false) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy temp path is symlinked"));
    }
    if tmp.exists() {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "proxy temp path already exists"));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    drop(file);
    if let Err(err) = std::fs::rename(&tmp, path) {
        cleanup_proxy_temp(&tmp)?;
        return Err(err);
    }
    Ok(())
}

fn create_proxy_directory(path: &Path) -> std::io::Result<()> {
    reject_symlink_components(path)?;
    std::fs::create_dir_all(path)?;
    reject_symlink_components(path)?;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "unsafe proxy directory target"));
    }
    Ok(())
}

fn read_proxy_directory(path: &Path) -> std::io::Result<Vec<FileNodeItem>> {
    reject_symlink_components(path)?;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular directory"));
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let entry_path = entry.path();
        reject_symlink_components(&entry_path)?;
        let meta = std::fs::symlink_metadata(&entry_path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        entries.push(FileNodeItem::new(entry_path, meta.is_dir()));
    }
    Ok(entries)
}

fn rename_proxy_path(from: &Path, to: &Path) -> std::io::Result<()> {
    reject_symlink_components(from)?;
    if let Some(parent) = to.parent() {
        reject_symlink_components(parent)?;
    }
    if std::fs::symlink_metadata(from).map(|meta| meta.file_type().is_symlink()).unwrap_or(false) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy rename source is symlinked"));
    }
    if std::fs::symlink_metadata(to).map(|meta| meta.file_type().is_symlink()).unwrap_or(false) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy rename target is symlinked"));
    }
    std::fs::rename(from, to)
}

fn trash_proxy_path(path: &Path) -> std::io::Result<PathBuf> {
    reject_symlink_components(path)?;
    let source_meta = std::fs::symlink_metadata(path)?;
    if source_meta.file_type().is_symlink() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy trash source is symlinked"));
    }
    let trash_base = safe_env_path("XDG_DATA_HOME")
        .or_else(|| safe_env_path("HOME").map(|home| home.join(".local/share")))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "proxy trash root unavailable"))?;
    let trash_root = trash_base.join("Trash").join("files");
    if trash_root.as_os_str().is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "proxy trash root unavailable"));
    }
    reject_symlink_components(&trash_root)?;
    std::fs::create_dir_all(&trash_root)?;
    reject_symlink_components(&trash_root)?;
    let trash_meta = std::fs::symlink_metadata(&trash_root)?;
    if trash_meta.file_type().is_symlink() || !trash_meta.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy trash root is unsafe"));
    }
    let filename = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "proxy trash source has no file name")
    })?;
    let mut trash_path = trash_root.join(filename);
    if trash_path.exists() {
        let stamp = proxy_epoch_millis();
        trash_path = trash_root.join(format!("{}.{}.trashed", filename.to_string_lossy(), stamp));
    }
    if std::fs::symlink_metadata(&trash_path).map(|meta| meta.file_type().is_symlink()).unwrap_or(false) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "proxy trash target is symlinked"));
    }
    std::fs::rename(path, &trash_path)?;
    Ok(trash_path)
}

fn cleanup_proxy_temp(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => std::fs::remove_file(path),
        Ok(_) => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refused to remove unsafe proxy temp")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn proxy_epoch_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}


/// Messages sent from client to proxy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ProxyRequest {
    // File operations
    OpenFile(PathBuf),
    SaveFile(BufferId),
    EditBuffer(BufferId, Vec<u8>),
    CloseBuffer(BufferId),
    ReadDir(PathBuf),
    CreateFile(PathBuf),
    CreateDirectory(PathBuf),
    RenamePath {
        from: PathBuf,
        to: PathBuf,
    },
    TrashPath(PathBuf),

    // LSP operations
    GetCompletions(BufferId, u32, u32),
    GetDefinition(BufferId, u32, u32),
    GetHover(BufferId, u32, u32),
    GetDiagnostics(BufferId),
    GetReferences(BufferId, u32, u32),
    GetCodeActions(BufferId, u32, u32),

    // Terminal operations
    SpawnTerminal,
    CloseTerminal(TermId),
    TerminalWrite(TermId, String),
    TerminalResize(TermId, u16, u16),

    // Search
    GlobalSearch {
        pattern: String,
        case_sensitive: bool,
        whole_word: bool,
        is_regex: bool,
    },

    // Typed bus transport
    PublishBusFrame(BusFrame),
    PullBusFrames {
        since_lamport: Option<u64>,
        limit: Option<usize>,
    },
}

/// Messages sent from proxy to client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ProxyResponse {
    // File operations
    FileOpened(BufferId, String),
    FileSaved(BufferId),
    BufferEdited(BufferId),
    BufferClosed(BufferId),
    ReadDir(Vec<FileNodeItem>),
    PathCreated(PathBuf),
    PathRenamed(PathBuf),
    PathTrashed(PathBuf),

    // LSP operations
    Completions(Vec<CompletionItem>),
    Definition(Option<Location>),
    Hover(String, Option<String>),
    Diagnostics(Vec<Diagnostic>),
    References(Vec<Location>),
    CodeActions(Vec<CodeActionItem>),

    // Search
    GlobalSearch(Vec<SearchMatch>),

    // Terminal
    TerminalSpawned(TermId),
    TerminalOutput(TermId, String),
    TerminalClosed(TermId),

    // Typed bus transport
    BusFramePublished(u64),
    BusFrames(Vec<BusFrame>),

    Error(String),
}

/// Code action item
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeActionItem {
    pub title: String,
    pub command: Option<String>,
    pub arguments: Option<serde_json::Value>,
}

/// Search match in a file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchMatch {
    pub path: PathBuf,
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub content: String,
}

/// Simplified completion item for the proxy protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
}

/// Simplified location for the proxy protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Location {
    pub uri: String,
    pub line: u32,
    pub character: u32,
}

/// Simplified diagnostic for the proxy protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub line: u32,
    pub character: u32,
    pub end_line: u32,
    pub end_character: u32,
    pub severity: u8,
    pub message: String,
}

/// The proxy dispatcher — manages buffers, terminals, and LSP connections.
/// Runs on the remote server.
pub struct ProxyDispatcher {
    buffers: HashMap<BufferId, Buffer>,
    next_buffer_id: u64,
    next_term_id: u64,
    bus_frames: Vec<BusFrame>,
    next_lamport: u64,
}

impl ProxyDispatcher {
    pub fn new() -> Self {
        Self {
            buffers: HashMap::new(),
            next_buffer_id: 1,
            next_term_id: 1,
            bus_frames: Vec::new(),
            next_lamport: 1,
        }
    }

    fn next_buffer_id(&mut self) -> BufferId {
        let id = self.next_buffer_id;
        self.next_buffer_id += 1;
        BufferId(id)
    }

    fn next_term_id(&mut self) -> TermId {
        let id = self.next_term_id;
        self.next_term_id += 1;
        TermId(id)
    }

    /// Handle a proxy request and return a response.
    pub fn handle_request(&mut self, request: ProxyRequest) -> ProxyResponse {
        match request {
            ProxyRequest::OpenFile(path) => {
                let content = match read_proxy_text_bounded(&path) {
                    Ok(content) => content,
                    Err(err) => return ProxyResponse::Error(format!("Failed to open file {:?}: {}", path, err)),
                };
                let id = self.next_buffer_id();
                let buffer = Buffer::from_file(path, &content);
                self.buffers.insert(id, buffer);
                ProxyResponse::FileOpened(id, content)
            }

            ProxyRequest::SaveFile(id) => {
                if let Some(buffer) = self.buffers.get(&id) {
                    if let Some(ref path) = buffer.path {
                        if write_proxy_text_atomic(path, &buffer.text()).is_ok() {
                            return ProxyResponse::FileSaved(id);
                        }
                    }
                }
                ProxyResponse::Error("Failed to save file".into())
            }

            ProxyRequest::CloseBuffer(id) => {
                self.buffers.remove(&id);
                ProxyResponse::BufferClosed(id)
            }

            ProxyRequest::EditBuffer(_id, _data) => {
                // In a real implementation, deserialize and apply edits
                ProxyResponse::Error("Edit not yet implemented".into())
            }

            ProxyRequest::GetCompletions(_id, _line, _char) => {
                ProxyResponse::Completions(Vec::new())
            }

            ProxyRequest::GetDefinition(_id, _line, _char) => ProxyResponse::Definition(None),

            ProxyRequest::GetHover(_id, _line, _char) => ProxyResponse::Hover(String::new(), None),
            ProxyRequest::GetDiagnostics(_id) => ProxyResponse::Diagnostics(Vec::new()),
            ProxyRequest::GetReferences(_id, _line, _char) => ProxyResponse::References(Vec::new()),
            ProxyRequest::GetCodeActions(_id, _line, _char) => {
                ProxyResponse::CodeActions(Vec::new())
            }

            // File system
            ProxyRequest::ReadDir(path) => match read_proxy_directory(&path) {
                Ok(entries) => ProxyResponse::ReadDir(entries),
                Err(err) => ProxyResponse::Error(format!("Failed to read directory {:?}: {}", path, err)),
            }

            ProxyRequest::CreateFile(path) => match write_proxy_text_atomic(&path, "") {
                Ok(()) => ProxyResponse::PathCreated(path),
                Err(err) => ProxyResponse::Error(format!("Failed to create file {:?}: {}", path, err)),
            },

            ProxyRequest::CreateDirectory(path) => match create_proxy_directory(&path) {
                Ok(()) => ProxyResponse::PathCreated(path),
                Err(err) => ProxyResponse::Error(format!("Failed to create directory {:?}: {}", path, err)),
            },

            ProxyRequest::RenamePath { from, to } => match rename_proxy_path(&from, &to) {
                Ok(()) => ProxyResponse::PathRenamed(to),
                Err(err) => ProxyResponse::Error(format!("Failed to rename: {}", err)),
            }

            ProxyRequest::TrashPath(path) => match trash_proxy_path(&path) {
                Ok(_) => ProxyResponse::PathTrashed(path),
                Err(err) => ProxyResponse::Error(format!("Failed to trash: {}", err)),
            }

            // Search
            ProxyRequest::GlobalSearch {
                pattern,
                case_sensitive,
                whole_word,
                is_regex,
            } => {
                let matches = self.search_files(&pattern, case_sensitive, whole_word, is_regex);
                ProxyResponse::GlobalSearch(matches)
            }

            ProxyRequest::SpawnTerminal => {
                let id = self.next_term_id();
                ProxyResponse::TerminalSpawned(id)
            }

            ProxyRequest::CloseTerminal(_id) => {
                ProxyResponse::Error("Terminal close not yet implemented".into())
            }

            ProxyRequest::TerminalWrite(_id, _data) => {
                ProxyResponse::Error("Terminal write not yet implemented".into())
            }

            ProxyRequest::TerminalResize(_id, _width, _height) => {
                ProxyResponse::Error("Terminal resize not yet implemented".into())
            }

            ProxyRequest::PublishBusFrame(mut frame) => {
                if frame.lamport == 0 {
                    frame.lamport = self.next_lamport;
                }
                self.next_lamport = self.next_lamport.max(frame.lamport.saturating_add(1));
                let lamport = frame.lamport;
                self.bus_frames.push(frame);
                ProxyResponse::BusFramePublished(lamport)
            }

            ProxyRequest::PullBusFrames {
                since_lamport,
                limit,
            } => {
                let since = since_lamport.unwrap_or(0);
                let iter = self.bus_frames.iter().filter(|f| f.lamport > since).cloned();
                let frames: Vec<BusFrame> = if let Some(max) = limit {
                    iter.take(max).collect()
                } else {
                    iter.collect()
                };
                ProxyResponse::BusFrames(frames)
            }
        }
    }

    pub fn buffer_count(&self) -> usize {
        self.buffers.len()
    }

    pub fn get_buffer(&self, id: &BufferId) -> Option<&Buffer> {
        self.buffers.get(id)
    }

    pub fn bus_frame_count(&self) -> usize {
        self.bus_frames.len()
    }

    /// Search files in the workspace for a pattern
    fn search_files(
        &self,
        pattern: &str,
        case_sensitive: bool,
        whole_word: bool,
        is_regex: bool,
    ) -> Vec<SearchMatch> {
        let mut matches = Vec::new();
        let re = if is_regex {
            regex::Regex::new(pattern).ok()
        } else {
            None
        };

        for buffer in self.buffers.values() {
            let text = buffer.text();
            for (line_num, line) in text.lines().enumerate() {
                let line_matches = if let Some(ref regex) = re {
                    regex
                        .find_iter(line)
                        .map(|m| (m.start(), m.end()))
                        .collect::<Vec<_>>()
                } else if whole_word {
                    let escaped = regex::escape(pattern);
                    let whole = regex::RegexBuilder::new(&format!(r"\b{}\b", escaped))
                        .case_insensitive(!case_sensitive)
                        .build()
                        .ok();
                    match whole {
                        Some(rx) => rx.find_iter(line)
                            .take(MAX_PROXY_SEARCH_MATCHES)
                            .map(|m| (m.start(), m.end()))
                            .collect::<Vec<_>>(),
                        None => Vec::new(),
                    }
                } else if case_sensitive {
                    line_matches_simple(line, pattern)
                } else {
                    line_matches_simple(&line.to_lowercase(), &pattern.to_lowercase())
                };

                for (start, end) in line_matches {
                    if matches.len() >= MAX_PROXY_SEARCH_MATCHES {
                        break;
                    }
                    matches.push(SearchMatch {
                        path: buffer.path.clone().unwrap_or_else(|| PathBuf::from("<unsaved>")),
                        line: line_num,
                        start,
                        end,
                        content: line[..line.len().min(end)].to_string(),
                    });
                }
            }
        }
        matches
    }
}

fn line_matches_simple(line: &str, pattern: &str) -> Vec<(usize, usize)> {
    let mut matches = Vec::new();
    let mut start = 0;
    while let Some(pos) = line[start..].find(pattern) {
        let abs_pos = start + pos;
        matches.push((abs_pos, abs_pos + pattern.len()));
        start = abs_pos + 1;
    }
    matches
}

impl Default for ProxyDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

/// Client-side connection to the proxy.
pub struct ProxyClient {
    connected: bool,
}

impl ProxyClient {
    pub fn new() -> Self {
        Self { connected: false }
    }

    pub fn connect(&mut self, _addr: &str) -> anyhow::Result<()> {
        // Placeholder — actual WebSocket connection
        self.connected = true;
        Ok(())
    }

    pub fn disconnect(&mut self) {
        self.connected = false;
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }
}

impl Default for ProxyClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_dispatcher_open_close()  -> Result<(), Box<dyn std::error::Error>> {
        let mut dispatcher = ProxyDispatcher::new();
        assert_eq!(dispatcher.buffer_count(), 0);

        // Open a temp file
        let path = std::env::temp_dir().join("mc_proxy_test.txt");
        write_proxy_text_atomic(&path, "test content")?;

        let resp = dispatcher.handle_request(ProxyRequest::OpenFile(path.clone()));
        match resp {
            ProxyResponse::FileOpened(id, content) => {
                assert_eq!(content, "test content");
                assert_eq!(dispatcher.buffer_count(), 1);

                dispatcher.handle_request(ProxyRequest::CloseBuffer(id));
                assert_eq!(dispatcher.buffer_count(), 0);
            }
            _ => return Err("expected FileOpened response".into()),
        }

        cleanup_proxy_temp(&path).ok();
    
        Ok(())}

    #[test]
    fn test_dispatcher_spawn_terminal()  -> Result<(), Box<dyn std::error::Error>> {
        let mut dispatcher = ProxyDispatcher::new();
        let resp = dispatcher.handle_request(ProxyRequest::SpawnTerminal);
        match resp {
            ProxyResponse::TerminalSpawned(id) => {
                assert!(id.0 > 0);
            }
            _ => return Err("expected TerminalSpawned response".into()),
        }
    
        Ok(())}

    #[test]
    fn test_client_basic()  -> Result<(), Box<dyn std::error::Error>> {
        let mut client = ProxyClient::new();
        assert!(!client.is_connected());
        client.connect("ws://localhost:8080")?;
        assert!(client.is_connected());
        client.disconnect();
        assert!(!client.is_connected());
    
        Ok(())}

    #[test]
    fn test_bus_frame_publish_and_pull()  -> Result<(), Box<dyn std::error::Error>> {
        let mut dispatcher = ProxyDispatcher::new();
        let frame = BusFrame {
            lamport: 0,
            source: "mc-workbench".to_string(),
            event: mc_rpc::BusEvent::McDiag {
                persona: mc_rpc::PersonaEnvelope::root("agent-1", "coder"),
                severity: "info".to_string(),
                message: "test".to_string(),
                file: None,
                line: None,
                character: None,
            },
        };
        let publish = dispatcher.handle_request(ProxyRequest::PublishBusFrame(frame));
        let published_lamport = match publish {
            ProxyResponse::BusFramePublished(l) => l,
            other => return Err(format!("expected BusFramePublished, got {:?}", other).into()),
        };
        assert!(published_lamport > 0);
        assert_eq!(dispatcher.bus_frame_count(), 1);

        let pull = dispatcher.handle_request(ProxyRequest::PullBusFrames {
            since_lamport: Some(0),
            limit: Some(10),
        });
        match pull {
            ProxyResponse::BusFrames(frames) => {
                assert_eq!(frames.len(), 1);
                let Some(frame) = frames.first() else {
                    return Err("missing published bus frame".into());
                };
                assert_eq!(frame.lamport, published_lamport);
            }
            other => return Err(format!("expected BusFrames, got {:?}", other).into()),
        }
    
        Ok(())}

    #[test]
    fn test_bus_frame_lamport_monotonic_and_limited_pull()  -> Result<(), Box<dyn std::error::Error>> {
        let mut dispatcher = ProxyDispatcher::new();
        let mk = |lamport, msg: &str| BusFrame {
            lamport,
            source: "test".to_string(),
            event: mc_rpc::BusEvent::McDiag {
                persona: mc_rpc::PersonaEnvelope::root("agent-1", "coder"),
                severity: "info".to_string(),
                message: msg.to_string(),
                file: None,
                line: None,
                character: None,
            },
        };

        let p1 = dispatcher.handle_request(ProxyRequest::PublishBusFrame(mk(0, "a")));
        let l1 = match p1 {
            ProxyResponse::BusFramePublished(v) => v,
            other => return Err(format!("expected publish response, got {:?}", other).into()),
        };
        let p2 = dispatcher.handle_request(ProxyRequest::PublishBusFrame(mk(0, "b")));
        let l2 = match p2 {
            ProxyResponse::BusFramePublished(v) => v,
            other => return Err(format!("expected publish response, got {:?}", other).into()),
        };
        assert!(l2 > l1);

        let pull = dispatcher.handle_request(ProxyRequest::PullBusFrames {
            since_lamport: Some(l1),
            limit: Some(1),
        });
        match pull {
            ProxyResponse::BusFrames(frames) => {
                assert_eq!(frames.len(), 1);
                let Some(frame) = frames.first() else {
                    return Err("missing filtered bus frame".into());
                };
                assert_eq!(frame.lamport, l2);
                assert_eq!(frame.source, "test");
            }
            other => return Err(format!("expected bus frames, got {:?}", other).into()),
        }
    
        Ok(())}
}
