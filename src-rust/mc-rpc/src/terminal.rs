//! Terminal types for mc-rpc

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TermId(pub u64);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[derive(Default)]
pub struct TerminalProfile {
    pub command: Option<String>,
    pub arguments: Option<Vec<String>>,
    pub workdir: Option<String>,
    pub env: Option<HashMap<String, String>>,
}

