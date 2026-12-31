//! Offline idempotent write-retry queue (`local/memory_outbox.jsonl`).
//!
//! Mobile Guardrail #3: Stored strictly as a standalone file at `local/memory_outbox.jsonl`
//! (NEVER inside `local/index.db`) so deleting or rebuilding `local/index.db` never loses
//! queued remote memory writes while the user is offline or on flaky mobile networks.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::{new_uuid_v7, rfc3339_ms, DuskError, DuskErrorCode};
use crate::memory::backend::{ExtractedBatch, IngestBatch};
use crate::storage::vault::atomic_write_bytes;

pub const FILE_LOCAL_MEMORY_OUTBOX: &str = "memory_outbox.jsonl";

/// Queued write payload awaiting delivery to a remote memory backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryOutboxPayload {
    Extracted(ExtractedBatch),
    Ingest(IngestBatch),
}

/// Single line stored in `local/memory_outbox.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOutboxItem {
    pub schema_version: u32,
    pub id: String,
    pub bank_id: String,
    pub backend_id: String,
    pub session_id: String,
    pub msg_range: String,
    pub idempotency_key: String,
    pub payload: MemoryOutboxPayload,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(with = "rfc3339_ms")]
    pub created_at: Timestamp,
    #[serde(with = "rfc3339_ms")]
    pub updated_at: Timestamp,
}

/// Summary returned after flushing pending outbox entries.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemoryOutboxFlushReport {
    pub flushed: u32,
    pub failed: u32,
    pub remaining: u32,
}

/// Thread-safe file-backed outbox store at `local/memory_outbox.jsonl`.
pub struct MemoryOutboxStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl MemoryOutboxStore {
    pub fn open(local_root: &Path) -> Self {
        Self {
            path: local_root.join(FILE_LOCAL_MEMORY_OUTBOX),
            lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, DuskError> {
        self.lock.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.outbox_lock_poisoned",
                "memory outbox mutex poisoned",
                false,
            )
        })
    }

    fn load_unlocked(&self) -> Result<Vec<MemoryOutboxItem>, DuskError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.memory.outbox_read_failed",
                    format!("failed to read local/memory_outbox.jsonl: {err}"),
                    false,
                ));
            }
        };

        let mut items = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(item) = serde_json::from_str::<MemoryOutboxItem>(trimmed) {
                items.push(item);
            }
        }
        Ok(items)
    }

    fn save_unlocked(&self, items: &[MemoryOutboxItem]) -> Result<(), DuskError> {
        let mut buf = Vec::new();
        for item in items {
            let line = serde_json::to_string(item).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.memory.outbox_serialize_failed",
                    format!("failed to serialize outbox item '{}': {err}", item.id),
                    false,
                )
            })?;
            buf.extend_from_slice(line.as_bytes());
            buf.push(b'\n');
        }
        atomic_write_bytes(&self.path, &buf, "local/memory_outbox.jsonl")
    }

    /// Enqueues a pending remote write, deduplicating by `(bank_id, idempotency_key)`.
    ///
    /// Returns `Ok(true)` if newly queued or `Ok(false)` if an entry with the same
    /// `(bank_id, idempotency_key)` is already pending.
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue(
        &self,
        bank_id: String,
        backend_id: String,
        session_id: String,
        msg_range: String,
        idempotency_key: String,
        payload: MemoryOutboxPayload,
        last_error: Option<String>,
    ) -> Result<bool, DuskError> {
        let _guard = self.lock_store()?;
        let mut items = self.load_unlocked()?;
        if items
            .iter()
            .any(|it| it.bank_id == bank_id && it.idempotency_key == idempotency_key)
        {
            return Ok(false);
        }
        let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
        items.push(MemoryOutboxItem {
            schema_version: 1,
            id: new_uuid_v7(),
            bank_id,
            backend_id,
            session_id,
            msg_range,
            idempotency_key,
            payload,
            attempts: 1,
            last_error,
            created_at: now,
            updated_at: now,
        });
        self.save_unlocked(&items)?;
        Ok(true)
    }

    /// Lists pending outbox items, optionally filtered by `backend_id`.
    pub fn list_pending(
        &self,
        backend_id_filter: Option<&str>,
    ) -> Result<Vec<MemoryOutboxItem>, DuskError> {
        let _guard = self.lock_store()?;
        let items = self.load_unlocked()?;
        Ok(match backend_id_filter {
            Some(bid) => items.into_iter().filter(|i| i.backend_id == bid).collect(),
            None => items,
        })
    }

    /// Counts pending outbox items, optionally filtered by `backend_id`.
    pub fn count_pending(&self, backend_id_filter: Option<&str>) -> Result<u32, DuskError> {
        let list = self.list_pending(backend_id_filter)?;
        Ok(u32::try_from(list.len()).unwrap_or(u32::MAX))
    }

    /// Removes successfully flushed item IDs atomically.
    pub fn remove_ids(&self, delivered_ids: &HashSet<String>) -> Result<u32, DuskError> {
        if delivered_ids.is_empty() {
            return self.count_pending(None);
        }
        let _guard = self.lock_store()?;
        let mut items = self.load_unlocked()?;
        items.retain(|i| !delivered_ids.contains(&i.id));
        self.save_unlocked(&items)?;
        Ok(u32::try_from(items.len()).unwrap_or(u32::MAX))
    }

    /// Records a retry failure for `item_id` (incrementing `attempts` and updating `last_error`).
    pub fn record_failure(&self, item_id: &str, sanitized_error: String) -> Result<(), DuskError> {
        let _guard = self.lock_store()?;
        let mut items = self.load_unlocked()?;
        let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
        if let Some(item) = items.iter_mut().find(|i| i.id == item_id) {
            item.attempts = item.attempts.saturating_add(1);
            item.last_error = Some(sanitized_error);
            item.updated_at = now;
            self.save_unlocked(&items)?;
        }
        Ok(())
    }

    /// Removes all queued items for a deleted bank or backend.
    pub fn remove_for_bank(&self, bank_id: &str) -> Result<(), DuskError> {
        let _guard = self.lock_store()?;
        let mut items = self.load_unlocked()?;
        let before = items.len();
        items.retain(|i| i.bank_id != bank_id);
        if items.len() != before {
            self.save_unlocked(&items)?;
        }
        Ok(())
    }
}
