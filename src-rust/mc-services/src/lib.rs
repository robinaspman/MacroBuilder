//! mc-services — Service Registry (reimplemented from VS Code's DI system)
//!
//! Patterns ported:
//! - Service trait hierarchy (from VS Code's instantiation.ts)
//! - ServiceRegistry for dependency resolution
//! - Typed service lookup via TypeId

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

// ─── Core Service Trait ────────────────────────────────────────────

/// Base trait for all services. Swappable backends — same binary runs
/// local (real file system), cloud (remote proxy), or test (mock).
pub trait Service: Send + Sync + 'static {
    fn name(&self) -> &'static str;
}

// ─── File Service ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum FileEvent {
    Changed(PathBuf),
    Created(PathBuf),
    Deleted(PathBuf),
}

pub trait FileService: Service {
    fn read(&self, path: &Path) -> anyhow::Result<String>;
    fn write(&self, path: &Path, content: &str) -> anyhow::Result<()>;
    fn watch(&self, path: &Path) -> mpsc::Receiver<FileEvent>;
    fn exists(&self, path: &Path) -> bool;
}

// ─── Command Service ───────────────────────────────────────────────

pub trait CommandHandler: Send + Sync {
    fn execute(&self, args: &[serde_json::Value]) -> anyhow::Result<serde_json::Value>;
}

pub struct CommandMeta {
    pub id: &'static str,
    pub description: &'static str,
}

pub trait CommandService: Service {
    fn register(
        &mut self,
        id: &'static str,
        handler: Box<dyn CommandHandler>,
        description: &'static str,
    );
    fn execute(&self, id: &str, args: &[serde_json::Value]) -> anyhow::Result<serde_json::Value>;
    fn list_commands(&self) -> Vec<CommandMeta>;
}

// ─── Language Service ──────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, Clone)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: DiagnosticSeverity,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Debug, Clone)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    pub kind: CompletionKind,
}

#[derive(Debug, Clone)]
pub enum CompletionKind {
    Function,
    Variable,
    Type,
    Keyword,
    Snippet,
    Other,
}

#[derive(Debug, Clone)]
pub struct Location {
    pub uri: String,
    pub position: Position,
}

pub trait LanguageService: Service {
    fn diagnostics(&self, uri: &str) -> Vec<Diagnostic>;
    fn completions(&self, uri: &str, pos: &Position) -> Vec<CompletionItem>;
    fn definition(&self, uri: &str, pos: &Position) -> Option<Location>;
    fn hover(&self, uri: &str, pos: &Position) -> Option<String>;
}

// ─── Service Registry ─────────────────────────────────────────────

/// Resolves services at startup. Swappable backends — same binary
/// runs local, cloud, or test (mock everything).
pub struct ServiceRegistry {
    services: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self {
            services: HashMap::new(),
        }
    }

    pub fn register<T: Service + 'static>(&mut self, svc: T) {
        self.services.insert(TypeId::of::<T>(), Box::new(svc));
    }

    pub fn get<T: Service + 'static>(&self) -> Option<&T> {
        self.services
            .get(&TypeId::of::<T>())
            .and_then(|b| b.downcast_ref::<T>())
    }

    pub fn get_mut<T: Service + 'static>(&mut self) -> Option<&mut T> {
        self.services
            .get_mut(&TypeId::of::<T>())
            .and_then(|b| b.downcast_mut::<T>())
    }

    pub fn require<T: Service + 'static>(&self) -> anyhow::Result<&T> {
        self.get::<T>().ok_or_else(|| {
            anyhow::anyhow!("service not registered: {}", std::any::type_name::<T>())
        })
    }

    pub fn require_mut<T: Service + 'static>(&mut self) -> anyhow::Result<&mut T> {
        self.get_mut::<T>().ok_or_else(|| {
            anyhow::anyhow!("service not registered: {}", std::any::type_name::<T>())
        })
    }

    pub fn has<T: Service + 'static>(&self) -> bool {
        self.services.contains_key(&TypeId::of::<T>())
    }
}

impl Default for ServiceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ─── Mock File Service (for testing) ──────────────────────────────

