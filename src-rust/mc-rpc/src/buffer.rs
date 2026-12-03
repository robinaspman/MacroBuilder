//! Buffer types for mc-rpc

use serde::{Deserialize, Serialize};

/// Unique identifier for a buffer
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BufferId(pub u64);

impl BufferId {
    pub fn new(id: u64) -> Self {
        Self(id)
    }
}
