//! mc-ai — AI provider integration for MacroCoder IDE.

use async_trait::async_trait;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use mc_editor::ai_actions::{AiAction, AiActionResult, AiContext};
use mc_editor::ai_completion::{AiCompletion, AiCompletionSource};
use mc_editor::ai_keybindings::AiProvider;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tracing::{debug, info};

const MAX_AI_MESSAGE_BYTES: usize = 64 * 1024;
const MAX_AI_RESPONSE_BYTES: usize = 128 * 1024;
const MAX_AI_MESSAGES: usize = 16;
/// A provider that takes the connection and never answers held the agent forever (no timeout on either client).
const AI_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const AI_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// One client for every model call (its connection pool reused), with a connect and a whole-request timeout.
fn ai_http_client() -> anyhow::Result<reqwest::Client> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(AI_CONNECT_TIMEOUT)
                .timeout(AI_REQUEST_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
        .map_err(|e| anyhow::anyhow!("AI HTTP client could not be built: {e}"))
}
const MAX_KEYBINDING_PARTS: usize = 64;

fn bound_text(input: impl AsRef<str>, max_bytes: usize) -> String {
    let input = input.as_ref();
    let mut out = String::with_capacity(input.len().min(max_bytes));
    for ch in input.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            out.push_str("...[truncated]");
            break;
        }
        let safe = if ch.is_control() && ch != '\n' && ch != '\t' { ' ' } else { ch };
        out.push(safe);
    }
    out
}

fn sanitize_model_name(model: &str) -> String {
    let compact = bound_text(model.trim(), 128);
    if compact.is_empty() {
        "codellama".to_string()
    } else {
        compact
    }
}

fn sanitize_ai_messages(messages: &[AiMessage]) -> Vec<AiMessage> {
    messages
        .iter()
        .take(MAX_AI_MESSAGES)
        .map(|m| AiMessage {
            role: bound_text(&m.role, 32),
            content: bound_text(&m.content, MAX_AI_MESSAGE_BYTES),
        })
        .collect()
}

fn bound_ai_output(output: impl AsRef<str>) -> String {
    bound_text(output, MAX_AI_RESPONSE_BYTES)
}


#[derive(Debug, Clone)]
pub struct AiConfig {
    pub provider: String,
    pub model: String,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub max_tokens: Option<usize>,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: "ollama".to_string(),
            model: "codellama".to_string(),
            api_key: None,
            base_url: Some("http://localhost:11434".to_string()),
            max_tokens: Some(4096),
        }
    }
}

pub struct AiRegistry {
    providers: HashMap<String, Arc<dyn AiProvider>>,
    async_providers: HashMap<String, Arc<dyn AsyncAiProvider>>,
    default: Option<String>,
}

impl AiRegistry {
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
            async_providers: HashMap::new(),
            default: None,
        }
    }

    pub fn register(&mut self, name: String, provider: Arc<dyn AiProvider>) {
        if self.default.is_none() {
            self.default = Some(name.clone());
        }
        self.providers.insert(name, provider);
    }

    pub fn register_async(&mut self, name: String, provider: Arc<dyn AsyncAiProvider>) {
        if self.default.is_none() {
            self.default = Some(name.clone());
        }
        self.async_providers.insert(name, provider);
    }

    pub fn register_dual<P>(&mut self, name: impl Into<String>, provider: Arc<P>)
    where
        P: AiProvider + AsyncAiProvider + 'static,
    {
        let name = name.into();
        if self.default.is_none() {
            self.default = Some(name.clone());
        }
        self.providers
            .insert(name.clone(), provider.clone() as Arc<dyn AiProvider>);
        self.async_providers
            .insert(name, provider as Arc<dyn AsyncAiProvider>);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn AiProvider>> {
        self.providers.get(name).cloned()
    }

    pub fn get_async(&self, name: &str) -> Option<Arc<dyn AsyncAiProvider>> {
        self.async_providers.get(name).cloned()
    }

    pub fn default_provider(&self) -> Option<Arc<dyn AiProvider>> {
        self.default
            .as_ref()
            .and_then(|name| self.providers.get(name).cloned())
    }

    pub fn default_async_provider(&self) -> Option<Arc<dyn AsyncAiProvider>> {
        self.default
            .as_ref()
            .and_then(|name| self.async_providers.get(name).cloned())
    }
}

