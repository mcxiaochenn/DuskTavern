//! Local non-synced Core Memory snapshot cache (`local/memory_cache/<bank_id>.json`)
//! and lag-window extraction cursor state (`local/memory_cache/extract_cursors.json`).
//!
//! Mobile Guardrail #2: Lives strictly inside `local/memory_cache/` (NEVER in `local/index.db`)
//! so deleting/rebuilding `index.db` never wipes cached remote Core impressions or extraction cursors.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::{rfc3339_ms, CoreFact, DuskError, DuskErrorCode};
use crate::storage::vault::{atomic_write_json, validate_safe_id};

pub const DIR_LOCAL_MEMORY_CACHE: &str = "memory_cache";
const FILE_EXTRACT_CURSORS: &str = "_extract_cursors.json";

/// Cached snapshot of a remote bank's Core Memory facts stored at `local/memory_cache/<bank_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedCoreSnapshot {
    pub schema_version: u32,
    pub bank_id: String,
    #[serde(with = "rfc3339_ms")]
    pub cached_at: Timestamp,
    #[serde(default)]
    pub facts: Vec<CoreFact>,
}

fn cache_dir(local_root: &Path) -> PathBuf {
    local_root.join(DIR_LOCAL_MEMORY_CACHE)
}

fn core_cache_path(local_root: &Path, bank_id: &str) -> Result<PathBuf, DuskError> {
    validate_safe_id(bank_id, "bank_id")?;
    Ok(cache_dir(local_root).join(format!("{bank_id}.json")))
}

/// Atomically persists a remote bank's Core Memory facts snapshot under `local/memory_cache/`.
pub fn save_core_cache(
    local_root: &Path,
    bank_id: &str,
    facts: &[CoreFact],
    now: Timestamp,
) -> Result<(), DuskError> {
    let path = core_cache_path(local_root, bank_id)?;
    let snapshot = CachedCoreSnapshot {
        schema_version: 1,
        bank_id: bank_id.to_owned(),
        cached_at: rfc3339_ms::truncate_to_millis(now),
        facts: facts.to_vec(),
    };
    atomic_write_json(&path, &snapshot, "local/memory_cache core snapshot")
}

/// Loads a previously cached Core Memory snapshot for `bank_id`, returning `Ok(None)` when absent.
pub fn load_core_cache(
    local_root: &Path,
    bank_id: &str,
) -> Result<Option<CachedCoreSnapshot>, DuskError> {
    let path = core_cache_path(local_root, bank_id)?;
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.memory.cache_read_failed",
                format!("failed to read core memory cache for '{bank_id}': {err}"),
                false,
            ));
        }
    };
    let parsed: CachedCoreSnapshot = serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.memory.cache_corrupted",
            format!("corrupted core memory cache for '{bank_id}': {err}"),
            false,
        )
    })?;
    Ok(Some(parsed))
}

/// Removes a cached Core Memory snapshot (e.g. when a bank is deleted).
pub fn remove_core_cache(local_root: &Path, bank_id: &str) -> Result<(), DuskError> {
    let path = core_cache_path(local_root, bank_id)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(DuskError::new(
            DuskErrorCode::IoFailure,
            "error.memory.cache_delete_failed",
            format!("failed to remove core memory cache for '{bank_id}': {err}"),
            false,
        )),
    }
}

/// Tracks the last finalized message ID already extracted for `(chat_id, bank_id)`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ExtractCursorDoc {
    schema_version: u32,
    #[serde(default)]
    cursors: BTreeMap<String, String>,
}

fn cursor_key(chat_id: &str, bank_id: &str) -> String {
    format!("{chat_id}::{bank_id}")
}

/// Reads the last extracted message ID for `(chat_id, bank_id)`.
pub fn get_extract_cursor(
    local_root: &Path,
    chat_id: &str,
    bank_id: &str,
) -> Result<Option<String>, DuskError> {
    let path = cache_dir(local_root).join(FILE_EXTRACT_CURSORS);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.memory.cursor_read_failed",
                format!("failed to read extract cursors: {err}"),
                false,
            ));
        }
    };
    let doc: ExtractCursorDoc = serde_json::from_slice(&raw).unwrap_or_default();
    Ok(doc.cursors.get(&cursor_key(chat_id, bank_id)).cloned())
}

/// Atomically updates the last extracted message ID for `(chat_id, bank_id)`.
pub fn set_extract_cursor(
    local_root: &Path,
    chat_id: &str,
    bank_id: &str,
    msg_id: &str,
) -> Result<(), DuskError> {
    let path = cache_dir(local_root).join(FILE_EXTRACT_CURSORS);
    let mut doc = match fs::read(&path) {
        Ok(b) => serde_json::from_slice::<ExtractCursorDoc>(&b).unwrap_or_default(),
        Err(_) => ExtractCursorDoc {
            schema_version: 1,
            cursors: BTreeMap::new(),
        },
    };
    doc.schema_version = 1;
    doc.cursors
        .insert(cursor_key(chat_id, bank_id), msg_id.to_owned());
    atomic_write_json(&path, &doc, "local/memory_cache extract cursors")
}
