//! mc-lsp::transport — stdio LSP transport (from helix-lsp/src/transport.rs)
//!
//! Spawns an LSP server process and communicates via JSON-RPC over stdio.
//! Uses Content-Length framing per the LSP specification.

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn validate_lsp_program(program: &str) -> anyhow::Result<()> {
    let ok = !program.trim().is_empty()
        && program.len() <= 128
        && !program.as_bytes().contains(&0)
        && !program.contains('/')
        && !program.contains('\\')
        && !program.contains("..")
        && program.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    anyhow::ensure!(ok, "unsafe LSP child program rejected");
    Ok(())
}

fn validate_lsp_args(args: &[&str]) -> anyhow::Result<()> {
    anyhow::ensure!(
        args.iter().all(|arg| arg.len() <= 4096 && !arg.as_bytes().contains(&0)),
        "unsafe LSP child argument rejected"
    );
    Ok(())
}

/// An LSP JSON-RPC message.
#[derive(Debug, Clone)]
pub struct LspMessage {
    pub id: Option<u64>,
    pub method: Option<String>,
    pub params: Option<Value>,
    pub result: Option<Value>,
    pub error: Option<LspError>,
}

#[derive(Debug, Clone)]
pub struct LspError {
    pub code: i64,
    pub message: String,
}

/// stdio transport for LSP servers.
pub struct LspTransport {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl LspTransport {
    /// Spawn an LSP server process.
    pub fn spawn(program: &str, args: &[&str]) -> anyhow::Result<Self> {
        validate_lsp_program(program)?;
        validate_lsp_args(args)?;
        let mut child = Command::new(program)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("LSP stdin not available"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("LSP stdout not available"))?;

        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        })
    }

    /// Send an LSP request (with ID, expects response).
    pub fn send_request(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;

        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });

        self.send_message(&msg)?;
        Ok(id)
    }

    /// Send an LSP notification (no ID, no response expected).
    pub fn send_notification(&mut self, method: &str, params: Value) -> anyhow::Result<()> {
        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.send_message(&msg)
    }

    /// Send initialize request.
    pub fn initialize(&mut self, root_uri: &str) -> anyhow::Result<u64> {
        self.send_request(
            "initialize",
            serde_json::json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": {
                        "completion": { "completionItem": { "snippetSupport": true } },
                        "publishDiagnostics": { "relatedInformation": true },
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                    }
                }
            }),
        )
    }

    /// Send initialized notification.
    pub fn initialized(&mut self) -> anyhow::Result<()> {
        self.send_notification("initialized", serde_json::json!({}))
    }

    /// Send didOpen notification.
    pub fn did_open(
        &mut self,
        uri: &str,
        language: &str,
        version: i32,
        text: &str,
    ) -> anyhow::Result<()> {
        self.send_notification(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language,
                    "version": version,
                    "text": text,
                }
            }),
        )
    }

    /// Send didChange notification.
    pub fn did_change(&mut self, uri: &str, version: i32, text: &str) -> anyhow::Result<()> {
        self.send_notification(
            "textDocument/didChange",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "version": version,
                },
                "contentChanges": [{ "text": text }]
            }),
        )
    }

    /// Request completions.
    pub fn completion(&mut self, uri: &str, line: u32, character: u32) -> anyhow::Result<u64> {
        self.send_request(
            "textDocument/completion",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
    }

    /// Request hover information.
    pub fn hover(&mut self, uri: &str, line: u32, character: u32) -> anyhow::Result<u64> {
        self.send_request(
            "textDocument/hover",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
    }

    /// Request go-to-definition.
    pub fn definition(&mut self, uri: &str, line: u32, character: u32) -> anyhow::Result<u64> {
        self.send_request(
            "textDocument/definition",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
    }

    /// Request code actions.
    pub fn code_action(&mut self, uri: &str, line: u32, _character: u32) -> anyhow::Result<u64> {
        self.send_request(
            "textDocument/codeAction",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "range": {
                    "start": { "line": line, "character": 0 },
                    "end": { "line": line, "character": u32::MAX }
                },
                "context": { "diagnostics": [] }
            }),
        )
    }

    /// Read the next message from stdout (blocking).
    pub fn read_message(&mut self) -> anyhow::Result<LspMessage> {
        // Read Content-Length header
        let mut content_length = 0usize;
        let mut buf = String::new();

        loop {
            buf.clear();
            self.stdout.read_line(&mut buf)?;
            let trimmed = buf.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(len_str) = trimmed.strip_prefix("Content-Length: ") {
                content_length = len_str.trim().parse()?;
            }
        }

        // Read body
        let mut body = vec![0u8; content_length];
        self.stdout.read_exact(&mut body)?;

        let value: Value = serde_json::from_slice(&body)?;
        Ok(Self::parse_message(value))
    }

    fn parse_message(value: Value) -> LspMessage {
        let id = value.get("id").and_then(|v| v.as_u64());
        let method = value
            .get("method")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let params = value.get("params").cloned();
        let result = value.get("result").cloned();
        let error = value.get("error").map(|e| LspError {
            code: e.get("code").and_then(|v| v.as_i64()).unwrap_or(0),
            message: e
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        });

        LspMessage {
            id,
            method,
            params,
            result,
            error,
        }
    }

    fn send_message(&mut self, msg: &Value) -> anyhow::Result<()> {
        let body = serde_json::to_string(msg)?;
        let header = format!("Content-Length: {}\r\n\r\n", body.len());

        self.stdin.write_all(header.as_bytes())?;
        self.stdin.write_all(body.as_bytes())?;
        self.stdin.flush()?;
        Ok(())
    }

    /// Shutdown the LSP server.
    pub fn shutdown(&mut self) -> anyhow::Result<()> {
        if let Err(err) = self.send_request("shutdown", Value::Null) {
            log::warn!("LSP shutdown request failed: {}", err);
        }
        if let Err(err) = self.send_notification("exit", Value::Null) {
            log::warn!("LSP exit notification failed: {}", err);
        }
        if let Err(err) = self.child.kill() {
            log::warn!("LSP child kill failed: {}", err);
        }
        Ok(())
    }

    /// Check if the process is still running.
    pub fn is_running(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => false,
            Ok(None) => true,
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_parse_message() {
        let value = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "capabilities": {} }
        });
        let msg = LspTransport::parse_message(value);
        assert_eq!(msg.id, Some(1));
        assert!(msg.result.is_some());
    }

    #[test]
    fn test_parse_notification() {
        let value = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": "file:///test.rs", "diagnostics": [] }
        });
        let msg = LspTransport::parse_message(value);
        assert_eq!(
            msg.method.as_deref(),
            Some("textDocument/publishDiagnostics")
        );
        assert!(msg.id.is_none());
    }
}
