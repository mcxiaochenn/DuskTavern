//! Four-layer decoupled long-term memory runtime and backend drivers.
//!
//! PR-3 provides:
//! - [`backend`]: Object-safe [`MemoryBackend`] trait & [`BackendCapabilities`] (zero new crates).
//! - [`local_vault`]: Built-in zero-config [`LocalVaultBackend`] (`Core Memory + SQLite FTS5`
//!   with local CJK bigram fallback — strictly local-first, no external cloud Embedding API).

pub mod backend;
pub mod local_vault;

pub use backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, BoxFuture, CoreFactOp, EntryFilter,
    EntryKind, EntryListPage, EntryMutation, ExtractedBatch, IngestBatch, IngestMessage,
    MemoryBackend, NewEpisodeInput, RecallRequest, RecalledMemory,
};
pub use local_vault::LocalVaultBackend;