impl Default for AiRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Tool definition for AI function calling
#[async_trait]
pub trait AiTool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn schema(&self) -> serde_json::Value;
    async fn call(&self, args: serde_json::Value) -> anyhow::Result<String>;
}

/// Streaming delta for token-by-token AI responses
#[derive(Debug, Clone)]
pub enum AiDelta {
    Token(String),
    ToolCall { name: String, arguments: String },
    Finished,
    Error(String),
}

/// Async-first provider interface for non-blocking integration points.
#[async_trait]
pub trait AsyncAiProvider: Send + Sync {
    async fn execute_async(&self, action: AiAction, context: &AiContext) -> AiActionResult;
    async fn complete_async(&self, prefix: &str, context: &AiContext) -> Vec<AiCompletion>;
    async fn explain_async(&self, code: &str, selection: &str) -> String;
    async fn generate_async(&self, spec: &str, context: &AiContext) -> String;
    async fn repair_async(&self, error: &str, context: &AiContext) -> String;
    async fn transform_async(&self, code: &str, instruction: &str) -> String;

    /// Register tool for function calling
    fn register_tool(&mut self, _tool: Box<dyn AiTool>) {}

    /// Stream tokens incrementally
    fn execute_stream<'a>(
        &'a self,
        action: AiAction,
        context: &'a AiContext,
    ) -> std::pin::Pin<Box<dyn futures_util::Stream<Item = AiDelta> + Send + 'a>> {
        Box::pin(futures_util::stream::once(async move {
            match AsyncAiProvider::execute_async(self, action, context).await {
                res if res.success => AiDelta::Finished,
                res => AiDelta::Error(res.message),
            }
        }))
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AiMessage {
    pub role: String,
    pub content: String,
}

impl AiMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: bound_text(content.into(), MAX_AI_MESSAGE_BYTES),
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: bound_text(content.into(), MAX_AI_MESSAGE_BYTES),
        }
    }
}

#[derive(Debug, Deserialize)]
struct OllamaResponse {
    message: OllamaMessage,
}

