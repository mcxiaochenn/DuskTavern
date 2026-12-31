//! Object-safe [`MemoryBackend`] trait and capability contracts.
//!
//! Uses explicit `Pin<Box<dyn Future<...> + Send + 'a>>` matching [`crate::sync::SyncBackend`]
//! so `Arc<dyn MemoryBackend>` works cleanly with zero additional third-party crates.

use std::future::Future;
use std::pin::Pin;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::{
    CoreFact, DuskError, ExtractionMode, MemoryBankMeta, MemoryEpisode, MessageRole,
};

/// Boxed, `Send` future returned by object-safe [`MemoryBackend`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Declares what operations a concrete [`MemoryBackend`] supports so Flutter UI and the
/// extraction pipeline can adapt transparently without backend-specific hacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendCapabilities {
    pub extraction_mode: ExtractionMode,
    pub supports_core_memory: bool,
    pub supports_manual_edit: bool,
    pub supports_batch_sync: bool,
}

/// Connectivity and latency result from [`MemoryBackend::health_check`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendHealthStatus {
    pub healthy: bool,
    pub latency_ms: u64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_version: Option<String>,
}

/// Query parameters for recalling episodic memories during prompt assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecallRequest {
    /// Primary retrieval text (typically latest user turn).
    pub query: String,
    /// Additional recent dialogue snippets to broaden lexical matching.
    pub recent_messages: Vec<String>,
    /// Maximum token budget allocated to recalled episodes for this bank.
    pub token_budget: u32,
    /// Maximum number of episodes to return.
    pub max_items: usize,
}

/// Single recalled episode ranked for prompt injection.
#[derive(Debug, Clone, PartialEq)]
pub struct RecalledMemory {
    pub id: String,
    pub content: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub score: f64,
    pub created_at: Timestamp,
    pub source_chat_id: Option<String>,
}

/// Structured Core Memory mutation emitted by client-side extraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CoreFactOp {
    Upsert {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        key: String,
        content: String,
        #[serde(default)]
        category: String,
    },
    Delete {
        id: String,
    },
}

/// New episodic memory item emitted by client-side extraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewEpisodeInput {
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub importance: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_msg_id: Option<String>,
}

/// Client-side extracted memory changes applied to a `ClientSide` backend.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExtractedBatch {
    #[serde(default)]
    pub core_ops: Vec<CoreFactOp>,
    #[serde(default)]
    pub episodes: Vec<NewEpisodeInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
}

/// Lightweight message projection pushed to `ServerSide` memory backends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestMessage {
    pub id: String,
    pub role: MessageRole,
    pub speaker_name: String,
    pub content: String,
    #[serde(with = "crate::domain::rfc3339_ms")]
    pub created_at: Timestamp,
}

/// Raw finalized dialogue batch pushed to a `ServerSide` backend (e.g., Mem0, Zep, custom NAS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestBatch {
    pub session_id: String,
    pub msg_range: String,
    pub idempotency_key: String,
    pub messages: Vec<IngestMessage>,
}

/// Summary returned after writing extracted memories or ingesting raw messages.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ApplyResult {
    pub core_upserted: u32,
    pub core_deleted: u32,
    pub episodes_added: u32,
    pub messages_ingested: u32,
}

/// Entry filter kind for the Memory Hub UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Core,
    Episode,
}

/// Filter and pagination parameters for [`MemoryBackend::list_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryFilter {
    pub kind: Option<EntryKind>,
    pub query: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

impl Default for EntryFilter {
    fn default() -> Self {
        Self {
            kind: None,
            query: None,
            limit: 50,
            offset: 0,
        }
    }
}

/// Paginated core & episodic entries returned for Memory Hub inspection/editing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EntryListPage {
    pub core_facts: Vec<CoreFact>,
    pub episodes: Vec<MemoryEpisode>,
    pub total_core: usize,
    pub total_episodes: usize,
}

/// Manual CRUD operation triggered by the user in the Memory Hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EntryMutation {
    UpsertCore(CoreFact),
    DeleteCore { id: String },
    UpsertEpisode(MemoryEpisode),
    DeleteEpisode { id: String },
}

/// Unified asynchronous driver contract for local and remote long-term memory backends.
pub trait MemoryBackend: Send + Sync {
    /// Declares static capabilities of this backend driver.
    fn capabilities(&self) -> BackendCapabilities;

    /// Checks reachability and health of the backend.
    fn health_check(&self) -> BoxFuture<'_, Result<BackendHealthStatus, DuskError>>;

    /// Reads always-on core impressions for `bank`.
    fn get_core<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
    ) -> BoxFuture<'a, Result<Vec<CoreFact>, DuskError>>;

    /// Recalls relevant episodic memories for `bank` within `req.token_budget`.
    fn recall<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        req: RecallRequest,
    ) -> BoxFuture<'a, Result<Vec<RecalledMemory>, DuskError>>;

    /// Applies structured client-side extracted memories (`ExtractionMode::ClientSide`).
    fn apply_extracted<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: ExtractedBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>>;

    /// Pushes raw finalized messages for server-side extraction (`ExtractionMode::ServerSide`).
    fn ingest_messages<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: IngestBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>>;

    /// Lists core & episodic entries for browsing and searching in the Memory Hub.
    fn list_entries<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        filter: EntryFilter,
    ) -> BoxFuture<'a, Result<EntryListPage, DuskError>>;

    /// Applies a manual user edit/delete operation in the Memory Hub.
    fn mutate_entry<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        op: EntryMutation,
    ) -> BoxFuture<'a, Result<(), DuskError>>;
}
