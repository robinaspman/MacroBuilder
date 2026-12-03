//! DAP (Debug Adapter Protocol) types for mc-rpc

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Unique identifier for a debug session
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DapId(pub u64);

/// Thread identifier
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadId(pub u64);

/// A source breakpoint
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceBreakpoint {
    pub line: u32,
    pub column: Option<u32>,
    pub condition: Option<String>,
}

/// Run/Debug configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunDebugConfig {
    pub name: String,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: HashMap<String, String>,
    pub source_map: HashMap<String, String>,
}

/// Debug variable
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub var_type: String,
    pub reference: usize,
}

/// Debug scope (local, global, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scope {
    pub name: String,
    pub variables: Vec<Variable>,
}
