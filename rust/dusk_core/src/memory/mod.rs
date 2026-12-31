//! Four-layer decoupled long-term memory runtime and backend drivers.
//!
//! - [`backend`]: Object-safe [`MemoryBackend`] trait & [`BackendCapabilities`] (zero new crates).
//! - [`local_vault`]: Built-in zero-config [`LocalVaultBackend`] (`Core Memory + SQLite FTS5`
//!   with local CJK bigram fallback — strictly local-first, no external cloud Embedding API).
//! - [`remote_http`]: Generic self-hosted REST driver implementing `docs/MEMORY_HTTP_PROTOCOL.md`.
//! - [`mem0`] / [`zep`]: Remote adapters for Mem0 v1 & Zep v2.
//! - [`cache`]: Local non-synced Core Memory snapshot cache (`local/memory_cache/<bank_id>.json`).
//! - [`outbox`]: Offline idempotent write queue (`local/memory_outbox.jsonl`, outside `index.db`).
//! - [`runtime`]: Concurrent recall with per-backend timeout fuse (`1500ms`) + fallback + flush.
//! - [`extractor`]: Lag-Window memory extraction (`ClientSide` Aux Model + `ServerSide` ingest).

pub mod backend;
pub mod cache;
pub mod extractor;
pub mod local_vault;
pub mod mem0;
pub mod outbox;
pub mod remote_http;
pub mod runtime;
pub mod zep;

pub use backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, BoxFuture, CoreFactOp, EntryFilter,
    EntryKind, EntryListPage, EntryMutation, ExtractedBatch, IngestBatch, IngestMessage,
    MemoryBackend, NewEpisodeInput, RecallRequest, RecalledMemory,
};
pub use cache::{
    get_extract_cursor, load_core_cache, remove_core_cache, save_core_cache, set_extract_cursor,
    CachedCoreSnapshot, DIR_LOCAL_MEMORY_CACHE,
};
pub use extractor::{
    build_extraction_prompt, find_primary_writable_bank_id, parse_extracted_batch_json,
    run_bank_memory_extraction, select_lag_window_messages, AuxLlmCredentials, LagWindowSelection,
    MemoryExtractionOutcome,
};
pub use local_vault::LocalVaultBackend;
pub use mem0::Mem0Backend;
pub use outbox::{
    MemoryOutboxFlushReport, MemoryOutboxItem, MemoryOutboxPayload, MemoryOutboxStore,
    FILE_LOCAL_MEMORY_OUTBOX,
};
pub use remote_http::HttpCustomBackend;
pub use runtime::{
    MemoryDegradeReason, MemoryDeliverResult, MemoryRecallReport, MemoryRecallWarning,
    MemoryRuntime, RecalledBankCore, RecalledBankEpisodes,
};
pub use zep::ZepBackend;