#[derive(Debug, Deserialize)]
struct OllamaMessage {
    content: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiChatResponse {
    choices: Vec<OpenAiChoice>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoiceMessage {
    content: String,
}

/// Cancellation token for in-flight AI requests
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CancellationToken {
    pub fn cancel(&self) {
        self.cancelled.store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Usage telemetry for AI requests
#[derive(Debug, Clone, Default)]
pub struct AiTelemetry {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub cost_cents: f32,
    pub latency_ms: u64,
}

/// Usage telemetry tracker
#[derive(Debug, Default)]
pub struct AiUsageTracker {
    total: AiTelemetry,
    session: AiTelemetry,
}

impl AiUsageTracker {
    pub fn add(&mut self, telemetry: AiTelemetry) {
        self.total.prompt_tokens += telemetry.prompt_tokens;
        self.total.completion_tokens += telemetry.completion_tokens;
        self.total.total_tokens += telemetry.total_tokens;
        self.total.cost_cents += telemetry.cost_cents;
        self.total.latency_ms = telemetry.latency_ms;

        self.session.prompt_tokens += telemetry.prompt_tokens;
        self.session.completion_tokens += telemetry.completion_tokens;
        self.session.total_tokens += telemetry.total_tokens;
        self.session.cost_cents += telemetry.cost_cents;
        self.session.latency_ms = telemetry.latency_ms;
    }

    pub fn reset_session(&mut self) {
        self.session = AiTelemetry::default();
    }
}

pub struct OllamaProvider {
    pub config: AiConfig,
    cancel_token: CancellationToken,
}

impl OllamaProvider {
    pub fn new(config: AiConfig) -> Self {
        Self {
            config,
            cancel_token: CancellationToken::default(),
        }
    }

    async fn chat_async(&self, messages: &[AiMessage]) -> anyhow::Result<String> {
        if self.cancel_token.is_cancelled() {
            anyhow::bail!("ollama request cancelled before dispatch");
        }
        let base_url = self
            .config
            .base_url
            .as_deref()
            .unwrap_or("http://localhost:11434");
        let url = format!("{}/api/chat", base_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "model": sanitize_model_name(&self.config.model),
            "messages": sanitize_ai_messages(messages),
            "stream": false,
        });
        let client = ai_http_client()?;
        let response = client.post(&url).json(&body).send().await?;
        if self.cancel_token.is_cancelled() {
            anyhow::bail!("ollama request cancelled after dispatch");
        }
        if !response.status().is_success() {
            anyhow::bail!("ollama error {}", response.status());
        }
        let parsed: OllamaResponse = response.json().await?;
        Ok(bound_ai_output(parsed.message.content))
    }
}

#[async_trait]
impl AsyncAiProvider for OllamaProvider {
    async fn execute_async(&self, action: AiAction, context: &AiContext) -> AiActionResult {
        let prompt = action_prompt(&action, context);
        match self
            .chat_async(&[
                AiMessage::system(
                    "You are MacroCoder IDE assistant. Return concise actionable output.",
                ),
                AiMessage::user(prompt),
            ])
            .await
        {
            Ok(output) => AiActionResult::ok(output),
            Err(err) => AiActionResult {
                success: false,
                message: format!("Ollama execution failed: {}", err),
                transaction: None,
                selection: None,
                notes: vec!["Check Ollama server/model availability".into()],
            },
        }
    }

    async fn complete_async(&self, prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
        if prefix.trim().len() < 2 {
            return Vec::new();
        }
        match self
            .chat_async(&[
                AiMessage::system("Return one short code continuation only."),
                AiMessage::user(format!("Continue this code:\n{}", prefix)),
            ])
            .await
        {
            Ok(suggestion) => vec![AiCompletion {
                label: truncate_label(&suggestion, 48),
                detail: "Ollama completion".to_string(),
                insert_text: bound_ai_output(&suggestion),
                confidence: 0.66,
                source: AiCompletionSource::AiInline,
            }],
            Err(_) => Vec::new(),
        }
    }

    async fn explain_async(&self, code: &str, _selection: &str) -> String {
        self.chat_async(&[
            AiMessage::system("Explain code succinctly."),
            AiMessage::user(format!("Explain this code:\n{}", code)),
        ])
        .await
        .unwrap_or_else(|_| format!("Code snippet length: {}", code.len()))
    }

    async fn generate_async(&self, spec: &str, context: &AiContext) -> String {
        self.chat_async(&[
            AiMessage::system("Generate production-ready code. Return code only."),
            AiMessage::user(format!(
                "Language: {}\nFile: {}\nSpec:\n{}",
                context.language, context.file, spec
            )),
        ])
        .await
        .unwrap_or_else(|_| format!("Generated for spec: {}", spec))
    }

    async fn repair_async(&self, error: &str, context: &AiContext) -> String {
        self.chat_async(&[
            AiMessage::system("Fix this issue. Return corrected code or unified diff only."),
            AiMessage::user(format!(
                "File: {}\nLanguage: {}\nRepair:\n{}",
                context.file, context.language, error
            )),
        ])
        .await
        .unwrap_or_else(|_| "Repair failed before producing a safe bounded patch.".to_string())
    }

    async fn transform_async(&self, code: &str, instruction: &str) -> String {
        self.chat_async(&[
            AiMessage::system("Apply transformation. Return transformed code only."),
            AiMessage::user(format!("Instruction: {}\nCode:\n{}", instruction, code)),
        ])
        .await
        .unwrap_or_else(|_| code.to_string())
    }
}

impl AiProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn execute(&self, action: AiAction, context: &AiContext) -> AiActionResult {
        run_async_value(self.execute_async(action, context)).unwrap_or_else(|err| AiActionResult {
            success: false,
            message: format!("Ollama execution failed: {}", err),
            transaction: None,
            selection: None,
            notes: vec!["Async execution path failed".into()],
        })
    }

    fn complete(&self, prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
        run_async_value(self.complete_async(prefix, _context)).unwrap_or_else(|_| Vec::new())
    }

    fn explain(&self, code: &str, _selection: &str) -> String {
        run_async_value(self.explain_async(code, _selection))
            .unwrap_or_else(|_| format!("Code snippet length: {}", code.len()))
    }

    fn generate(&self, spec: &str, context: &AiContext) -> String {
        run_async_value(self.generate_async(spec, context))
            .unwrap_or_else(|_| format!("Generated for spec: {}", spec))
    }

    fn repair(&self, error: &str, context: &AiContext) -> String {
        run_async_value(self.repair_async(error, context)).unwrap_or_else(|_| "Repair failed before producing a safe bounded patch.".to_string())
    }

    fn transform(&self, code: &str, instruction: &str) -> String {
        run_async_value(self.transform_async(code, instruction)).unwrap_or_else(|_| code.to_string())
    }
}

pub struct OpenAiProvider {
    pub config: AiConfig,
}

impl OpenAiProvider {
    pub fn new(config: AiConfig) -> Self {
        Self { config }
    }

    async fn chat_async(&self, messages: &[AiMessage]) -> anyhow::Result<String> {
        let base = self
            .config
            .base_url
            .clone()
            .unwrap_or_else(|| "https://api.openai.com".to_string());
        let url = format!("{}/v1/chat/completions", base.trim_end_matches('/'));
        let api_key = self
            .config
            .api_key
            .clone()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .ok_or_else(|| anyhow::anyhow!("OPENAI_API_KEY missing"))?;
        let model = if self.config.model.trim().is_empty() {
            "gpt-4o-mini".to_string()
        } else {
            sanitize_model_name(&self.config.model)
        };

        let body = serde_json::json!({
            "model": model,
            "messages": sanitize_ai_messages(messages),
            "temperature": 0.2
        });

        let response = ai_http_client()?
            .post(url)
            .bearer_auth(api_key)
            .json(&body)
            .send()
            .await?;
        if !response.status().is_success() {
            anyhow::bail!("openai error {}", response.status());
        }
        let parsed: OpenAiChatResponse = response.json().await?;
        let content = parsed
            .choices
            .first()
            .map(|c| bound_ai_output(&c.message.content))
            .ok_or_else(|| anyhow::anyhow!("openai response contained no choices"))?;
        Ok(content)
    }
}

#[async_trait]
impl AsyncAiProvider for OpenAiProvider {
    async fn execute_async(&self, action: AiAction, context: &AiContext) -> AiActionResult {
        match self
            .chat_async(&[
                AiMessage::system(
                    "You are MacroCoder IDE assistant. Return concise actionable output.",
                ),
                AiMessage::user(action_prompt(&action, context)),
            ])
            .await
        {
            Ok(output) => AiActionResult::ok(output),
            Err(err) => AiActionResult {
                success: false,
                message: format!("OpenAI execution failed: {}", err),
                transaction: None,
                selection: None,
                notes: vec!["Check OPENAI_API_KEY/model/base_url".into()],
            },
        }
    }

    async fn complete_async(&self, prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
        if prefix.trim().len() < 2 {
            return Vec::new();
        }
        match self
            .chat_async(&[
                AiMessage::system("Return one short code continuation only."),
                AiMessage::user(format!("Continue this code:\n{}", prefix)),
            ])
            .await
        {
            Ok(suggestion) => vec![AiCompletion {
                label: truncate_label(&suggestion, 48),
                detail: "OpenAI completion".to_string(),
                insert_text: bound_ai_output(&suggestion),
                confidence: 0.74,
                source: AiCompletionSource::AiInline,
            }],
            Err(_) => Vec::new(),
        }
    }

    async fn explain_async(&self, code: &str, _selection: &str) -> String {
        self.chat_async(&[
            AiMessage::system("Explain code succinctly."),
            AiMessage::user(format!("Explain this code:\n{}", code)),
        ])
        .await
        .unwrap_or_else(|_| format!("Code snippet length: {}", code.len()))
    }

    async fn generate_async(&self, spec: &str, context: &AiContext) -> String {
        self.chat_async(&[
            AiMessage::system("Generate production-ready code. Return code only."),
            AiMessage::user(format!(
                "Language: {}\nFile: {}\nSpec:\n{}",
                context.language, context.file, spec
            )),
        ])
        .await
        .unwrap_or_else(|_| format!("Generated for spec: {}", spec))
    }

    async fn repair_async(&self, error: &str, context: &AiContext) -> String {
        self.chat_async(&[
            AiMessage::system("Fix this issue. Return corrected code or unified diff only."),
            AiMessage::user(format!(
                "File: {}\nLanguage: {}\nRepair:\n{}",
                context.file, context.language, error
            )),
        ])
        .await
        .unwrap_or_else(|_| "Repair failed before producing a safe bounded patch.".to_string())
    }

    async fn transform_async(&self, code: &str, instruction: &str) -> String {
        self.chat_async(&[
            AiMessage::system("Apply transformation. Return transformed code only."),
            AiMessage::user(format!("Instruction: {}\nCode:\n{}", instruction, code)),
        ])
        .await
        .unwrap_or_else(|_| code.to_string())
    }
}

fn run_async<F, T>(fut: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = anyhow::Result<T>>,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        tokio::task::block_in_place(|| handle.block_on(fut))
    } else if let Some(rt) = shared_runtime() {
        rt.block_on(fut)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(fut)
    }
}

fn run_async_value<F, T>(fut: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = T>,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        Ok(tokio::task::block_in_place(|| handle.block_on(fut)))
    } else if let Some(rt) = shared_runtime() {
        Ok(rt.block_on(fut))
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(rt.block_on(fut))
    }
}

