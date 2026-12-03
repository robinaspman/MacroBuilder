//! mc-rpc — RPC protocol (ported from lapce-rpc)
//!
//! Core RPC types: messages, request IDs, errors.
//! Adapted from lapce-rpc/src/lib.rs

use serde::{Deserialize, Serialize};
use std::fmt;

/// Unique identifier for an RPC request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestId(pub u64);

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// An RPC error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(-32603, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(-32601, format!("Method not found: {}", method))
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(-32602, message)
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RPC error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

/// An RPC message — either request, response, notification, or error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RpcMessage<Req, Notif, Resp> {
    Request(RequestId, Req),
    Response(RequestId, Resp),
    Notification(Notif),
    Error(RequestId, RpcError),
}

/// Counter for generating unique request IDs.
#[derive(Debug)]
pub struct RpcCounter {
    next: std::sync::atomic::AtomicU64,
}

impl RpcCounter {
    pub fn new() -> Self {
        Self {
            next: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn next(&self) -> RequestId {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        RequestId(id)
    }
}

impl Default for RpcCounter {
    fn default() -> Self {
        Self::new()
    }
}

pub mod buffer;
pub mod bus;
pub mod config;
pub mod dap;
pub mod disposable;
pub mod file;
pub mod notification;
pub mod terminal;

pub use buffer::BufferId;
pub use bus::{BusEvent, BusFrame, PersonaEnvelope};
pub use config::{Config, ConfigChange, ConfigSchema};
pub use dap::{DapId, RunDebugConfig, SourceBreakpoint, ThreadId};
pub use disposable::{CompositeDisposable, Disposable};
pub use file::{FileNodeItem, LineCol, PathObject};
pub use notification::{Notification, NotificationManager, NotificationType};
pub use terminal::{TermId, TerminalProfile};

/// stdio transport for local proxy communication.
pub mod stdio_transport {
    use anyhow::Result;
    use std::io::{Read, Write};
    use std::process::{Child, Command, Stdio};

    fn validate_stdio_program(program: &str) -> Result<()> {
        let ok = !program.trim().is_empty()
            && program.len() <= 128
            && !program.as_bytes().contains(&0)
            && !program.contains('/')
            && !program.contains('\\')
            && !program.contains("..")
            && program.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        anyhow::ensure!(ok, "unsafe stdio child program rejected");
        Ok(())
    }

    fn validate_stdio_args(args: &[&str]) -> Result<()> {
        anyhow::ensure!(
            args.iter().all(|arg| arg.len() <= 4096 && !arg.as_bytes().contains(&0)),
            "unsafe stdio child argument rejected"
        );
        Ok(())
    }

    /// A stdio transport connection to a subprocess.
    pub struct StdioTransport {
        child: Child,
    }

    impl StdioTransport {
        /// Spawn a subprocess and connect via stdio.
        pub fn spawn(program: &str, args: &[&str]) -> Result<Self> {
            validate_stdio_program(program)?;
            validate_stdio_args(args)?;
            let child = Command::new(program)
                .args(args)
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("LC_ALL", "C")
                .env("NO_COLOR", "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            Ok(Self { child })
        }

        /// Get a mutable reference to stdin.
        pub fn stdin(&mut self) -> Option<&mut impl Write> {
            self.child.stdin.as_mut()
        }

        /// Get a mutable reference to stdout.
        pub fn stdout(&mut self) -> Option<&mut impl Read> {
            self.child.stdout.as_mut()
        }

        /// Kill the child process.
        pub fn kill(&mut self) -> Result<()> {
            self.child.kill()?;
            Ok(())
        }

        /// Wait for the child process to exit.
        pub fn wait(&mut self) -> Result<std::process::ExitStatus> {
            Ok(self.child.wait()?)
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_request_id()  -> Result<(), Box<dyn std::error::Error>> {
        let counter = RpcCounter::new();
        let id1 = counter.next();
        let id2 = counter.next();
        assert_ne!(id1, id2);
        assert_eq!(id1.0, 1);
        assert_eq!(id2.0, 2);
    
        Ok(())}

    #[test]
    fn test_rpc_error()  -> Result<(), Box<dyn std::error::Error>> {
        let err = RpcError::internal("something went wrong");
        assert_eq!(err.code, -32603);
        assert_eq!(err.message, "something went wrong");

        let err = RpcError::method_not_found("foo");
        assert_eq!(err.code, -32601);
        assert!(err.message.contains("foo"));
    
        Ok(())}

    #[test]
    fn test_rpc_message_serialize()  -> Result<(), Box<dyn std::error::Error>> {
        use serde_json;

        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
        struct TestReq {
            id: u32,
        }
        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
        struct TestNotif;
        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
        struct TestResp {
            result: String,
        }

        let msg =
            RpcMessage::<TestReq, TestNotif, TestResp>::Request(RequestId(1), TestReq { id: 42 });

        let json = serde_json::to_string(&msg)?;
        let deserialized: RpcMessage<TestReq, TestNotif, TestResp> =
            serde_json::from_str(&json)?;
        assert_eq!(format!("{:?}", msg), format!("{:?}", deserialized));
    
        Ok(())}
}