pub struct MockFileService {
    files: std::sync::Mutex<HashMap<PathBuf, String>>,
}

impl Default for MockFileService {
    fn default() -> Self {
        Self::new()
    }
}

impl MockFileService {
    pub fn new() -> Self {
        Self {
            files: std::sync::Mutex::new(HashMap::new()),
        }
    }
}

impl Service for MockFileService {
    fn name(&self) -> &'static str {
        "mock-file-service"
    }
}

impl FileService for MockFileService {
    fn read(&self, path: &Path) -> anyhow::Result<String> {
        let guard = self
            .files
            .lock()
            .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?;

        guard
            .get(path)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("File not found: {:?}", path))
    }

    fn write(&self, path: &Path, content: &str) -> anyhow::Result<()> {
        let mut guard = self
            .files
            .lock()
            .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?;

        guard.insert(path.to_path_buf(), content.to_string());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files
            .lock()
            .ok()
            .map(|g| g.contains_key(path))
            .unwrap_or(false)
    }

    fn watch(&self, _path: &Path) -> mpsc::Receiver<FileEvent> {
        mpsc::channel().1 // empty receiver
    }
}

// ─── Tests ─────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    struct TestService {
        value: String,
    }

    impl Service for TestService {
        fn name(&self) -> &'static str {
            "test-service"
        }
    }

    #[test]
    fn test_registry_basic()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = ServiceRegistry::new();
        registry.register(TestService {
            value: "hello".into(),
        });
        let svc: &TestService = registry.require()?;
        assert_eq!(svc.name(), "test-service");
        assert!(registry.has::<TestService>());
    
        Ok(())}

    #[test]
    fn test_mock_file_service()  -> Result<(), Box<dyn std::error::Error>> {
        let svc = MockFileService::new();
        assert_eq!(svc.name(), "mock-file-service");

        let path = Path::new("/test.txt");
        assert!(!svc.exists(path));
        svc.write(path, "hello world")?;
        assert!(svc.exists(path));
        assert_eq!(svc.read(path)?, "hello world");
    
        Ok(())}

    #[test]
    fn test_multiple_services()  -> Result<(), Box<dyn std::error::Error>> {
        let mut registry = ServiceRegistry::new();
        registry.register(MockFileService::new());
        registry.register(TestService { value: "v".into() });

        let _: &MockFileService = registry.require()?;
        let _: &TestService = registry.require()?;
    
        Ok(())}
}

// ─── MacroCoder Concept Envelope Service ──────────────────────────

/// Supplies sanitized MacroCoder concept envelopes to IDE surfaces.
///
/// Implementations may read from the main backend, MacroCoder Terminal, or a
/// local `.macrocoder/concept-envelope.json` artifact. The service boundary is
/// intentionally JSON-based to avoid coupling the IDE workspace to the full
/// backend crate graph.
pub trait ConceptEnvelopeService: Service {
    fn latest_envelope_json(&self) -> Option<String>;
    fn set_latest_envelope_json(&mut self, envelope_json: String) -> anyhow::Result<()>;
    fn clear_envelope(&mut self);
}

#[derive(Default)]
pub struct InMemoryConceptEnvelopeService {
    latest: std::sync::Mutex<Option<String>>,
}

impl InMemoryConceptEnvelopeService {
    pub fn new() -> Self { Self::default() }
}

impl Service for InMemoryConceptEnvelopeService {
    fn name(&self) -> &'static str { "concept-envelope-service" }
}

impl ConceptEnvelopeService for InMemoryConceptEnvelopeService {
    fn latest_envelope_json(&self) -> Option<String> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }

    fn set_latest_envelope_json(&mut self, envelope_json: String) -> anyhow::Result<()> {
        let cleaned: String = envelope_json
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .take(256 * 1024)
            .collect();
        let mut guard = self.latest.lock().map_err(|e| anyhow::anyhow!("concept envelope lock poisoned: {e}"))?;
        *guard = Some(cleaned);
        Ok(())
    }

    fn clear_envelope(&mut self) {
        if let Ok(mut guard) = self.latest.lock() { *guard = None; }
    }
}