fn shared_runtime() -> Option<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .ok()
    })
    .as_ref()
}

impl AiProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai"
    }

    fn execute(&self, action: AiAction, context: &AiContext) -> AiActionResult {
        run_async_value(self.execute_async(action, context)).unwrap_or_else(|err| AiActionResult {
            success: false,
            message: format!("OpenAI execution failed: {}", err),
            transaction: None,
            selection: None,
            notes: vec!["Async execution path failed".into()],
        })
    }

    fn complete(&self, prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
        run_async_value(self.complete_async(prefix, _context)).unwrap_or_else(|_| Vec::new())
    }

    fn explain(&self, code: &str, _selection: &str) -> String {
        run_async_value(self.explain_async(code, _selection))
            .unwrap_or_else(|_| format!("Code snippet length: {}", code.len()))
    }

    fn generate(&self, spec: &str, context: &AiContext) -> String {
        run_async_value(self.generate_async(spec, context))
            .unwrap_or_else(|_| format!("Generated for spec: {}", spec))
    }

    fn repair(&self, error: &str, context: &AiContext) -> String {
        run_async_value(self.repair_async(error, context)).unwrap_or_else(|_| "Repair failed before producing a safe bounded patch.".to_string())
    }

    fn transform(&self, code: &str, instruction: &str) -> String {
        run_async_value(self.transform_async(code, instruction)).unwrap_or_else(|_| code.to_string())
    }
}

