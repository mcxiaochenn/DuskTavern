//! Data transfer types exposed across the `flutter_rust_bridge` v2 boundary.

use serde::{Deserialize, Serialize};

/// Configuration passed once from Flutter when initializing the Rust core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreInitConfig {
    pub vault_dir: String,
    pub local_dir: String,
    pub device_id: String,
    pub app_version: String,
}

/// Snapshot of the Rust core runtime status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreStatus {
    pub initialized: bool,
    pub core_version: String,
    pub device_id: String,
    pub active_jobs: u32,
}

/// Periodic heartbeat event emitted via `StreamSink` for FFI smoke verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreHeartbeat {
    pub job_id: String,
    pub seq: u64,
    pub timestamp_ms: i64,
}
