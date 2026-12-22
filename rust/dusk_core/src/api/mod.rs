//! FFI-facing API modules exposed via `flutter_rust_bridge` v2.

pub mod lifecycle;
pub mod types;

pub use lifecycle::{cancel_job, get_core_status, heartbeat_stream, init_core};
pub use types::{CoreHeartbeat, CoreInitConfig, CoreStatus};