pub fn complete_async_blocking<P: AsyncAiProvider + ?Sized>(
    provider: &P,
    prefix: &str,
    context: &AiContext,
) -> Vec<AiCompletion> {
    run_async_value(provider.complete_async(prefix, context)).unwrap_or_else(|_| Vec::new())
}

fn action_prompt(action: &AiAction, context: &AiContext) -> String {
    format!(
        "Action: {:?}\nContext:\n{}",
        action,
        serde_json::to_string_pretty(&serde_json::json!({
            "file": context.file,
            "language": context.language,
            "cursor": { "line": context.cursor_line, "col": context.cursor_col },
            "selection": context.selection,
            "surrounding_lines": context.surrounding_lines,
            "diagnostics": context.diagnostics.iter().map(|d| format!("{}:{} {}", d.line, d.col, d.message)).collect::<Vec<_>>(),
        }))
        .unwrap_or_else(|err| format!("{{\"serialization_error\":\"{}\"}}", bound_text(err.to_string(), 256)))
    )
}

fn truncate_label(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out = text.chars().take(max).collect::<String>();
    out.push_str("...");
    out
}

pub struct AiVimOptimizer<'a> {
    provider: &'a dyn AiProvider,
    async_provider: Option<&'a dyn AsyncAiProvider>,
    max_rounds: usize,
}

impl<'a> AiVimOptimizer<'a> {
    pub fn new(provider: &'a dyn AiProvider, max_rounds: usize) -> Self {
        Self {
            provider,
            async_provider: None,
            max_rounds: max_rounds.max(1),
        }
    }

    pub fn with_async_provider(mut self, provider: &'a dyn AsyncAiProvider) -> Self {
        self.async_provider = Some(provider);
        self
    }

    pub fn run(
        &self,
        bridge: &mut mc_nvim::NvimBridge,
        context: &AiContext,
        diagnostics: &[(String, u64, u64, String)],
    ) -> anyhow::Result<Vec<String>> {
        run_async(self.run_async(bridge, context, diagnostics))
    }

    pub async fn run_async(
        &self,
        bridge: &mut mc_nvim::NvimBridge,
        context: &AiContext,
        diagnostics: &[(String, u64, u64, String)],
    ) -> anyhow::Result<Vec<String>> {
        info!(
            file = %context.file,
            diagnostics = diagnostics.len(),
            max_rounds = self.max_rounds,
            "starting AI-vim repair loop"
        );
        let mut logs = Vec::new();
        if diagnostics.is_empty() {
            logs.push("repair loop: no diagnostics".to_string());
            return Ok(logs);
        }

        debug!(round = 1, "repair loop round");
        let summary = diagnostics
            .iter()
            .map(|(file, line, col, msg)| format!("{}:{}:{} {}", file, line, col, msg))
            .collect::<Vec<_>>()
            .join("\n");

        let patch = if let Some(async_provider) = self.async_provider {
            async_provider.repair_async(&summary, context).await
        } else {
            self.provider.repair(&summary, context)
        };
        if patch.trim().is_empty() {
            logs.push("round 1: empty repair output".to_string());
        } else {
            bridge.ai_repair_apply(0, &patch)?;
            logs.push("round 1: applied repair".to_string());
            // Bridge currently supports quickfix write, not read.
            logs.push("repair loop: quickfix-read unavailable, stopping after apply".to_string());
        }

        Ok(logs)
    }
}

pub fn build_editor_context(
    file: &str,
    language: &str,
    cursor_line: usize,
    cursor_col: usize,
    selection: Option<String>,
    surrounding: Vec<String>,
) -> AiContext {
    AiContext {
        file: file.to_string(),
        cursor_line,
        cursor_col,
        selection,
        surrounding_lines: surrounding,
        diagnostics: vec![],
        language: language.to_string(),
    }
}

pub fn parse_keybinding(binding: &str) -> Vec<KeyEvent> {
    let mut events = Vec::new();
    for part in binding.split(['<', '>']).take(MAX_KEYBINDING_PARTS) {
        if part.trim().is_empty() {
            continue;
        }

        let mut mods = KeyModifiers::NONE;
        let mut key = part.trim();

        if part.contains('-') {
            let key_parts: Vec<&str> = part.split('-').collect();
            key = key_parts.last().copied().unwrap_or(part).trim();
            for m in key_parts.iter().take(key_parts.len().saturating_sub(1)) {
                match *m {
                    "C" | "Ctrl" => mods.insert(KeyModifiers::CONTROL),
                    "A" | "Alt" => mods.insert(KeyModifiers::ALT),
                    "S" | "Shift" => mods.insert(KeyModifiers::SHIFT),
                    "M" | "Meta" => mods.insert(KeyModifiers::SUPER),
                    _ => {}
                }
            }
        }

        let code = match key {
            "Esc" => KeyCode::Esc,
            "Enter" | "CR" => KeyCode::Enter,
            "Tab" => KeyCode::Tab,
            "Backspace" => KeyCode::Backspace,
            "Space" => KeyCode::Char(' '),
            "Up" => KeyCode::Up,
            "Down" => KeyCode::Down,
            "Left" => KeyCode::Left,
            "Right" => KeyCode::Right,
            "Home" => KeyCode::Home,
            "End" => KeyCode::End,
            "PageUp" => KeyCode::PageUp,
            "PageDown" => KeyCode::PageDown,
            "Insert" => KeyCode::Insert,
            "Delete" => KeyCode::Delete,
            c if c.chars().count() == 1 => match c.chars().next() {
                Some(ch) if !ch.is_control() => KeyCode::Char(ch),
                _ => KeyCode::Char(' '),
            },
            _ => KeyCode::Char(' '),
        };
        events.push(KeyEvent::new(code, mods));
    }
    events
}

#[cfg(test)]
mod test {
    use super::*;
    use async_trait::async_trait;

    #[test]
    fn test_config_default() {
        let config = AiConfig::default();
        assert_eq!(config.provider, "ollama");
    }

    #[test]
    fn test_parse_keybinding() {
        assert_eq!(parse_keybinding("<C-p>").len(), 1);
        assert!(parse_keybinding("<leader>a<leader>aa").len() >= 2);
    }

    struct DummyProvider;

    impl AiProvider for DummyProvider {
        fn name(&self) -> &str {
            "dummy"
        }

        fn execute(&self, _action: AiAction, _context: &AiContext) -> AiActionResult {
            AiActionResult::ok("ok")
        }
    }

    #[async_trait]
    impl AsyncAiProvider for DummyProvider {
        async fn execute_async(&self, _action: AiAction, _context: &AiContext) -> AiActionResult {
            AiActionResult::ok("ok")
        }

        async fn complete_async(&self, _prefix: &str, _context: &AiContext) -> Vec<AiCompletion> {
            Vec::new()
        }

        async fn explain_async(&self, code: &str, _selection: &str) -> String {
            code.to_string()
        }

        async fn generate_async(&self, spec: &str, _context: &AiContext) -> String {
            spec.to_string()
        }

        async fn repair_async(&self, error: &str, _context: &AiContext) -> String {
            error.to_string()
        }

        async fn transform_async(&self, code: &str, _instruction: &str) -> String {
            code.to_string()
        }
    }

    #[test]
    fn test_registry_register_dual() {
        let mut reg = AiRegistry::new();
        reg.register_dual("dummy", Arc::new(DummyProvider));
        assert!(reg.get("dummy").is_some());
        assert!(reg.get_async("dummy").is_some());
        assert!(reg.default_provider().is_some());
        assert!(reg.default_async_provider().is_some());
    }
}
