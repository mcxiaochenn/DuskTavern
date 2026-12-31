//! Three-way incremental multi-device sync execution engine.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5.1–§5.4 and TASK 9:
//! 1. Validates/initializes remote `vault/meta/vault.json` (hard v0.4 E2EE block gate + `vault_id` guard).
//! 2. Checks `local_gc_epoch < remote_vault.gc_epoch` to force Full Reconcile mode (prevents
//!    reconnected evicted devices from resurrecting garbage-collected entities).
//! 3. Scans local `vault/` and remote index (`NativeCas` object listing or `ImmutableManifestLog`
//!    per-device manifest aggregation).
//! 4. Pulls missing immutable `blobs/` with strict SHA-256 verification before persisting.
//! 5. Pulls and merges changed entities (`merge_entity_three_way`) and chats/group chats (strict
//!    4-step `merge_chat_bundle` / `merge_group_chat_bundle`).
//! 6. Pushes new immutable `blobs/` (skipping paths already present on remote for zero re-upload).
//! 7. Pushes changed entities/chats (`NativeCas`: conditional `If-None-Match: *` / `If-Match` with
//!    up to `max_cas_retries` 412/409 pull-merge-retry cycles; `ImmutableManifestLog`: content-
//!    addressed snapshots + append-only delta manifest; `SingleWriterReadOnly`: skips pushes).
//! 8. Updates `vault/meta/devices/<device_id>.json` heartbeat and optionally runs safe tombstone GC.
//! 9. Incrementally refreshes `local/index.db` for changed paths only.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::domain::{
    derive_device_short, rfc3339_ms, ChatMeta, DuskError, DuskErrorCode, EntityMeta, GroupChatMeta,
    Hlc, Timestamp, CONTENT_HASH_PREFIX,
};
use crate::storage::blobs::validate_blob_rel_path;
use crate::storage::vault::{
    atomic_write_bytes, validate_safe_id, VaultMeta, DIR_BLOBS, DIR_CHARACTERS, DIR_CHATS,
    DIR_GROUP_CHATS, DIR_MEMORY_BACKENDS, DIR_MEMORY_BANKS, DIR_PERSONAS, DIR_PRESETS,
    DIR_WORLD_INFO, FILE_CHAT_MESSAGES, FILE_CHAT_META, FILE_MEMORY_CORE, FILE_MEMORY_EPISODES,
    FILE_MEMORY_META,
};
use crate::storage::StorageEngine;
use crate::sync::backend::{PutCondition, RemoteObjectMeta, SyncBackend, SyncConcurrencyMode};
use crate::sync::conflict::{
    merge_chat_bundle, merge_entity_three_way, merge_group_chat_bundle,
    merge_memory_episodes_jsonl, write_conflict_archive, EntityVersion, MessagesSide,
    ThreeWayMergeInput, ThreeWayMergeOutcome,
};
use crate::sync::envelope::{decode_payload, ensure_plaintext_vault_compatible};
use crate::sync::gc::{
    can_physically_gc_tombstone, device_ack_object_path, save_local_device_ack, DeviceAckRecord,
    GcPolicy, TombstoneRecord, DEVICE_ACK_DIR_PREFIX,
};
use crate::sync::state::{
    commit_entry_baseline, load_sync_state, manifest_object_path, merge_device_manifests,
    remove_entry_baseline, save_sync_state_atomic, snapshot_object_path, DeviceDeltaManifest,
    DeviceManifestEntry, SyncBaselineEntry, MANIFEST_DIR_PREFIX, MANIFEST_SCHEMA_VERSION,
};

const DEFAULT_MAX_CAS_RETRIES: usize = 3;
const VAULT_META_REL: &str = "vault/meta/vault.json";

/// Execution parameters for [`run_sync`].
#[derive(Debug, Clone)]
pub struct SyncOptions {
    pub device_id: String,
    pub device_name: String,
    pub concurrency_mode: SyncConcurrencyMode,
    pub max_cas_retries: usize,
    pub gc_policy: Option<GcPolicy>,
    /// Extra caller-supplied tombstone candidates for safe wall-clock-free physical GC.
    ///
    /// Production candidates do **not** need to be listed here: when `gc_policy` is set, Step 8
    /// also discovers every soft-deleted entity file in the local vault and derives its
    /// `origin_device_id` / `tombstone_seq` from the remote device acknowledgement records.
    pub pending_tombstones: Vec<TombstoneRecord>,
    pub now: Timestamp,
}

impl SyncOptions {
    /// Creates default sync options for `device_id` using the given verified concurrency mode.
    pub fn new(
        device_id: impl Into<String>,
        device_name: impl Into<String>,
        concurrency_mode: SyncConcurrencyMode,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            device_name: device_name.into(),
            concurrency_mode,
            max_cas_retries: DEFAULT_MAX_CAS_RETRIES,
            gc_policy: None,
            pending_tombstones: Vec::new(),
            now: Timestamp::now(),
        }
    }
}

/// Live progress notifications emitted during [`run_sync`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncProgressEvent {
    Scanning,
    Pulling {
        done: usize,
        total: usize,
        path: String,
    },
    Pushing {
        done: usize,
        total: usize,
        path: String,
    },
    ConflictDetected {
        path: String,
        conflict_file: String,
    },
    Reindexing,
    Finished(SyncRunSummary),
    Cancelled,
    Error(DuskError),
}

/// Structured summary returned at the end of a sync cycle.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SyncRunSummary {
    pub pulled_blobs: u32,
    pub pushed_blobs: u32,
    pub skipped_blobs: u32,
    pub pulled_entities: u32,
    pub pushed_entities: u32,
    pub merged_chats: u32,
    pub conflicts_created: u32,
    pub cas_retries: u32,
    pub gc_deleted: u32,
    pub full_reconcile_triggered: bool,
    pub read_only_mode: bool,
    pub remote_gc_epoch: u64,
    pub vault_id: String,
    pub changed_paths: Vec<String>,
}

#[derive(Debug, Clone)]
struct LocalFileMeta {
    rel_path: String,
    bytes: Vec<u8>,
    content_hash: String,
    hlc: String,
}

#[derive(Debug, Clone)]
struct PushEntityTask {
    rel_path: String,
    entity_type: String,
    entity_id: String,
    bytes: Vec<u8>,
    content_hash: String,
    hlc: String,
    expected_etag: Option<String>,
}

#[derive(Debug, Clone)]
struct PushChatTask {
    is_group: bool,
    chat_id: String,
    meta_rel: String,
    msgs_rel: String,
    meta_bytes: Vec<u8>,
    meta_hash: String,
    meta_hlc: String,
    meta_expected_etag: Option<String>,
    msgs_bytes: Vec<u8>,
    msgs_hash: String,
    msgs_hlc: String,
    msgs_expected_etag: Option<String>,
}

#[derive(Debug, Clone)]
struct PushEpisodesTask {
    bank_id: String,
    rel_path: String,
    bytes: Vec<u8>,
    content_hash: String,
    hlc: String,
    expected_etag: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingManifestUpload {
    rel_path: String,
    bytes: Vec<u8>,
    content_hash: String,
    hlc: String,
    deleted: bool,
    absorbed_snapshot_hashes: Vec<String>,
}

fn cancelled_err() -> DuskError {
    DuskError::new(
        DuskErrorCode::Cancelled,
        "error.sync.cancelled",
        "sync operation cancelled",
        false,
    )
}

async fn emit_progress(tx: &Option<mpsc::Sender<SyncProgressEvent>>, event: SyncProgressEvent) {
    if let Some(sender) = tx {
        let _ = sender.send(event).await;
    }
}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), DuskError> {
    if cancel.is_cancelled() {
        Err(cancelled_err())
    } else {
        Ok(())
    }
}

fn sha256_prefixed(bytes: &[u8]) -> String {
    format!(
        "{CONTENT_HASH_PREFIX}{}",
        hex::encode(Sha256::digest(bytes))
    )
}

fn local_path_for_vault_rel(vault_root: &Path, rel_path: &str) -> PathBuf {
    let sub = rel_path.strip_prefix("vault/").unwrap_or(rel_path);
    vault_root.join(sub)
}

fn fallback_hlc(now: Timestamp, device_short: &str) -> String {
    Hlc::new(now.as_millisecond().max(0), 0, device_short)
        .map(|h| h.to_canonical_string())
        .unwrap_or_else(|_| format!("{:013}-0000-{device_short}", now.as_millisecond().max(0)))
}

fn extract_entity_hash_and_hlc(bytes: &[u8], fallback_hlc: &str) -> (String, String, bool) {
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) {
        let hash = val
            .get("content_hash")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| sha256_prefixed(bytes));
        let hlc = val
            .get("hlc")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| fallback_hlc.to_owned());
        let deleted = val
            .get("deleted")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        return (hash, hlc, deleted);
    }
    (sha256_prefixed(bytes), fallback_hlc.to_owned(), false)
}

fn scan_local_ordinary_entities(
    vault_root: &Path,
    default_hlc: &str,
) -> Result<BTreeMap<String, LocalFileMeta>, DuskError> {
    let mut out = BTreeMap::new();
    let dirs = [
        (DIR_CHARACTERS, "character"),
        (DIR_PERSONAS, "persona"),
        (DIR_WORLD_INFO, "world_info"),
        (DIR_PRESETS, "preset"),
        (DIR_MEMORY_BACKENDS, "memory_backend"),
    ];
    for (dir_name, entity_type) in dirs {
        let dir = vault_root.join(dir_name);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let Some(fname) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if fname.starts_with('.') {
                continue;
            }
            let Some(id) = fname.strip_suffix(".json") else {
                continue;
            };
            if validate_safe_id(id, entity_type).is_err() {
                continue;
            }
            let bytes = fs::read(entry.path()).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.sync.local_read_failed",
                    format!("failed to read local {dir_name}/{fname}: {err}"),
                    false,
                )
            })?;
            let (content_hash, hlc, _) = extract_entity_hash_and_hlc(&bytes, default_hlc);
            let rel_path = format!("vault/{dir_name}/{fname}");
            out.insert(
                rel_path.clone(),
                LocalFileMeta {
                    rel_path,
                    bytes,
                    content_hash,
                    hlc,
                },
            );
        }
    }

    // Also include `vault/memory_banks/<bank_id>/{meta.json, core.json}` as three-way entities.
    let banks_dir = vault_root.join(DIR_MEMORY_BANKS);
    if let Ok(bank_entries) = fs::read_dir(&banks_dir) {
        for entry in bank_entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let Some(bank_id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if validate_safe_id(&bank_id, "bank_id").is_err() {
                continue;
            }
            for fname in [FILE_MEMORY_META, FILE_MEMORY_CORE] {
                let path = entry.path().join(fname);
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                let bytes = fs::read(&path).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::IoFailure,
                        "error.sync.local_read_failed",
                        format!("failed to read local {DIR_MEMORY_BANKS}/{bank_id}/{fname}: {err}"),
                        false,
                    )
                })?;
                let (content_hash, hlc, _) = extract_entity_hash_and_hlc(&bytes, default_hlc);
                let rel_path = format!("vault/{DIR_MEMORY_BANKS}/{bank_id}/{fname}");
                out.insert(
                    rel_path.clone(),
                    LocalFileMeta {
                        rel_path,
                        bytes,
                        content_hash,
                        hlc,
                    },
                );
            }
        }
    }
    Ok(out)
}

fn scan_local_blobs(vault_root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let blobs_dir = vault_root.join(DIR_BLOBS);
    let Ok(shards) = fs::read_dir(&blobs_dir) else {
        return out;
    };
    for shard_entry in shards.flatten() {
        let Ok(sft) = shard_entry.file_type() else {
            continue;
        };
        if sft.is_symlink() || !sft.is_dir() {
            continue;
        }
        let Some(shard_name) = shard_entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(files) = fs::read_dir(shard_entry.path()) else {
            continue;
        };
        for file_entry in files.flatten() {
            let Ok(fft) = file_entry.file_type() else {
                continue;
            };
            if fft.is_symlink() || !fft.is_file() {
                continue;
            }
            let Some(file_name) = file_entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let rel_no_vault = format!("{DIR_BLOBS}/{shard_name}/{file_name}");
            if validate_blob_rel_path(&rel_no_vault).is_ok() {
                out.insert(format!("vault/{rel_no_vault}"));
            }
        }
    }
    out
}

fn scan_local_chat_ids(vault_root: &Path, is_group: bool) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let root = vault_root.join(if is_group { DIR_GROUP_CHATS } else { DIR_CHATS });
    let Ok(entries) = fs::read_dir(&root) else {
        return ids;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if validate_safe_id(&id, "chat_id").is_ok() {
            ids.insert(id);
        }
    }
    ids
}

fn scan_local_memory_bank_ids(vault_root: &Path) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let root = vault_root.join(DIR_MEMORY_BANKS);
    let Ok(entries) = fs::read_dir(&root) else {
        return ids;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if validate_safe_id(&id, "bank_id").is_ok() {
            ids.insert(id);
        }
    }
    ids
}

fn parse_ordinary_entity_rel(rel_path: &str) -> Option<(String, String)> {
    let sub = rel_path.strip_prefix("vault/")?;
    let parts: Vec<&str> = sub.split('/').collect();
    match parts.as_slice() {
        [dir, file] => {
            let id = file.strip_suffix(".json")?;
            let entity_type = match *dir {
                DIR_CHARACTERS => "character",
                DIR_PERSONAS => "persona",
                DIR_WORLD_INFO => "world_info",
                DIR_PRESETS => "preset",
                DIR_MEMORY_BACKENDS => "memory_backend",
                _ => return None,
            };
            validate_safe_id(id, entity_type).ok()?;
            Some((entity_type.to_owned(), id.to_owned()))
        }
        [DIR_MEMORY_BANKS, bank_id, file] => {
            let entity_type = match *file {
                FILE_MEMORY_META => "memory_bank_meta",
                FILE_MEMORY_CORE => "memory_bank_core",
                _ => return None,
            };
            validate_safe_id(bank_id, entity_type).ok()?;
            Some((entity_type.to_owned(), (*bank_id).to_owned()))
        }
        _ => None,
    }
}

fn parse_memory_episodes_rel(rel_path: &str) -> Option<String> {
    let sub = rel_path.strip_prefix("vault/")?;
    let mut parts = sub.split('/');
    let dir = parts.next()?;
    let bank_id = parts.next()?;
    let file = parts.next()?;
    if parts.next().is_some() || dir != DIR_MEMORY_BANKS || file != FILE_MEMORY_EPISODES {
        return None;
    }
    validate_safe_id(bank_id, "bank_id").ok()?;
    Some(bank_id.to_owned())
}

fn parse_chat_rel(rel_path: &str) -> Option<(bool, String)> {
    let sub = rel_path.strip_prefix("vault/")?;
    let mut parts = sub.split('/');
    let dir = parts.next()?;
    let id = parts.next()?;
    let file = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if file != FILE_CHAT_META && file != FILE_CHAT_MESSAGES {
        return None;
    }
    let is_group = match dir {
        DIR_CHATS => false,
        DIR_GROUP_CHATS => true,
        _ => return None,
    };
    validate_safe_id(id, "chat_id").ok()?;
    Some((is_group, id.to_owned()))
}

fn is_blob_rel(rel_path: &str) -> bool {
    rel_path
        .strip_prefix("vault/")
        .is_some_and(|sub| validate_blob_rel_path(sub).is_ok())
}

fn chat_paths(is_group: bool, chat_id: &str) -> (String, String) {
    let dir = if is_group { DIR_GROUP_CHATS } else { DIR_CHATS };
    (
        format!("vault/{dir}/{chat_id}/{FILE_CHAT_META}"),
        format!("vault/{dir}/{chat_id}/{FILE_CHAT_MESSAGES}"),
    )
}

/// Reads every remote device acknowledgement record under `vault/meta/devices/`.
///
/// `strict = true` fails closed on any unreadable, undecodable, or unparsable record (required
/// before physical tombstone GC). `strict = false` silently skips such records, which can only
/// ever delay — never accelerate — a peer's `applied_generations` advancement.
async fn read_remote_device_acks(
    backend: &dyn SyncBackend,
    strict: bool,
) -> Result<Vec<DeviceAckRecord>, DuskError> {
    let mut out = Vec::new();
    for dev_obj in backend.list(DEVICE_ACK_DIR_PREFIX).await? {
        let raw = match backend.get(&dev_obj.path).await {
            Ok(raw) => raw,
            Err(err) if strict => return Err(err),
            Err(_) => continue,
        };
        let decoded = match decode_payload(0, &raw) {
            Ok(decoded) => decoded,
            Err(err) if strict => return Err(err),
            Err(_) => continue,
        };
        match serde_json::from_slice::<DeviceAckRecord>(&decoded) {
            Ok(rec) => out.push(rec),
            Err(err) if strict => {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.sync.invalid_device_ack",
                    format!("failed to parse device ack '{}': {err}", dev_obj.path),
                    false,
                ));
            }
            Err(_) => continue,
        }
    }
    Ok(out)
}

/// A soft-deleted entity file discovered in the local vault, pending origin resolution.
struct LocalTombstoneCandidate {
    rel_path: String,
    origin_device_short: String,
    deleted_at: Timestamp,
}

/// Scans local single-file entities (`characters/`, `personas/`, `world_info/`, `presets/`,
/// `memory_backends/`) for soft-deleted tombstones.
///
/// Chat bundles are intentionally excluded: their remote representation spans `meta.json` plus
/// `messages.jsonl`, so a single-object tombstone delete would leave a half-removed chat. Such
/// candidates can still be supplied explicitly through `SyncOptions::pending_tombstones`.
fn scan_local_tombstone_candidates(vault_root: &Path) -> Vec<LocalTombstoneCandidate> {
    let mut rel_paths: Vec<String> = Vec::new();
    for dir_name in [
        DIR_CHARACTERS,
        DIR_PERSONAS,
        DIR_WORLD_INFO,
        DIR_PRESETS,
        DIR_MEMORY_BACKENDS,
    ] {
        let Ok(entries) = fs::read_dir(vault_root.join(dir_name)) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let Some(fname) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if fname.starts_with('.') || !fname.ends_with(".json") {
                continue;
            }
            rel_paths.push(format!("vault/{dir_name}/{fname}"));
        }
    }

    let mut out = Vec::new();
    for rel_path in rel_paths {
        let Ok(bytes) = fs::read(local_path_for_vault_rel(vault_root, &rel_path)) else {
            continue;
        };
        let Ok(meta) = serde_json::from_slice::<EntityMeta>(&bytes) else {
            continue;
        };
        if !meta.deleted {
            continue;
        }
        let Some(deleted_at) = meta.deleted_at else {
            continue;
        };
        out.push(LocalTombstoneCandidate {
            rel_path,
            // Empty fallback can never match a derived device_short, so an unparsable HLC fails closed.
            origin_device_short: hlc_device_short(&meta.hlc, "").to_owned(),
            deleted_at,
        });
    }
    out
}

/// Merges caller-supplied tombstone candidates with production-discovered ones.
///
/// A discovered candidate is only emitted when (a) its tombstone HLC `device_short` resolves to a
/// known device and (b) that origin device currently announces a published generation on its
/// remote ack record. `tombstone_seq` is bound to the origin's **currently announced** generation,
/// which is deliberately conservative: it also requires every active device (including this one)
/// to have applied that origin through the same generation before `can_physically_gc_tombstone`
/// can return `true`. Unresolvable candidates are skipped (fail closed).
fn build_pending_tombstones(
    vault_root: &Path,
    devices: &[DeviceAckRecord],
    explicit: &[TombstoneRecord],
) -> Vec<TombstoneRecord> {
    let mut out: BTreeMap<String, TombstoneRecord> = BTreeMap::new();
    for tomb in explicit {
        out.insert(tomb.rel_path.clone(), tomb.clone());
    }

    let mut short_map: BTreeMap<String, &str> = BTreeMap::new();
    for dev in devices {
        short_map.insert(derive_device_short(&dev.device_id), dev.device_id.as_str());
    }

    for cand in scan_local_tombstone_candidates(vault_root) {
        if out.contains_key(&cand.rel_path) {
            continue;
        }
        let Some(origin_device_id) = short_map.get(&cand.origin_device_short).copied() else {
            continue;
        };
        let Some(tombstone_seq) = devices
            .iter()
            .find(|d| d.device_id == origin_device_id)
            .and_then(|d| d.applied_generations.get(origin_device_id).copied())
            .filter(|seq| *seq >= 1)
        else {
            // Origin never announced a published generation: fail closed, never guess.
            continue;
        };
        out.insert(
            cand.rel_path.clone(),
            TombstoneRecord {
                rel_path: cand.rel_path,
                origin_device_id: origin_device_id.to_owned(),
                tombstone_seq,
                deleted_at: cand.deleted_at,
            },
        );
    }

    out.into_values().collect()
}

fn make_baseline_entry(
    etag: Option<String>,
    content_hash: String,
    hlc: Option<String>,
    now: Timestamp,
) -> SyncBaselineEntry {
    make_baseline_entry_with_absorbed(etag, content_hash, hlc, now, Vec::new())
}

fn make_baseline_entry_with_absorbed(
    etag: Option<String>,
    content_hash: String,
    hlc: Option<String>,
    now: Timestamp,
    absorbed_snapshot_hashes: Vec<String>,
) -> SyncBaselineEntry {
    SyncBaselineEntry {
        base_etag: etag,
        base_content_hash: content_hash,
        base_hlc: hlc,
        last_synced_at: rfc3339_ms::format_rfc3339_ms(now),
        absorbed_snapshot_hashes,
    }
}

/// Runs a full three-way incremental synchronization cycle against `backend`.
pub async fn run_sync(
    storage: &StorageEngine,
    backend: &dyn SyncBackend,
    options: SyncOptions,
    cancel: CancellationToken,
    progress: Option<mpsc::Sender<SyncProgressEvent>>,
) -> Result<SyncRunSummary, DuskError> {
    let result = run_sync_inner(storage, backend, options, cancel, &progress).await;
    match &result {
        Ok(summary) => emit_progress(&progress, SyncProgressEvent::Finished(summary.clone())).await,
        Err(err) if err.code == DuskErrorCode::Cancelled => {
            emit_progress(&progress, SyncProgressEvent::Cancelled).await
        }
        Err(err) => emit_progress(&progress, SyncProgressEvent::Error(err.clone())).await,
    }
    result
}

async fn run_sync_inner(
    storage: &StorageEngine,
    backend: &dyn SyncBackend,
    options: SyncOptions,
    cancel: CancellationToken,
    progress: &Option<mpsc::Sender<SyncProgressEvent>>,
) -> Result<SyncRunSummary, DuskError> {
    validate_safe_id(&options.device_id, "device_id")?;
    let device_short = derive_device_short(&options.device_id);
    let default_hlc = fallback_hlc(options.now, &device_short);
    let read_only = options.concurrency_mode == SyncConcurrencyMode::SingleWriterReadOnly;
    let use_manifest_log = options.concurrency_mode == SyncConcurrencyMode::ImmutableManifestLog;

    let mut summary = SyncRunSummary {
        read_only_mode: read_only,
        ..SyncRunSummary::default()
    };

    emit_progress(progress, SyncProgressEvent::Scanning).await;
    check_cancelled(&cancel)?;

    // -------------------------------------------------------------------------
    // Step 1: Initialize / validate remote `vault/meta/vault.json`
    // -------------------------------------------------------------------------
    let local_root = storage.local_root();
    let vault_root = storage.vault_root();
    let mut sync_state = load_sync_state(local_root)?;
    let local_device_seq_at_start = sync_state.local_device_seq;
    let local_vault_meta = storage.vault_meta()?;

    let remote_vault_meta = match backend.head(VAULT_META_REL).await? {
        Some(_) => {
            let raw = backend.get(VAULT_META_REL).await?;
            let decoded = decode_payload(0, &raw)?;
            let parsed: VaultMeta = serde_json::from_slice(&decoded).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.sync.invalid_vault_meta",
                    format!("failed to parse remote vault.json: {err}"),
                    false,
                )
            })?;
            ensure_plaintext_vault_compatible(&parsed)?;
            if let Some(ref bound_id) = sync_state.remote_vault_id {
                if bound_id != &parsed.vault_id {
                    return Err(DuskError::new(
                        DuskErrorCode::SyncConflict,
                        "error.sync.vault_id_mismatch",
                        format!(
                            "remote vault_id '{}' does not match bound vault_id '{bound_id}'",
                            parsed.vault_id
                        ),
                        false,
                    ));
                }
            }
            parsed
        }
        None => {
            if !read_only {
                let bytes = serde_json::to_vec_pretty(&local_vault_meta).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::InternalError,
                        "error.sync.serialize_failed",
                        format!("failed to serialize vault.json: {err}"),
                        false,
                    )
                })?;
                let cond = if options.concurrency_mode == SyncConcurrencyMode::NativeCas {
                    PutCondition::IfNoneMatchAny
                } else {
                    PutCondition::Unconditional
                };
                match backend.put(VAULT_META_REL, bytes, cond).await {
                    Ok(_) => local_vault_meta.clone(),
                    Err(err) if err.code == DuskErrorCode::SyncConflict => {
                        let raw = backend.get(VAULT_META_REL).await?;
                        let decoded = decode_payload(0, &raw)?;
                        let parsed: VaultMeta = serde_json::from_slice(&decoded).map_err(|e| {
                            DuskError::new(
                                DuskErrorCode::FormatCorrupted,
                                "error.sync.invalid_vault_meta",
                                format!("failed to parse remote vault.json: {e}"),
                                false,
                            )
                        })?;
                        ensure_plaintext_vault_compatible(&parsed)?;
                        if let Some(ref bound_id) = sync_state.remote_vault_id {
                            if bound_id != &parsed.vault_id {
                                return Err(DuskError::new(
                                    DuskErrorCode::SyncConflict,
                                    "error.sync.vault_id_mismatch",
                                    format!(
                                        "remote vault_id '{}' does not match bound vault_id '{bound_id}'",
                                        parsed.vault_id
                                    ),
                                    false,
                                ));
                            }
                        }
                        parsed
                    }
                    Err(err) => return Err(err),
                }
            } else {
                local_vault_meta.clone()
            }
        }
    };

    summary.vault_id = remote_vault_meta.vault_id.clone();
    summary.remote_gc_epoch = remote_vault_meta.gc_epoch;
    sync_state.remote_vault_id = Some(remote_vault_meta.vault_id.clone());
    sync_state.concurrency_mode = options.concurrency_mode;

    // -------------------------------------------------------------------------
    // Step 2: Check `gc_epoch` anti-resurrection gate
    // -------------------------------------------------------------------------
    let full_reconcile = sync_state.local_gc_epoch < remote_vault_meta.gc_epoch;
    summary.full_reconcile_triggered = full_reconcile;
    let prev_baselines = sync_state.entries.clone();

    if local_vault_meta.gc_epoch < remote_vault_meta.gc_epoch {
        let mut updated_local_meta = local_vault_meta.clone();
        updated_local_meta.gc_epoch = remote_vault_meta.gc_epoch;
        storage.save_vault_meta(&updated_local_meta)?;
    }

    check_cancelled(&cancel)?;

    // -------------------------------------------------------------------------
    // Step 3: Three-way scan of local vault & remote listing / manifests
    // -------------------------------------------------------------------------
    let local_entities = scan_local_ordinary_entities(vault_root, &default_hlc)?;
    let local_blobs = scan_local_blobs(vault_root);
    let local_single_chats = scan_local_chat_ids(vault_root, false);
    let local_group_chats = scan_local_chat_ids(vault_root, true);
    let local_memory_banks = scan_local_memory_bank_ids(vault_root);

    let mut remote_objects: BTreeMap<String, RemoteObjectMeta> = BTreeMap::new();
    let mut remote_blobs: BTreeSet<String> = BTreeSet::new();
    let mut manifest_heads: BTreeMap<String, Vec<DeviceManifestEntry>> = BTreeMap::new();

    // Peer published generations MUST be snapshotted BEFORE the remote listing below: a device
    // writes its own ack record only after its pushes have landed, so every generation announced
    // at this point is guaranteed to be visible in the listing we are about to pull and apply.
    // Anything a peer publishes after this snapshot is deliberately NOT counted as applied, which
    // keeps `applied_generations` advancing in NativeCas mode without ever over-claiming.
    let mut observed_device_seqs: BTreeMap<String, u64> = BTreeMap::new();
    if !read_only {
        check_cancelled(&cancel)?;
        for rec in read_remote_device_acks(backend, false).await? {
            if rec.device_id == options.device_id {
                // Own record: this device's published generation is advanced in Step 8.
                continue;
            }
            if let Some(seq) = rec.applied_generations.get(&rec.device_id).copied() {
                let slot = observed_device_seqs
                    .entry(rec.device_id.clone())
                    .or_insert(0);
                *slot = (*slot).max(seq);
            }
        }
    }

    if use_manifest_log {
        let manifest_objs = backend.list(MANIFEST_DIR_PREFIX).await?;
        let mut manifests = Vec::new();
        for obj in manifest_objs {
            check_cancelled(&cancel)?;
            let raw = backend.get(&obj.path).await?;
            let decoded = decode_payload(0, &raw)?;
            if let Ok(m) = serde_json::from_slice::<DeviceDeltaManifest>(&decoded) {
                observed_device_seqs
                    .entry(m.device_id.clone())
                    .and_modify(|s| *s = (*s).max(m.seq))
                    .or_insert(m.seq);
                manifests.push(m);
            }
        }
        manifest_heads = merge_device_manifests(&manifests);
        for blob_obj in backend.list("vault/blobs").await? {
            if is_blob_rel(&blob_obj.path) {
                remote_blobs.insert(blob_obj.path.clone());
                remote_objects.insert(blob_obj.path.clone(), blob_obj);
            }
        }
    } else {
        for obj in backend.list("vault").await? {
            if is_blob_rel(&obj.path) {
                remote_blobs.insert(obj.path.clone());
            }
            remote_objects.insert(obj.path.clone(), obj);
        }
    }

    let mut changed_paths: BTreeSet<String> = BTreeSet::new();
    let mut entity_push_queue: Vec<PushEntityTask> = Vec::new();
    let mut chat_push_queue: Vec<PushChatTask> = Vec::new();
    let mut episodes_push_queue: Vec<PushEpisodesTask> = Vec::new();
    let mut manifest_uploads: Vec<PendingManifestUpload> = Vec::new();

    // -------------------------------------------------------------------------
    // Step 4: Pull missing immutable `blobs/` with strict SHA-256 verification
    // -------------------------------------------------------------------------
    let blobs_to_pull: Vec<String> = remote_blobs.difference(&local_blobs).cloned().collect();
    for (idx, rel_path) in blobs_to_pull.iter().enumerate() {
        check_cancelled(&cancel)?;
        emit_progress(
            progress,
            SyncProgressEvent::Pulling {
                done: idx + 1,
                total: blobs_to_pull.len(),
                path: rel_path.clone(),
            },
        )
        .await;
        let sub = rel_path.strip_prefix("vault/").unwrap_or(rel_path);
        let (expected_hex, _) = validate_blob_rel_path(sub)?;
        let bytes = backend.get(rel_path).await?;
        let actual_hex = hex::encode(Sha256::digest(&bytes));
        if actual_hex != expected_hex {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.blob_hash_mismatch",
                format!(
                    "pulled blob '{rel_path}' SHA-256 mismatch (expected {expected_hex}, got {actual_hex})"
                ),
                false,
            ));
        }
        atomic_write_bytes(
            &local_path_for_vault_rel(vault_root, rel_path),
            &bytes,
            rel_path,
        )?;
        summary.pulled_blobs = summary.pulled_blobs.saturating_add(1);
    }

    // -------------------------------------------------------------------------
    // Step 5A: Pull & merge ordinary entities
    // -------------------------------------------------------------------------
    let mut all_entity_paths: BTreeSet<String> = local_entities.keys().cloned().collect();
    if use_manifest_log {
        for p in manifest_heads.keys() {
            if parse_ordinary_entity_rel(p).is_some() {
                all_entity_paths.insert(p.clone());
            }
        }
    } else {
        for p in remote_objects.keys() {
            if parse_ordinary_entity_rel(p).is_some() {
                all_entity_paths.insert(p.clone());
            }
        }
    }

    for rel_path in all_entity_paths {
        check_cancelled(&cancel)?;
        let Some((entity_type, entity_id)) = parse_ordinary_entity_rel(&rel_path) else {
            continue;
        };
        let local_opt = local_entities.get(&rel_path);
        let base_opt = prev_baselines.get(&rel_path);

        if use_manifest_log {
            let remote_cands = manifest_heads.get(&rel_path).cloned().unwrap_or_default();
            match (local_opt, remote_cands.is_empty()) {
                (None, true) => continue,
                (Some(local), true) => {
                    if full_reconcile && base_opt.is_some() {
                        let _ = fs::remove_file(local_path_for_vault_rel(vault_root, &rel_path));
                        remove_entry_baseline(local_root, &mut sync_state, &rel_path)?;
                        changed_paths.insert(rel_path);
                        continue;
                    }
                    let (_, _, deleted) = extract_entity_hash_and_hlc(&local.bytes, &default_hlc);
                    manifest_uploads.push(PendingManifestUpload {
                        rel_path: local.rel_path.clone(),
                        bytes: local.bytes.clone(),
                        content_hash: local.content_hash.clone(),
                        hlc: local.hlc.clone(),
                        deleted,
                        absorbed_snapshot_hashes: Vec::new(),
                    });
                }
                (None, false) => {
                    let cur_bytes_raw = backend.get(&remote_cands[0].snapshot_object_path).await?;
                    let mut cur_bytes = decode_payload(0, &cur_bytes_raw)?;
                    let (mut cur_hash, mut cur_hlc, _) =
                        extract_entity_hash_and_hlc(&cur_bytes, &default_hlc);
                    for extra in &remote_cands[1..] {
                        let extra_bytes_raw = backend.get(&extra.snapshot_object_path).await?;
                        let extra_bytes = decode_payload(0, &extra_bytes_raw)?;
                        let (extra_hash, extra_hlc, _) =
                            extract_entity_hash_and_hlc(&extra_bytes, &default_hlc);
                        let outcome = merge_entity_three_way(ThreeWayMergeInput {
                            entity_type: &entity_type,
                            entity_id: &entity_id,
                            base_hash: base_opt.map(|b| b.base_content_hash.as_str()),
                            local: EntityVersion {
                                bytes: &cur_bytes,
                                content_hash: &cur_hash,
                                hlc: &cur_hlc,
                                device_id: "remote-a",
                                device_short: hlc_device_short(&cur_hlc, &device_short),
                            },
                            remote: EntityVersion {
                                bytes: &extra_bytes,
                                content_hash: &extra_hash,
                                hlc: &extra_hlc,
                                device_id: "remote-b",
                                device_short: hlc_device_short(&extra_hlc, &device_short),
                            },
                            ts_ms: options.now.as_millisecond(),
                        })?;
                        match outcome {
                            ThreeWayMergeOutcome::Converged | ThreeWayMergeOutcome::TakeLocal => {}
                            ThreeWayMergeOutcome::TakeRemote => {
                                cur_bytes = extra_bytes;
                                cur_hash = extra_hash;
                                cur_hlc = extra_hlc;
                            }
                            ThreeWayMergeOutcome::ResolvedConflict {
                                winner_bytes,
                                conflict_record,
                                ..
                            } => {
                                let saved = write_conflict_archive(vault_root, &conflict_record)?;
                                emit_progress(
                                    progress,
                                    SyncProgressEvent::ConflictDetected {
                                        path: rel_path.clone(),
                                        conflict_file: saved.clone(),
                                    },
                                )
                                .await;
                                changed_paths.insert(saved);
                                summary.conflicts_created =
                                    summary.conflicts_created.saturating_add(1);
                                cur_bytes = winner_bytes;
                                let (h, c, _) =
                                    extract_entity_hash_and_hlc(&cur_bytes, &default_hlc);
                                cur_hash = h;
                                cur_hlc = c;
                            }
                        }
                    }
                    atomic_write_bytes(
                        &local_path_for_vault_rel(vault_root, &rel_path),
                        &cur_bytes,
                        &rel_path,
                    )?;
                    commit_entry_baseline(
                        local_root,
                        &mut sync_state,
                        &rel_path,
                        make_baseline_entry(None, cur_hash, Some(cur_hlc), options.now),
                    )?;
                    changed_paths.insert(rel_path);
                    summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                }
                (Some(local), false) => {
                    let mut cur_bytes = local.bytes.clone();
                    let mut cur_hash = local.content_hash.clone();
                    let mut cur_hlc = local.hlc.clone();
                    let mut need_push = false;
                    let mut updated_local = false;
                    for cand in &remote_cands {
                        let remote_bytes_raw = backend.get(&cand.snapshot_object_path).await?;
                        let remote_bytes = decode_payload(0, &remote_bytes_raw)?;
                        let (remote_hash, remote_hlc, _) =
                            extract_entity_hash_and_hlc(&remote_bytes, &default_hlc);
                        let outcome = merge_entity_three_way(ThreeWayMergeInput {
                            entity_type: &entity_type,
                            entity_id: &entity_id,
                            base_hash: base_opt.map(|b| b.base_content_hash.as_str()),
                            local: EntityVersion {
                                bytes: &cur_bytes,
                                content_hash: &cur_hash,
                                hlc: &cur_hlc,
                                device_id: &options.device_id,
                                device_short: &device_short,
                            },
                            remote: EntityVersion {
                                bytes: &remote_bytes,
                                content_hash: &remote_hash,
                                hlc: &remote_hlc,
                                device_id: hlc_device_short(&remote_hlc, "remote"),
                                device_short: hlc_device_short(&remote_hlc, "remote"),
                            },
                            ts_ms: options.now.as_millisecond(),
                        })?;
                        match outcome {
                            ThreeWayMergeOutcome::Converged => {}
                            ThreeWayMergeOutcome::TakeLocal => need_push = true,
                            ThreeWayMergeOutcome::TakeRemote => {
                                cur_bytes = remote_bytes;
                                cur_hash = remote_hash;
                                cur_hlc = remote_hlc;
                                updated_local = true;
                            }
                            ThreeWayMergeOutcome::ResolvedConflict {
                                winner_is_local,
                                winner_bytes,
                                conflict_record,
                            } => {
                                let saved = write_conflict_archive(vault_root, &conflict_record)?;
                                emit_progress(
                                    progress,
                                    SyncProgressEvent::ConflictDetected {
                                        path: rel_path.clone(),
                                        conflict_file: saved.clone(),
                                    },
                                )
                                .await;
                                changed_paths.insert(saved);
                                summary.conflicts_created =
                                    summary.conflicts_created.saturating_add(1);
                                cur_bytes = winner_bytes;
                                let (h, c, _) =
                                    extract_entity_hash_and_hlc(&cur_bytes, &default_hlc);
                                cur_hash = h;
                                cur_hlc = c;
                                if winner_is_local {
                                    need_push = true;
                                } else {
                                    updated_local = true;
                                }
                            }
                        }
                    }
                    if updated_local {
                        atomic_write_bytes(
                            &local_path_for_vault_rel(vault_root, &rel_path),
                            &cur_bytes,
                            &rel_path,
                        )?;
                        changed_paths.insert(rel_path.clone());
                        summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                    }
                    if need_push {
                        let (_, _, deleted) = extract_entity_hash_and_hlc(&cur_bytes, &default_hlc);
                        manifest_uploads.push(PendingManifestUpload {
                            rel_path,
                            bytes: cur_bytes,
                            content_hash: cur_hash,
                            hlc: cur_hlc,
                            deleted,
                            absorbed_snapshot_hashes: Vec::new(),
                        });
                    } else {
                        commit_entry_baseline(
                            local_root,
                            &mut sync_state,
                            &rel_path,
                            make_baseline_entry(None, cur_hash, Some(cur_hlc), options.now),
                        )?;
                    }
                }
            }
            continue;
        }

        // NativeCas / SingleWriterReadOnly path.
        let remote_opt = remote_objects.get(&rel_path);
        match (local_opt, remote_opt) {
            (None, None) => {}
            (Some(local), None) => {
                // Full-reconcile anti-resurrection gate: entity existed in old baseline but was
                // garbage-collected after this device fell behind `gc_epoch`.
                if full_reconcile && base_opt.is_some() {
                    let _ = fs::remove_file(local_path_for_vault_rel(vault_root, &rel_path));
                    remove_entry_baseline(local_root, &mut sync_state, &rel_path)?;
                    changed_paths.insert(rel_path);
                    continue;
                }
                entity_push_queue.push(PushEntityTask {
                    rel_path: local.rel_path.clone(),
                    entity_type,
                    entity_id,
                    bytes: local.bytes.clone(),
                    content_hash: local.content_hash.clone(),
                    hlc: local.hlc.clone(),
                    expected_etag: None,
                });
            }
            (None, Some(remote_meta)) => {
                let remote_bytes_raw = backend.get(&rel_path).await?;
                let remote_bytes = decode_payload(0, &remote_bytes_raw)?;
                let (remote_hash, remote_hlc, _) =
                    extract_entity_hash_and_hlc(&remote_bytes, &default_hlc);
                atomic_write_bytes(
                    &local_path_for_vault_rel(vault_root, &rel_path),
                    &remote_bytes,
                    &rel_path,
                )?;
                commit_entry_baseline(
                    local_root,
                    &mut sync_state,
                    &rel_path,
                    make_baseline_entry(
                        remote_meta.etag.clone(),
                        remote_hash,
                        Some(remote_hlc),
                        options.now,
                    ),
                )?;
                changed_paths.insert(rel_path);
                summary.pulled_entities = summary.pulled_entities.saturating_add(1);
            }
            (Some(local), Some(remote_meta)) => {
                let unchanged_remote = base_opt
                    .is_some_and(|b| b.base_etag.is_some() && b.base_etag == remote_meta.etag);
                let unchanged_local =
                    base_opt.is_some_and(|b| b.base_content_hash == local.content_hash);
                if unchanged_remote && unchanged_local {
                    continue;
                }
                if unchanged_remote && !unchanged_local {
                    entity_push_queue.push(PushEntityTask {
                        rel_path: local.rel_path.clone(),
                        entity_type,
                        entity_id,
                        bytes: local.bytes.clone(),
                        content_hash: local.content_hash.clone(),
                        hlc: local.hlc.clone(),
                        expected_etag: remote_meta.etag.clone(),
                    });
                    continue;
                }

                let remote_bytes_raw = backend.get(&rel_path).await?;
                let remote_bytes = decode_payload(0, &remote_bytes_raw)?;
                let (remote_hash, remote_hlc, _) =
                    extract_entity_hash_and_hlc(&remote_bytes, &default_hlc);
                let outcome = merge_entity_three_way(ThreeWayMergeInput {
                    entity_type: &entity_type,
                    entity_id: &entity_id,
                    base_hash: base_opt.map(|b| b.base_content_hash.as_str()),
                    local: EntityVersion {
                        bytes: &local.bytes,
                        content_hash: &local.content_hash,
                        hlc: &local.hlc,
                        device_id: &options.device_id,
                        device_short: &device_short,
                    },
                    remote: EntityVersion {
                        bytes: &remote_bytes,
                        content_hash: &remote_hash,
                        hlc: &remote_hlc,
                        device_id: hlc_device_short(&remote_hlc, "remote"),
                        device_short: hlc_device_short(&remote_hlc, "remote"),
                    },
                    ts_ms: options.now.as_millisecond(),
                })?;

                match outcome {
                    ThreeWayMergeOutcome::Converged => {
                        commit_entry_baseline(
                            local_root,
                            &mut sync_state,
                            &rel_path,
                            make_baseline_entry(
                                remote_meta.etag.clone(),
                                local.content_hash.clone(),
                                Some(local.hlc.clone()),
                                options.now,
                            ),
                        )?;
                    }
                    ThreeWayMergeOutcome::TakeLocal => {
                        entity_push_queue.push(PushEntityTask {
                            rel_path: local.rel_path.clone(),
                            entity_type,
                            entity_id,
                            bytes: local.bytes.clone(),
                            content_hash: local.content_hash.clone(),
                            hlc: local.hlc.clone(),
                            expected_etag: remote_meta.etag.clone(),
                        });
                    }
                    ThreeWayMergeOutcome::TakeRemote => {
                        atomic_write_bytes(
                            &local_path_for_vault_rel(vault_root, &rel_path),
                            &remote_bytes,
                            &rel_path,
                        )?;
                        commit_entry_baseline(
                            local_root,
                            &mut sync_state,
                            &rel_path,
                            make_baseline_entry(
                                remote_meta.etag.clone(),
                                remote_hash,
                                Some(remote_hlc),
                                options.now,
                            ),
                        )?;
                        changed_paths.insert(rel_path);
                        summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                    }
                    ThreeWayMergeOutcome::ResolvedConflict {
                        winner_is_local,
                        winner_bytes,
                        conflict_record,
                    } => {
                        let saved = write_conflict_archive(vault_root, &conflict_record)?;
                        emit_progress(
                            progress,
                            SyncProgressEvent::ConflictDetected {
                                path: rel_path.clone(),
                                conflict_file: saved.clone(),
                            },
                        )
                        .await;
                        changed_paths.insert(saved);
                        summary.conflicts_created = summary.conflicts_created.saturating_add(1);
                        if winner_is_local {
                            entity_push_queue.push(PushEntityTask {
                                rel_path: local.rel_path.clone(),
                                entity_type,
                                entity_id,
                                bytes: local.bytes.clone(),
                                content_hash: local.content_hash.clone(),
                                hlc: local.hlc.clone(),
                                expected_etag: remote_meta.etag.clone(),
                            });
                        } else {
                            atomic_write_bytes(
                                &local_path_for_vault_rel(vault_root, &rel_path),
                                &winner_bytes,
                                &rel_path,
                            )?;
                            commit_entry_baseline(
                                local_root,
                                &mut sync_state,
                                &rel_path,
                                make_baseline_entry(
                                    remote_meta.etag.clone(),
                                    remote_hash,
                                    Some(remote_hlc),
                                    options.now,
                                ),
                            )?;
                            changed_paths.insert(rel_path);
                            summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                        }
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // Step 5B: Pull & merge single chats and group chats (strict 4-step order)
    // -------------------------------------------------------------------------
    let mut all_chats: BTreeSet<(bool, String)> = BTreeSet::new();
    for id in &local_single_chats {
        all_chats.insert((false, id.clone()));
    }
    for id in &local_group_chats {
        all_chats.insert((true, id.clone()));
    }
    let remote_keys_iter: Vec<String> = if use_manifest_log {
        manifest_heads.keys().cloned().collect()
    } else {
        remote_objects.keys().cloned().collect()
    };
    for k in remote_keys_iter {
        if let Some(pair) = parse_chat_rel(&k) {
            all_chats.insert(pair);
        }
    }

    let view_state = storage.load_view_state()?;
    for (is_group, chat_id) in all_chats {
        check_cancelled(&cancel)?;
        let (meta_rel, msgs_rel) = chat_paths(is_group, &chat_id);
        let local_meta_path = local_path_for_vault_rel(vault_root, &meta_rel);
        let local_msgs_path = local_path_for_vault_rel(vault_root, &msgs_rel);
        let local_meta_bytes = fs::read(&local_meta_path).ok();
        let local_msgs_bytes = fs::read(&local_msgs_path).ok();
        let local_vs = view_state.chat(&chat_id);
        let local_leaf = local_vs.and_then(|v| v.active_leaf_msg_id.as_deref());
        let local_swipes = local_vs.map(|v| &v.active_swipes);

        // Collect all divergent remote heads for manifest-log mode so no concurrent edit is dropped.
        let (remote_meta_cands, remote_msgs_cands, remote_meta_etag, remote_msgs_etag) =
            if use_manifest_log {
                let mut r_metas = Vec::new();
                if let Some(cands) = manifest_heads.get(&meta_rel) {
                    for c in cands {
                        let raw = backend.get(&c.snapshot_object_path).await?;
                        r_metas.push(decode_payload(0, &raw)?);
                    }
                }
                let mut r_msgs_list = Vec::new();
                if let Some(cands) = manifest_heads.get(&msgs_rel) {
                    for c in cands {
                        let raw = backend.get(&c.snapshot_object_path).await?;
                        r_msgs_list.push(decode_payload(0, &raw)?);
                    }
                }
                (r_metas, r_msgs_list, None, None)
            } else {
                let r_meta_head = remote_objects.get(&meta_rel);
                let r_msgs_head = remote_objects.get(&msgs_rel);
                let base_meta = prev_baselines.get(&meta_rel);
                let base_msgs = prev_baselines.get(&msgs_rel);

                let local_meta_hash = local_meta_bytes
                    .as_deref()
                    .map(|b| extract_chat_meta_business_hash(is_group, b));
                let local_msgs_hash = local_msgs_bytes.as_deref().map(sha256_prefixed);
                let meta_same = base_meta.is_some_and(|b| {
                    b.base_etag.is_some()
                        && b.base_etag == r_meta_head.and_then(|h| h.etag.clone())
                        && local_meta_hash.as_deref() == Some(b.base_content_hash.as_str())
                });
                let msgs_same = base_msgs.is_some_and(|b| {
                    b.base_etag.is_some()
                        && b.base_etag == r_msgs_head.and_then(|h| h.etag.clone())
                        && local_msgs_hash.as_deref() == Some(b.base_content_hash.as_str())
                });
                if meta_same && msgs_same && r_meta_head.is_some() && r_msgs_head.is_some() {
                    continue;
                }

                let mut r_metas = Vec::new();
                if r_meta_head.is_some() {
                    let raw = backend.get(&meta_rel).await?;
                    r_metas.push(decode_payload(0, &raw)?);
                }
                let mut r_msgs_list = Vec::new();
                if r_msgs_head.is_some() {
                    let raw = backend.get(&msgs_rel).await?;
                    r_msgs_list.push(decode_payload(0, &raw)?);
                }
                (
                    r_metas,
                    r_msgs_list,
                    r_meta_head.and_then(|h| h.etag.clone()),
                    r_msgs_head.and_then(|h| h.etag.clone()),
                )
            };

        let remote_meta_bytes = remote_meta_cands.first().map(Vec::as_slice);
        let remote_msgs_bytes = remote_msgs_cands.first().map(Vec::as_slice);

        // Handle anti-resurrection when gc_epoch fell behind and chat vanished from remote.
        if full_reconcile
            && remote_meta_cands.is_empty()
            && remote_msgs_cands.is_empty()
            && prev_baselines.contains_key(&meta_rel)
        {
            if let Some(dir) = local_meta_path.parent() {
                if dir != vault_root && dir.exists() {
                    fs::remove_dir_all(dir).map_err(|err| {
                        DuskError::new(
                            DuskErrorCode::IoFailure,
                            "error.sync.gc_local_remove_failed",
                            format!("failed to remove GC'd local chat dir '{chat_id}': {err}"),
                            false,
                        )
                    })?;
                }
            }
            remove_entry_baseline(local_root, &mut sync_state, &meta_rel)?;
            remove_entry_baseline(local_root, &mut sync_state, &msgs_rel)?;
            changed_paths.insert(meta_rel);
            changed_paths.insert(msgs_rel);
            continue;
        }

        let base_meta_hash = prev_baselines
            .get(&meta_rel)
            .map(|b| b.base_content_hash.as_str());

        let (
            merged_meta_bytes,
            merged_meta_hash,
            merged_meta_hlc,
            merged_msgs_bytes,
            merged_msgs_hash,
            merged_msgs_hlc,
            conflict_records,
        ) = if let Some(lm_raw) = local_meta_bytes.as_deref() {
            if remote_meta_cands.is_empty() && remote_msgs_cands.is_empty() {
                let l_msgs = local_msgs_bytes.as_deref().unwrap_or(b"").to_vec();
                let mh = extract_chat_meta_business_hash(is_group, lm_raw);
                let (_, mhlc, _) = extract_entity_hash_and_hlc(lm_raw, &default_hlc);
                let ms_hash = sha256_prefixed(&l_msgs);
                (
                    lm_raw.to_vec(),
                    mh,
                    mhlc,
                    l_msgs,
                    ms_hash,
                    default_hlc.clone(),
                    Vec::new(),
                )
            } else {
                // Fold all divergent remote meta & message candidates through the 4-step merger.
                let mut cur_meta_bytes = lm_raw.to_vec();
                let mut cur_msgs_bytes = local_msgs_bytes.as_deref().unwrap_or(b"").to_vec();
                let mut cur_meta_hash = extract_chat_meta_business_hash(is_group, &cur_meta_bytes);
                let (_, mut cur_meta_hlc, _) =
                    extract_entity_hash_and_hlc(&cur_meta_bytes, &default_hlc);
                let mut cur_msgs_hash = sha256_prefixed(&cur_msgs_bytes);
                let mut cur_msgs_hlc = default_hlc.clone();
                let mut all_conflicts = Vec::new();

                let rounds = remote_meta_cands.len().max(remote_msgs_cands.len());
                for i in 0..rounds {
                    let rm_slice = remote_meta_cands
                        .get(i)
                        .map(Vec::as_slice)
                        .unwrap_or(&cur_meta_bytes);
                    let r_msgs_slice = remote_msgs_cands.get(i).map(Vec::as_slice).unwrap_or(b"");
                    let (mb, mh, mhlc, msgs_b, msgs_h, msgs_hlc, conflicts) =
                        merge_chat_pair_bytes(
                            is_group,
                            &chat_id,
                            base_meta_hash,
                            &cur_meta_bytes,
                            rm_slice,
                            &cur_msgs_bytes,
                            r_msgs_slice,
                            &options.device_id,
                            &device_short,
                            &default_hlc,
                            local_leaf,
                            local_swipes,
                            options.now.as_millisecond(),
                        )?;
                    cur_meta_bytes = mb;
                    cur_meta_hash = mh;
                    cur_meta_hlc = mhlc;
                    cur_msgs_bytes = msgs_b;
                    cur_msgs_hash = msgs_h;
                    cur_msgs_hlc = msgs_hlc;
                    all_conflicts.extend(conflicts);
                }
                (
                    cur_meta_bytes,
                    cur_meta_hash,
                    cur_meta_hlc,
                    cur_msgs_bytes,
                    cur_msgs_hash,
                    cur_msgs_hlc,
                    all_conflicts,
                )
            }
        } else if let Some(first_rm) = remote_meta_cands.first() {
            let mut cur_meta_bytes = first_rm.clone();
            let mut cur_msgs_bytes = remote_msgs_cands.first().cloned().unwrap_or_default();
            let mut cur_meta_hash = extract_chat_meta_business_hash(is_group, &cur_meta_bytes);
            let (_, mut cur_meta_hlc, _) =
                extract_entity_hash_and_hlc(&cur_meta_bytes, &default_hlc);
            let mut cur_msgs_hash = sha256_prefixed(&cur_msgs_bytes);
            let mut cur_msgs_hlc = default_hlc.clone();
            let mut all_conflicts = Vec::new();

            let rounds = remote_meta_cands.len().max(remote_msgs_cands.len());
            for i in 1..rounds {
                let rm_slice = remote_meta_cands
                    .get(i)
                    .map(Vec::as_slice)
                    .unwrap_or(&cur_meta_bytes);
                let r_msgs_slice = remote_msgs_cands.get(i).map(Vec::as_slice).unwrap_or(b"");
                let (mb, mh, mhlc, msgs_b, msgs_h, msgs_hlc, conflicts) = merge_chat_pair_bytes(
                    is_group,
                    &chat_id,
                    base_meta_hash,
                    &cur_meta_bytes,
                    rm_slice,
                    &cur_msgs_bytes,
                    r_msgs_slice,
                    &options.device_id,
                    &device_short,
                    &default_hlc,
                    local_leaf,
                    local_swipes,
                    options.now.as_millisecond(),
                )?;
                cur_meta_bytes = mb;
                cur_meta_hash = mh;
                cur_meta_hlc = mhlc;
                cur_msgs_bytes = msgs_b;
                cur_msgs_hash = msgs_h;
                cur_msgs_hlc = msgs_hlc;
                all_conflicts.extend(conflicts);
            }
            (
                cur_meta_bytes,
                cur_meta_hash,
                cur_meta_hlc,
                cur_msgs_bytes,
                cur_msgs_hash,
                cur_msgs_hlc,
                all_conflicts,
            )
        } else {
            continue;
        };

        for rec in conflict_records {
            let saved = write_conflict_archive(vault_root, &rec)?;
            emit_progress(
                progress,
                SyncProgressEvent::ConflictDetected {
                    path: meta_rel.clone(),
                    conflict_file: saved.clone(),
                },
            )
            .await;
            changed_paths.insert(saved);
            summary.conflicts_created = summary.conflicts_created.saturating_add(1);
        }

        let local_changed = local_meta_bytes.as_deref() != Some(merged_meta_bytes.as_slice())
            || local_msgs_bytes.as_deref() != Some(merged_msgs_bytes.as_slice());
        if local_changed {
            atomic_write_bytes(&local_meta_path, &merged_meta_bytes, &meta_rel)?;
            atomic_write_bytes(&local_msgs_path, &merged_msgs_bytes, &msgs_rel)?;
            changed_paths.insert(meta_rel.clone());
            changed_paths.insert(msgs_rel.clone());
            summary.merged_chats = summary.merged_chats.saturating_add(1);
        }

        let remote_meta_same = remote_meta_cands.len() == 1
            && remote_meta_bytes.is_some_and(|rm| rm == merged_meta_bytes.as_slice());
        let remote_msgs_same = remote_msgs_cands.len() == 1
            && remote_msgs_bytes.is_some_and(|rm| rm == merged_msgs_bytes.as_slice());
        // Compare message bytes / semantic hash to avoid needless pushes when remote already matches.
        let need_push_meta = !remote_meta_same;
        let need_push_msgs =
            !(remote_msgs_same || remote_msgs_bytes.is_none() && merged_msgs_bytes.is_empty());

        if need_push_meta || need_push_msgs {
            if use_manifest_log {
                if need_push_meta {
                    let (_, _, deleted) =
                        extract_entity_hash_and_hlc(&merged_meta_bytes, &default_hlc);
                    manifest_uploads.push(PendingManifestUpload {
                        rel_path: meta_rel.clone(),
                        bytes: merged_meta_bytes,
                        content_hash: merged_meta_hash,
                        hlc: merged_meta_hlc,
                        deleted,
                        absorbed_snapshot_hashes: Vec::new(),
                    });
                }
                if need_push_msgs {
                    manifest_uploads.push(PendingManifestUpload {
                        rel_path: msgs_rel.clone(),
                        bytes: merged_msgs_bytes,
                        content_hash: merged_msgs_hash,
                        hlc: merged_msgs_hlc,
                        deleted: false,
                        absorbed_snapshot_hashes: Vec::new(),
                    });
                }
            } else {
                chat_push_queue.push(PushChatTask {
                    is_group,
                    chat_id,
                    meta_rel,
                    msgs_rel,
                    meta_bytes: merged_meta_bytes,
                    meta_hash: merged_meta_hash,
                    meta_hlc: merged_meta_hlc,
                    meta_expected_etag: remote_meta_etag,
                    msgs_bytes: merged_msgs_bytes,
                    msgs_hash: merged_msgs_hash,
                    msgs_hlc: merged_msgs_hlc,
                    msgs_expected_etag: remote_msgs_etag,
                });
            }
        } else {
            commit_entry_baseline(
                local_root,
                &mut sync_state,
                &meta_rel,
                make_baseline_entry(
                    remote_meta_etag,
                    merged_meta_hash,
                    Some(merged_meta_hlc),
                    options.now,
                ),
            )?;
            commit_entry_baseline(
                local_root,
                &mut sync_state,
                &msgs_rel,
                make_baseline_entry(
                    remote_msgs_etag,
                    merged_msgs_hash,
                    Some(merged_msgs_hlc),
                    options.now,
                ),
            )?;
        }
    }

    // -------------------------------------------------------------------------
    // Step 5C: Pull & line-level merge memory bank `episodes.jsonl`
    // -------------------------------------------------------------------------
    let mut all_memory_banks: BTreeSet<String> = local_memory_banks;
    let remote_ep_keys: Vec<String> = if use_manifest_log {
        manifest_heads.keys().cloned().collect()
    } else {
        remote_objects.keys().cloned().collect()
    };
    for k in remote_ep_keys {
        if let Some(bank_id) = parse_memory_episodes_rel(&k) {
            all_memory_banks.insert(bank_id);
        }
    }

    for bank_id in all_memory_banks {
        check_cancelled(&cancel)?;
        let ep_rel = format!("vault/{DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}");
        let local_ep_path = local_path_for_vault_rel(vault_root, &ep_rel);
        let local_ep_bytes = fs::read(&local_ep_path).ok();
        let base_ep = prev_baselines.get(&ep_rel);
        let local_ep_hash = local_ep_bytes.as_deref().map(sha256_prefixed);
        let unchanged_local =
            base_ep.is_some_and(|b| local_ep_hash.as_deref() == Some(b.base_content_hash.as_str()));

        if use_manifest_log {
            let head_entries = manifest_heads.get(&ep_rel).cloned().unwrap_or_default();
            if full_reconcile && head_entries.is_empty() && base_ep.is_some() {
                let _ = fs::remove_file(&local_ep_path);
                if let Some(parent) = local_ep_path.parent() {
                    let _ = fs::remove_dir(parent);
                }
                remove_entry_baseline(local_root, &mut sync_state, &ep_rel)?;
                changed_paths.insert(ep_rel);
                continue;
            }
            if local_ep_bytes.is_none() && head_entries.is_empty() {
                continue;
            }

            let mut already_absorbed: BTreeSet<String> = BTreeSet::new();
            if let Some(b) = base_ep {
                already_absorbed.insert(b.base_content_hash.clone());
                for h in &b.absorbed_snapshot_hashes {
                    already_absorbed.insert(h.clone());
                }
            }

            let mut current_remote_hashes: BTreeSet<String> = BTreeSet::new();
            let mut unseen_remote_cands: Vec<Vec<u8>> = Vec::new();
            for entry in &head_entries {
                current_remote_hashes.insert(entry.content_hash.clone());
                if already_absorbed.contains(&entry.content_hash) {
                    continue;
                }
                let raw = backend.get(&entry.snapshot_object_path).await?;
                let decoded = decode_payload(0, &raw)?;
                let decoded_hash = sha256_prefixed(&decoded);
                current_remote_hashes.insert(decoded_hash.clone());
                if already_absorbed.contains(&decoded_hash) {
                    continue;
                }
                unseen_remote_cands.push(decoded);
            }

            // All remote manifest heads are already absorbed AND local is unchanged -> idempotent no-op.
            if unchanged_local && unseen_remote_cands.is_empty() {
                continue;
            }

            let mut merged_hlc = default_hlc.clone();
            let mut all_conflicts = Vec::new();
            let cur_bytes = if unseen_remote_cands.is_empty() {
                // Local-only change: canonicalize local alone (never re-merge absorbed stale heads).
                let raw_local = local_ep_bytes.as_deref().unwrap_or(b"");
                let merged = merge_memory_episodes_jsonl(
                    &bank_id,
                    MessagesSide {
                        raw_jsonl: raw_local,
                        device_id: &options.device_id,
                        device_short: &device_short,
                    },
                    MessagesSide {
                        raw_jsonl: b"",
                        device_id: "remote",
                        device_short: "remote00",
                    },
                    options.now.as_millisecond(),
                )?;
                if let Some(last) = merged.episodes.last() {
                    merged_hlc = last.hlc.clone();
                }
                all_conflicts.extend(merged.conflict_records);
                merged.jsonl_bytes
            } else if unchanged_local || local_ep_bytes.is_none() {
                // Remote-only change(s): fold unseen remote heads without re-merging stale local.
                let mut folded = unseen_remote_cands[0].clone();
                let init = merge_memory_episodes_jsonl(
                    &bank_id,
                    MessagesSide {
                        raw_jsonl: &folded,
                        device_id: "remote",
                        device_short: "remote00",
                    },
                    MessagesSide {
                        raw_jsonl: b"",
                        device_id: "remote",
                        device_short: "remote00",
                    },
                    options.now.as_millisecond(),
                )?;
                if let Some(last) = init.episodes.last() {
                    merged_hlc = last.hlc.clone();
                }
                folded = init.jsonl_bytes;
                all_conflicts.extend(init.conflict_records);
                for extra in &unseen_remote_cands[1..] {
                    let merged = merge_memory_episodes_jsonl(
                        &bank_id,
                        MessagesSide {
                            raw_jsonl: &folded,
                            device_id: "remote-a",
                            device_short: "remote0a",
                        },
                        MessagesSide {
                            raw_jsonl: extra,
                            device_id: "remote-b",
                            device_short: "remote0b",
                        },
                        options.now.as_millisecond(),
                    )?;
                    if let Some(last) = merged.episodes.last() {
                        merged_hlc = last.hlc.clone();
                    }
                    folded = merged.jsonl_bytes;
                    all_conflicts.extend(merged.conflict_records);
                }
                folded
            } else {
                // True concurrent divergence: merge local with unseen remote head(s).
                let mut folded = local_ep_bytes.clone().unwrap_or_default();
                for extra in &unseen_remote_cands {
                    let merged = merge_memory_episodes_jsonl(
                        &bank_id,
                        MessagesSide {
                            raw_jsonl: &folded,
                            device_id: &options.device_id,
                            device_short: &device_short,
                        },
                        MessagesSide {
                            raw_jsonl: extra,
                            device_id: "remote",
                            device_short: "remote00",
                        },
                        options.now.as_millisecond(),
                    )?;
                    if let Some(last) = merged.episodes.last() {
                        merged_hlc = last.hlc.clone();
                    }
                    folded = merged.jsonl_bytes;
                    all_conflicts.extend(merged.conflict_records);
                }
                folded
            };

            for rec in all_conflicts {
                let saved = write_conflict_archive(vault_root, &rec)?;
                emit_progress(
                    progress,
                    SyncProgressEvent::ConflictDetected {
                        path: ep_rel.clone(),
                        conflict_file: saved.clone(),
                    },
                )
                .await;
                changed_paths.insert(saved);
                summary.conflicts_created = summary.conflicts_created.saturating_add(1);
            }

            let merged_hash = sha256_prefixed(&cur_bytes);
            let local_changed = local_ep_bytes.as_deref() != Some(cur_bytes.as_slice());
            if local_changed && !(local_ep_bytes.is_none() && cur_bytes.is_empty()) {
                atomic_write_bytes(&local_ep_path, &cur_bytes, &ep_rel)?;
                changed_paths.insert(ep_rel.clone());
                if !unseen_remote_cands.is_empty() {
                    summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                }
            }

            let mut next_absorbed: BTreeSet<String> = current_remote_hashes;
            next_absorbed.insert(merged_hash.clone());
            let absorbed_vec: Vec<String> = next_absorbed.into_iter().collect();

            let already_present_remotely =
                head_entries.iter().any(|h| h.content_hash == merged_hash);
            let need_push =
                !(already_present_remotely || (head_entries.is_empty() && cur_bytes.is_empty()));

            if need_push {
                manifest_uploads.push(PendingManifestUpload {
                    rel_path: ep_rel,
                    bytes: cur_bytes,
                    content_hash: merged_hash,
                    hlc: merged_hlc,
                    deleted: false,
                    absorbed_snapshot_hashes: absorbed_vec,
                });
            } else {
                commit_entry_baseline(
                    local_root,
                    &mut sync_state,
                    &ep_rel,
                    make_baseline_entry_with_absorbed(
                        None,
                        merged_hash,
                        Some(merged_hlc),
                        options.now,
                        absorbed_vec,
                    ),
                )?;
            }
            continue;
        }

        // NativeCas / SingleWriterReadOnly path with full three-way fast-forward.
        let r_head = remote_objects.get(&ep_rel);
        let remote_ep_etag = r_head.and_then(|h| h.etag.clone());
        let unchanged_remote =
            base_ep.is_some_and(|b| b.base_etag.is_some() && b.base_etag == remote_ep_etag);

        if unchanged_remote && unchanged_local && r_head.is_some() {
            continue;
        }

        if full_reconcile && r_head.is_none() && base_ep.is_some() {
            let _ = fs::remove_file(&local_ep_path);
            if let Some(parent) = local_ep_path.parent() {
                let _ = fs::remove_dir(parent);
            }
            remove_entry_baseline(local_root, &mut sync_state, &ep_rel)?;
            changed_paths.insert(ep_rel);
            continue;
        }

        if local_ep_bytes.is_none() && r_head.is_none() {
            continue;
        }

        // Fast-forward Case 1: Only local changed (remote ETag matches baseline) -> push directly.
        if unchanged_remote && !unchanged_local && r_head.is_some() {
            let raw_local = local_ep_bytes.as_deref().unwrap_or(b"");
            let merged = merge_memory_episodes_jsonl(
                &bank_id,
                MessagesSide {
                    raw_jsonl: raw_local,
                    device_id: &options.device_id,
                    device_short: &device_short,
                },
                MessagesSide {
                    raw_jsonl: b"",
                    device_id: "remote",
                    device_short: "remote00",
                },
                options.now.as_millisecond(),
            )?;
            for rec in merged.conflict_records {
                let saved = write_conflict_archive(vault_root, &rec)?;
                emit_progress(
                    progress,
                    SyncProgressEvent::ConflictDetected {
                        path: ep_rel.clone(),
                        conflict_file: saved.clone(),
                    },
                )
                .await;
                changed_paths.insert(saved);
                summary.conflicts_created = summary.conflicts_created.saturating_add(1);
            }
            let merged_hlc = merged
                .episodes
                .last()
                .map(|e| e.hlc.clone())
                .unwrap_or_else(|| default_hlc.clone());
            let merged_hash = sha256_prefixed(&merged.jsonl_bytes);
            if local_ep_bytes.as_deref() != Some(merged.jsonl_bytes.as_slice()) {
                atomic_write_bytes(&local_ep_path, &merged.jsonl_bytes, &ep_rel)?;
                changed_paths.insert(ep_rel.clone());
            }
            episodes_push_queue.push(PushEpisodesTask {
                bank_id,
                rel_path: ep_rel,
                bytes: merged.jsonl_bytes,
                content_hash: merged_hash,
                hlc: merged_hlc,
                expected_etag: remote_ep_etag,
            });
            continue;
        }

        // Fast-forward Case 2: Only remote changed (or local absent) -> accept remote directly.
        if let Some(_remote_meta) = r_head {
            if unchanged_local || local_ep_bytes.is_none() {
                let raw = backend.get(&ep_rel).await?;
                let remote_bytes = decode_payload(0, &raw)?;
                let merged = merge_memory_episodes_jsonl(
                    &bank_id,
                    MessagesSide {
                        raw_jsonl: &remote_bytes,
                        device_id: "remote",
                        device_short: "remote00",
                    },
                    MessagesSide {
                        raw_jsonl: b"",
                        device_id: "remote",
                        device_short: "remote00",
                    },
                    options.now.as_millisecond(),
                )?;
                for rec in merged.conflict_records {
                    let saved = write_conflict_archive(vault_root, &rec)?;
                    emit_progress(
                        progress,
                        SyncProgressEvent::ConflictDetected {
                            path: ep_rel.clone(),
                            conflict_file: saved.clone(),
                        },
                    )
                    .await;
                    changed_paths.insert(saved);
                    summary.conflicts_created = summary.conflicts_created.saturating_add(1);
                }
                let merged_hlc = merged
                    .episodes
                    .last()
                    .map(|e| e.hlc.clone())
                    .unwrap_or_else(|| default_hlc.clone());
                let merged_hash = sha256_prefixed(&merged.jsonl_bytes);
                if local_ep_bytes.as_deref() != Some(merged.jsonl_bytes.as_slice()) {
                    atomic_write_bytes(&local_ep_path, &merged.jsonl_bytes, &ep_rel)?;
                    changed_paths.insert(ep_rel.clone());
                    summary.pulled_entities = summary.pulled_entities.saturating_add(1);
                }
                if remote_bytes.as_slice() == merged.jsonl_bytes.as_slice() {
                    commit_entry_baseline(
                        local_root,
                        &mut sync_state,
                        &ep_rel,
                        make_baseline_entry(
                            remote_ep_etag,
                            merged_hash,
                            Some(merged_hlc),
                            options.now,
                        ),
                    )?;
                } else {
                    episodes_push_queue.push(PushEpisodesTask {
                        bank_id,
                        rel_path: ep_rel,
                        bytes: merged.jsonl_bytes,
                        content_hash: merged_hash,
                        hlc: merged_hlc,
                        expected_etag: remote_ep_etag,
                    });
                }
                continue;
            }
        }

        // Case 3: Local-only initial upload (remote absent) OR true concurrent divergence.
        let remote_bytes_opt = if r_head.is_some() {
            let raw = backend.get(&ep_rel).await?;
            Some(decode_payload(0, &raw)?)
        } else {
            None
        };
        let raw_local = local_ep_bytes.as_deref().unwrap_or(b"");
        let raw_remote = remote_bytes_opt.as_deref().unwrap_or(b"");

        let merged = merge_memory_episodes_jsonl(
            &bank_id,
            MessagesSide {
                raw_jsonl: raw_local,
                device_id: &options.device_id,
                device_short: &device_short,
            },
            MessagesSide {
                raw_jsonl: raw_remote,
                device_id: "remote",
                device_short: "remote00",
            },
            options.now.as_millisecond(),
        )?;

        for rec in merged.conflict_records {
            let saved = write_conflict_archive(vault_root, &rec)?;
            emit_progress(
                progress,
                SyncProgressEvent::ConflictDetected {
                    path: ep_rel.clone(),
                    conflict_file: saved.clone(),
                },
            )
            .await;
            changed_paths.insert(saved);
            summary.conflicts_created = summary.conflicts_created.saturating_add(1);
        }

        let merged_hlc = merged
            .episodes
            .last()
            .map(|e| e.hlc.clone())
            .unwrap_or_else(|| default_hlc.clone());
        let merged_hash = sha256_prefixed(&merged.jsonl_bytes);
        let local_changed = local_ep_bytes.as_deref() != Some(merged.jsonl_bytes.as_slice());
        if local_changed && !(local_ep_bytes.is_none() && merged.jsonl_bytes.is_empty()) {
            atomic_write_bytes(&local_ep_path, &merged.jsonl_bytes, &ep_rel)?;
            changed_paths.insert(ep_rel.clone());
            if remote_bytes_opt.is_some() {
                summary.pulled_entities = summary.pulled_entities.saturating_add(1);
            }
        }

        let remote_same = remote_bytes_opt
            .as_deref()
            .is_some_and(|r| r == merged.jsonl_bytes.as_slice());
        let need_push =
            !(remote_same || (remote_bytes_opt.is_none() && merged.jsonl_bytes.is_empty()));

        if need_push {
            episodes_push_queue.push(PushEpisodesTask {
                bank_id,
                rel_path: ep_rel,
                bytes: merged.jsonl_bytes,
                content_hash: merged_hash,
                hlc: merged_hlc,
                expected_etag: remote_ep_etag,
            });
        } else {
            commit_entry_baseline(
                local_root,
                &mut sync_state,
                &ep_rel,
                make_baseline_entry(remote_ep_etag, merged_hash, Some(merged_hlc), options.now),
            )?;
        }
    }

    // -------------------------------------------------------------------------
    // Step 6: Conditional push of new immutable `blobs/` (zero re-upload dedup)
    // -------------------------------------------------------------------------
    if !read_only {
        let blobs_to_push: Vec<String> = local_blobs.difference(&remote_blobs).cloned().collect();
        summary.skipped_blobs = local_blobs.intersection(&remote_blobs).count() as u32;
        for (idx, rel_path) in blobs_to_push.iter().enumerate() {
            check_cancelled(&cancel)?;
            emit_progress(
                progress,
                SyncProgressEvent::Pushing {
                    done: idx + 1,
                    total: blobs_to_push.len(),
                    path: rel_path.clone(),
                },
            )
            .await;
            let bytes =
                fs::read(local_path_for_vault_rel(vault_root, rel_path)).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::IoFailure,
                        "error.sync.local_read_failed",
                        format!("failed to read local blob '{rel_path}': {err}"),
                        false,
                    )
                })?;
            let cond = if options.concurrency_mode == SyncConcurrencyMode::NativeCas {
                PutCondition::IfNoneMatchAny
            } else {
                PutCondition::Unconditional
            };
            match backend.put(rel_path, bytes, cond).await {
                Ok(_) => {
                    summary.pushed_blobs = summary.pushed_blobs.saturating_add(1);
                }
                Err(err) if err.code == DuskErrorCode::SyncConflict => {
                    // Immutable content-addressed blob already uploaded concurrently.
                    summary.skipped_blobs = summary.skipped_blobs.saturating_add(1);
                }
                Err(err) => return Err(err),
            }
        }
    }

    // -------------------------------------------------------------------------
    // Step 7: Conditional push of entities & chats
    // -------------------------------------------------------------------------
    if !read_only {
        if use_manifest_log {
            if !manifest_uploads.is_empty() {
                let mut entries = Vec::with_capacity(manifest_uploads.len());
                for item in &manifest_uploads {
                    check_cancelled(&cancel)?;
                    let snap_path = snapshot_object_path(&item.content_hash)?;
                    if backend.head(&snap_path).await?.is_none() {
                        backend
                            .put(&snap_path, item.bytes.clone(), PutCondition::Unconditional)
                            .await?;
                    }
                    entries.push(DeviceManifestEntry {
                        rel_path: item.rel_path.clone(),
                        snapshot_object_path: snap_path,
                        content_hash: item.content_hash.clone(),
                        hlc: item.hlc.clone(),
                        deleted: item.deleted,
                    });
                }

                let seq = sync_state.next_device_seq();
                let manifest = DeviceDeltaManifest {
                    schema_version: MANIFEST_SCHEMA_VERSION,
                    device_id: options.device_id.clone(),
                    seq,
                    hlc: default_hlc.clone(),
                    entries,
                };
                let manifest_path = manifest_object_path(&options.device_id, seq, &default_hlc)?;
                let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::InternalError,
                        "error.sync.serialize_failed",
                        format!("failed to serialize delta manifest: {err}"),
                        false,
                    )
                })?;
                backend
                    .put(&manifest_path, manifest_bytes, PutCondition::Unconditional)
                    .await?;
                observed_device_seqs.insert(options.device_id.clone(), seq);

                for item in &manifest_uploads {
                    commit_entry_baseline(
                        local_root,
                        &mut sync_state,
                        &item.rel_path,
                        make_baseline_entry_with_absorbed(
                            None,
                            item.content_hash.clone(),
                            Some(item.hlc.clone()),
                            options.now,
                            item.absorbed_snapshot_hashes.clone(),
                        ),
                    )?;
                    summary.pushed_entities = summary.pushed_entities.saturating_add(1);
                }
            }
        } else {
            let max_retries = options.max_cas_retries;
            let total_push_items =
                entity_push_queue.len() + chat_push_queue.len() + episodes_push_queue.len();
            let entity_push_count = entity_push_queue.len();
            let chat_push_count = chat_push_queue.len();

            for (idx, mut task) in entity_push_queue.into_iter().enumerate() {
                check_cancelled(&cancel)?;
                emit_progress(
                    progress,
                    SyncProgressEvent::Pushing {
                        done: idx + 1,
                        total: total_push_items,
                        path: task.rel_path.clone(),
                    },
                )
                .await;

                for attempt in 0..=max_retries {
                    let cond = match &task.expected_etag {
                        Some(etag) => PutCondition::IfMatch(etag.clone()),
                        None => PutCondition::IfNoneMatchAny,
                    };
                    match backend.put(&task.rel_path, task.bytes.clone(), cond).await {
                        Ok(meta) => {
                            commit_entry_baseline(
                                local_root,
                                &mut sync_state,
                                &task.rel_path,
                                make_baseline_entry(
                                    meta.etag,
                                    task.content_hash.clone(),
                                    Some(task.hlc.clone()),
                                    options.now,
                                ),
                            )?;
                            summary.pushed_entities = summary.pushed_entities.saturating_add(1);
                            break;
                        }
                        Err(err)
                            if err.code == DuskErrorCode::SyncConflict && attempt < max_retries =>
                        {
                            summary.cas_retries = summary.cas_retries.saturating_add(1);
                            tokio::time::sleep(Duration::from_millis(20 * (1u64 << attempt))).await;
                            // Pull fresh remote object, re-run three-way merge, update ETag, retry.
                            let remote_head = backend.head(&task.rel_path).await?;
                            let remote_bytes_raw = backend.get(&task.rel_path).await?;
                            let remote_bytes = decode_payload(0, &remote_bytes_raw)?;
                            let (remote_hash, remote_hlc, _) =
                                extract_entity_hash_and_hlc(&remote_bytes, &default_hlc);
                            let base_hash = sync_state
                                .entries
                                .get(&task.rel_path)
                                .map(|b| b.base_content_hash.as_str());
                            let outcome = merge_entity_three_way(ThreeWayMergeInput {
                                entity_type: &task.entity_type,
                                entity_id: &task.entity_id,
                                base_hash,
                                local: EntityVersion {
                                    bytes: &task.bytes,
                                    content_hash: &task.content_hash,
                                    hlc: &task.hlc,
                                    device_id: &options.device_id,
                                    device_short: &device_short,
                                },
                                remote: EntityVersion {
                                    bytes: &remote_bytes,
                                    content_hash: &remote_hash,
                                    hlc: &remote_hlc,
                                    device_id: hlc_device_short(&remote_hlc, "remote"),
                                    device_short: hlc_device_short(&remote_hlc, "remote"),
                                },
                                ts_ms: options.now.as_millisecond(),
                            })?;
                            match outcome {
                                ThreeWayMergeOutcome::Converged => {
                                    commit_entry_baseline(
                                        local_root,
                                        &mut sync_state,
                                        &task.rel_path,
                                        make_baseline_entry(
                                            remote_head.and_then(|h| h.etag),
                                            task.content_hash.clone(),
                                            Some(task.hlc.clone()),
                                            options.now,
                                        ),
                                    )?;
                                    break;
                                }
                                ThreeWayMergeOutcome::TakeRemote => {
                                    atomic_write_bytes(
                                        &local_path_for_vault_rel(vault_root, &task.rel_path),
                                        &remote_bytes,
                                        &task.rel_path,
                                    )?;
                                    commit_entry_baseline(
                                        local_root,
                                        &mut sync_state,
                                        &task.rel_path,
                                        make_baseline_entry(
                                            remote_head.and_then(|h| h.etag),
                                            remote_hash,
                                            Some(remote_hlc),
                                            options.now,
                                        ),
                                    )?;
                                    changed_paths.insert(task.rel_path.clone());
                                    break;
                                }
                                ThreeWayMergeOutcome::TakeLocal => {
                                    task.expected_etag = remote_head.and_then(|h| h.etag);
                                }
                                ThreeWayMergeOutcome::ResolvedConflict {
                                    winner_is_local,
                                    winner_bytes,
                                    conflict_record,
                                } => {
                                    let saved =
                                        write_conflict_archive(vault_root, &conflict_record)?;
                                    emit_progress(
                                        progress,
                                        SyncProgressEvent::ConflictDetected {
                                            path: task.rel_path.clone(),
                                            conflict_file: saved.clone(),
                                        },
                                    )
                                    .await;
                                    changed_paths.insert(saved);
                                    summary.conflicts_created =
                                        summary.conflicts_created.saturating_add(1);
                                    if winner_is_local {
                                        task.expected_etag = remote_head.and_then(|h| h.etag);
                                    } else {
                                        atomic_write_bytes(
                                            &local_path_for_vault_rel(vault_root, &task.rel_path),
                                            &winner_bytes,
                                            &task.rel_path,
                                        )?;
                                        commit_entry_baseline(
                                            local_root,
                                            &mut sync_state,
                                            &task.rel_path,
                                            make_baseline_entry(
                                                remote_head.and_then(|h| h.etag),
                                                remote_hash,
                                                Some(remote_hlc),
                                                options.now,
                                            ),
                                        )?;
                                        changed_paths.insert(task.rel_path.clone());
                                        break;
                                    }
                                }
                            }
                        }
                        Err(err) => return Err(err),
                    }
                }
            }

            for (chat_idx, mut chat_task) in chat_push_queue.into_iter().enumerate() {
                check_cancelled(&cancel)?;
                emit_progress(
                    progress,
                    SyncProgressEvent::Pushing {
                        done: entity_push_count + chat_idx + 1,
                        total: total_push_items,
                        path: chat_task.meta_rel.clone(),
                    },
                )
                .await;
                for attempt in 0..=max_retries {
                    let msgs_cond = match &chat_task.msgs_expected_etag {
                        Some(etag) => PutCondition::IfMatch(etag.clone()),
                        None => PutCondition::IfNoneMatchAny,
                    };
                    let msgs_put = backend
                        .put(&chat_task.msgs_rel, chat_task.msgs_bytes.clone(), msgs_cond)
                        .await;
                    let msgs_etag = match msgs_put {
                        Ok(meta) => meta.etag,
                        Err(err)
                            if err.code == DuskErrorCode::SyncConflict && attempt < max_retries =>
                        {
                            summary.cas_retries = summary.cas_retries.saturating_add(1);
                            tokio::time::sleep(Duration::from_millis(20 * (1u64 << attempt))).await;
                            remake_chat_push_task(
                                vault_root,
                                backend,
                                &options,
                                &device_short,
                                &default_hlc,
                                view_state.chat(&chat_task.chat_id),
                                sync_state
                                    .entries
                                    .get(&chat_task.meta_rel)
                                    .map(|b| b.base_content_hash.as_str()),
                                &mut chat_task,
                                &mut changed_paths,
                                &mut summary,
                                progress,
                            )
                            .await?;
                            continue;
                        }
                        Err(err) => return Err(err),
                    };

                    commit_entry_baseline(
                        local_root,
                        &mut sync_state,
                        &chat_task.msgs_rel,
                        make_baseline_entry(
                            msgs_etag,
                            chat_task.msgs_hash.clone(),
                            Some(chat_task.msgs_hlc.clone()),
                            options.now,
                        ),
                    )?;

                    let meta_cond = match &chat_task.meta_expected_etag {
                        Some(etag) => PutCondition::IfMatch(etag.clone()),
                        None => PutCondition::IfNoneMatchAny,
                    };
                    match backend
                        .put(&chat_task.meta_rel, chat_task.meta_bytes.clone(), meta_cond)
                        .await
                    {
                        Ok(meta) => {
                            commit_entry_baseline(
                                local_root,
                                &mut sync_state,
                                &chat_task.meta_rel,
                                make_baseline_entry(
                                    meta.etag,
                                    chat_task.meta_hash.clone(),
                                    Some(chat_task.meta_hlc.clone()),
                                    options.now,
                                ),
                            )?;
                            summary.pushed_entities = summary.pushed_entities.saturating_add(1);
                            break;
                        }
                        Err(err)
                            if err.code == DuskErrorCode::SyncConflict && attempt < max_retries =>
                        {
                            summary.cas_retries = summary.cas_retries.saturating_add(1);
                            tokio::time::sleep(Duration::from_millis(20 * (1u64 << attempt))).await;
                            remake_chat_push_task(
                                vault_root,
                                backend,
                                &options,
                                &device_short,
                                &default_hlc,
                                view_state.chat(&chat_task.chat_id),
                                sync_state
                                    .entries
                                    .get(&chat_task.meta_rel)
                                    .map(|b| b.base_content_hash.as_str()),
                                &mut chat_task,
                                &mut changed_paths,
                                &mut summary,
                                progress,
                            )
                            .await?;
                        }
                        Err(err) => return Err(err),
                    }
                }
            }

            for (ep_idx, mut ep_task) in episodes_push_queue.into_iter().enumerate() {
                check_cancelled(&cancel)?;
                emit_progress(
                    progress,
                    SyncProgressEvent::Pushing {
                        done: entity_push_count + chat_push_count + ep_idx + 1,
                        total: total_push_items,
                        path: ep_task.rel_path.clone(),
                    },
                )
                .await;
                for attempt in 0..=max_retries {
                    let cond = match &ep_task.expected_etag {
                        Some(etag) => PutCondition::IfMatch(etag.clone()),
                        None => PutCondition::IfNoneMatchAny,
                    };
                    match backend
                        .put(&ep_task.rel_path, ep_task.bytes.clone(), cond)
                        .await
                    {
                        Ok(meta) => {
                            commit_entry_baseline(
                                local_root,
                                &mut sync_state,
                                &ep_task.rel_path,
                                make_baseline_entry(
                                    meta.etag,
                                    ep_task.content_hash.clone(),
                                    Some(ep_task.hlc.clone()),
                                    options.now,
                                ),
                            )?;
                            summary.pushed_entities = summary.pushed_entities.saturating_add(1);
                            break;
                        }
                        Err(err)
                            if err.code == DuskErrorCode::SyncConflict && attempt < max_retries =>
                        {
                            summary.cas_retries = summary.cas_retries.saturating_add(1);
                            tokio::time::sleep(Duration::from_millis(20 * (1u64 << attempt))).await;
                            let remote_head = backend.head(&ep_task.rel_path).await?;
                            let remote_bytes_raw = backend.get(&ep_task.rel_path).await?;
                            let remote_bytes = decode_payload(0, &remote_bytes_raw)?;
                            let merged = merge_memory_episodes_jsonl(
                                &ep_task.bank_id,
                                MessagesSide {
                                    raw_jsonl: &ep_task.bytes,
                                    device_id: &options.device_id,
                                    device_short: &device_short,
                                },
                                MessagesSide {
                                    raw_jsonl: &remote_bytes,
                                    device_id: "remote",
                                    device_short: "remote00",
                                },
                                options.now.as_millisecond(),
                            )?;
                            for rec in merged.conflict_records {
                                let saved = write_conflict_archive(vault_root, &rec)?;
                                emit_progress(
                                    progress,
                                    SyncProgressEvent::ConflictDetected {
                                        path: ep_task.rel_path.clone(),
                                        conflict_file: saved.clone(),
                                    },
                                )
                                .await;
                                changed_paths.insert(saved);
                                summary.conflicts_created =
                                    summary.conflicts_created.saturating_add(1);
                            }
                            atomic_write_bytes(
                                &local_path_for_vault_rel(vault_root, &ep_task.rel_path),
                                &merged.jsonl_bytes,
                                &ep_task.rel_path,
                            )?;
                            changed_paths.insert(ep_task.rel_path.clone());
                            ep_task.content_hash = sha256_prefixed(&merged.jsonl_bytes);
                            if let Some(last) = merged.episodes.last() {
                                ep_task.hlc = last.hlc.clone();
                            }
                            ep_task.bytes = merged.jsonl_bytes;
                            ep_task.expected_etag = remote_head.and_then(|h| h.etag);
                        }
                        Err(err) => return Err(err),
                    }
                }
            }
        }
    }

    // Ensure local SQLite index reflects all pull/merge/push file mutations BEFORE Step 8 so a
    // failure or cancellation during heartbeat/GC never leaves index.db permanently stale.
    let mut pre_step8_changed: Vec<String> = changed_paths.iter().cloned().collect();
    if !pre_step8_changed.is_empty() {
        emit_progress(progress, SyncProgressEvent::Reindexing).await;
        pre_step8_changed.sort();
        storage.refresh_index_for_paths(&pre_step8_changed)?;
    }

    // -------------------------------------------------------------------------
    // Step 8: Update device acknowledgement heartbeat (CAS retry) & safe GC
    // -------------------------------------------------------------------------
    if !read_only {
        check_cancelled(&cancel)?;
        let ack_path = device_ack_object_path(&options.device_id)?;
        let max_ack_retries = options.max_cas_retries.max(3);
        let mut updated_ack: Option<DeviceAckRecord> = None;

        // Announce this device's own monotonic published generation in EVERY writable mode.
        // `ImmutableManifestLog` already consumed a sequence number when it uploaded a delta
        // manifest in Step 7. Otherwise a fresh generation is claimed only when this run actually
        // published objects: a counter that advanced on every heartbeat could never be caught up
        // by peers and would deadlock tombstone GC forever.
        let self_published_seq = match observed_device_seqs.get(&options.device_id) {
            Some(seq) => *seq,
            None if summary.pushed_blobs > 0 || summary.pushed_entities > 0 => {
                sync_state.next_device_seq()
            }
            None => sync_state.local_device_seq,
        };
        observed_device_seqs.insert(options.device_id.clone(), self_published_seq);
        if sync_state.local_device_seq != local_device_seq_at_start {
            // Persist the counter BEFORE the remote ack PUT so a crash or cancellation can never
            // re-announce a generation already claimed for the operations published by this run.
            // No baseline entry is added here: only already-confirmed entries are re-serialized.
            save_sync_state_atomic(local_root, &sync_state)?;
        }

        for attempt in 0..=max_ack_retries {
            let ack_head = backend.head(&ack_path).await?;
            let mut my_ack = match ack_head.as_ref() {
                Some(_) => {
                    let raw = backend.get(&ack_path).await?;
                    let decoded = decode_payload(0, &raw)?;
                    serde_json::from_slice::<DeviceAckRecord>(&decoded).map_err(|err| {
                        DuskError::new(
                            DuskErrorCode::FormatCorrupted,
                            "error.sync.invalid_device_ack",
                            format!(
                                "failed to parse remote device ack '{}': {err}",
                                options.device_id
                            ),
                            false,
                        )
                    })?
                }
                None => DeviceAckRecord {
                    device_id: options.device_id.clone(),
                    device_name: options.device_name.clone(),
                    gc_epoch: remote_vault_meta.gc_epoch,
                    applied_generations: BTreeMap::new(),
                    last_seen_at: options.now,
                    revoked: false,
                },
            };
            // Always preserve `revoked` state if another device revoked us concurrently.
            my_ack.gc_epoch = remote_vault_meta.gc_epoch;
            my_ack.last_seen_at = options.now;
            for (dev, seq) in &observed_device_seqs {
                my_ack
                    .applied_generations
                    .entry(dev.clone())
                    .and_modify(|cur| *cur = (*cur).max(*seq))
                    .or_insert(*seq);
            }
            let ack_bytes = serde_json::to_vec_pretty(&my_ack).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.sync.serialize_failed",
                    format!("failed to serialize device ack record: {err}"),
                    false,
                )
            })?;
            let ack_cond = if options.concurrency_mode == SyncConcurrencyMode::NativeCas {
                match ack_head.and_then(|h| h.etag) {
                    Some(etag) if !etag.trim().is_empty() => PutCondition::IfMatch(etag),
                    _ => PutCondition::IfNoneMatchAny,
                }
            } else {
                PutCondition::Unconditional
            };
            match backend.put(&ack_path, ack_bytes, ack_cond).await {
                Ok(_) => {
                    updated_ack = Some(my_ack);
                    break;
                }
                Err(err)
                    if err.code == DuskErrorCode::SyncConflict && attempt < max_ack_retries =>
                {
                    tokio::time::sleep(Duration::from_millis(20 * (1u64 << attempt))).await;
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        if let Some(my_ack) = updated_ack {
            save_local_device_ack(vault_root, &my_ack)?;
        }

        if let Some(policy) = options.gc_policy {
            // Strict fail-closed: abort GC if ANY device ack fails to fetch, decode, or parse.
            let devices = read_remote_device_acks(backend, true).await?;
            // Production candidates are discovered from the local vault (which already reflects
            // every tombstone this device applied in Step 5) and merged with caller-supplied ones.
            let pending_tombstones =
                build_pending_tombstones(vault_root, &devices, &options.pending_tombstones);
            if !pending_tombstones.is_empty() {
                let mut gc_changed: Vec<String> = Vec::new();
                for tomb in &pending_tombstones {
                    if !can_physically_gc_tombstone(tomb, &devices, policy, options.now) {
                        continue;
                    }
                    let expected_etag =
                        if options.concurrency_mode == SyncConcurrencyMode::NativeCas {
                            match backend.head(&tomb.rel_path).await? {
                                Some(head) => {
                                    let raw = backend.get(&tomb.rel_path).await?;
                                    let decoded = decode_payload(0, &raw)?;
                                    let (_, _, still_deleted) =
                                        extract_entity_hash_and_hlc(&decoded, &default_hlc);
                                    if !still_deleted {
                                        // Entity was concurrently restored; do not garbage-collect it.
                                        continue;
                                    }
                                    head.etag
                                }
                                None => None,
                            }
                        } else {
                            None
                        };

                    match backend
                        .delete(&tomb.rel_path, expected_etag.as_deref())
                        .await
                    {
                        Ok(()) => {}
                        Err(err) if err.code == DuskErrorCode::NotFound => {}
                        Err(err) if err.code == DuskErrorCode::SyncConflict => continue,
                        Err(err) => return Err(err),
                    }
                    let _ = fs::remove_file(local_path_for_vault_rel(vault_root, &tomb.rel_path));
                    remove_entry_baseline(local_root, &mut sync_state, &tomb.rel_path)?;
                    changed_paths.insert(tomb.rel_path.clone());
                    gc_changed.push(tomb.rel_path.clone());
                    summary.gc_deleted = summary.gc_deleted.saturating_add(1);
                }
                if !gc_changed.is_empty() {
                    storage.refresh_index_for_paths(&gc_changed)?;
                }
            }
        }
    }

    // Commit updated `local_gc_epoch` only after pull, merge, push, heartbeat, and GC all succeeded.
    if sync_state.local_gc_epoch < remote_vault_meta.gc_epoch {
        sync_state.local_gc_epoch = remote_vault_meta.gc_epoch;
    }
    save_sync_state_atomic(local_root, &sync_state)?;

    // -------------------------------------------------------------------------
    // Step 9: Finalize summary
    // -------------------------------------------------------------------------
    let changed_vec: Vec<String> = changed_paths.into_iter().collect();
    summary.changed_paths = changed_vec;

    Ok(summary)
}

type MergedChatPairBytes = (
    Vec<u8>,
    String,
    String,
    Vec<u8>,
    String,
    String,
    Vec<crate::sync::conflict::ConflictArchiveRecord>,
);

#[allow(clippy::too_many_arguments)]
fn merge_chat_pair_bytes(
    is_group: bool,
    chat_id: &str,
    base_meta_hash: Option<&str>,
    local_meta_raw: &[u8],
    remote_meta_raw: &[u8],
    local_msgs_raw: &[u8],
    remote_msgs_raw: &[u8],
    local_device_id: &str,
    local_device_short: &str,
    default_hlc: &str,
    local_leaf: Option<&str>,
    local_swipes: Option<&BTreeMap<String, u32>>,
    ts_ms: i64,
) -> Result<MergedChatPairBytes, DuskError> {
    if is_group {
        let l_meta: GroupChatMeta = serde_json::from_slice(local_meta_raw).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt local group meta: {e}"),
                false,
            )
        })?;
        let r_meta: GroupChatMeta = serde_json::from_slice(remote_meta_raw).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt remote group meta: {e}"),
                false,
            )
        })?;
        let merged = merge_group_chat_bundle(
            chat_id,
            base_meta_hash,
            &l_meta,
            &r_meta,
            MessagesSide {
                raw_jsonl: local_msgs_raw,
                device_id: local_device_id,
                device_short: local_device_short,
            },
            MessagesSide {
                raw_jsonl: remote_msgs_raw,
                device_id: "remote",
                device_short: "remote00",
            },
            local_leaf,
            local_swipes,
            ts_ms,
        )?;
        let mb = serde_json::to_vec_pretty(&merged.meta).map_err(|e| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("serialize merged group meta: {e}"),
                false,
            )
        })?;
        let mh = merged.meta.compute_content_hash()?;
        let mhlc = merged.meta.meta.hlc.clone();
        let ms_hash = sha256_prefixed(&merged.messages_jsonl);
        let ms_hlc = merged
            .messages
            .last()
            .map(|m| m.hlc.clone())
            .unwrap_or_else(|| default_hlc.to_owned());
        Ok((
            mb,
            mh,
            mhlc,
            merged.messages_jsonl,
            ms_hash,
            ms_hlc,
            merged.conflict_records,
        ))
    } else {
        let l_meta: ChatMeta = serde_json::from_slice(local_meta_raw).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt local chat meta: {e}"),
                false,
            )
        })?;
        let r_meta: ChatMeta = serde_json::from_slice(remote_meta_raw).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt remote chat meta: {e}"),
                false,
            )
        })?;
        let merged = merge_chat_bundle(
            chat_id,
            base_meta_hash,
            &l_meta,
            &r_meta,
            MessagesSide {
                raw_jsonl: local_msgs_raw,
                device_id: local_device_id,
                device_short: local_device_short,
            },
            MessagesSide {
                raw_jsonl: remote_msgs_raw,
                device_id: "remote",
                device_short: "remote00",
            },
            local_leaf,
            local_swipes,
            ts_ms,
        )?;
        let mb = serde_json::to_vec_pretty(&merged.meta).map_err(|e| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("serialize merged chat meta: {e}"),
                false,
            )
        })?;
        let mh = merged.meta.compute_content_hash()?;
        let mhlc = merged.meta.meta.hlc.clone();
        let ms_hash = sha256_prefixed(&merged.messages_jsonl);
        let ms_hlc = merged
            .messages
            .last()
            .map(|m| m.hlc.clone())
            .unwrap_or_else(|| default_hlc.to_owned());
        Ok((
            mb,
            mh,
            mhlc,
            merged.messages_jsonl,
            ms_hash,
            ms_hlc,
            merged.conflict_records,
        ))
    }
}

#[allow(clippy::too_many_arguments)]
async fn remake_chat_push_task(
    vault_root: &Path,
    backend: &dyn SyncBackend,
    options: &SyncOptions,
    device_short: &str,
    default_hlc: &str,
    local_vs: Option<&crate::storage::ChatViewState>,
    base_meta_hash: Option<&str>,
    chat_task: &mut PushChatTask,
    changed_paths: &mut BTreeSet<String>,
    summary: &mut SyncRunSummary,
    progress: &Option<mpsc::Sender<SyncProgressEvent>>,
) -> Result<(), DuskError> {
    let remote_meta_head = backend.head(&chat_task.meta_rel).await?;
    let remote_msgs_head = backend.head(&chat_task.msgs_rel).await?;
    let remote_meta_bytes = if remote_meta_head.is_some() {
        backend.get(&chat_task.meta_rel).await?
    } else {
        chat_task.meta_bytes.clone()
    };
    let remote_msgs_bytes = if remote_msgs_head.is_some() {
        backend.get(&chat_task.msgs_rel).await?
    } else {
        Vec::new()
    };
    let _ = decode_payload(0, &remote_meta_bytes)?;
    let _ = decode_payload(0, &remote_msgs_bytes)?;

    let local_leaf = local_vs.and_then(|v| v.active_leaf_msg_id.as_deref());
    let local_swipes = local_vs.map(|v| &v.active_swipes);

    let (mb, mh, mhlc, msgs_b, msgs_h, msgs_hlc, conflicts) = if chat_task.is_group {
        let lm: GroupChatMeta = serde_json::from_slice(&chat_task.meta_bytes).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt local group meta: {e}"),
                false,
            )
        })?;
        let rm: GroupChatMeta = serde_json::from_slice(&remote_meta_bytes).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt remote group meta: {e}"),
                false,
            )
        })?;
        let merged = merge_group_chat_bundle(
            &chat_task.chat_id,
            base_meta_hash,
            &lm,
            &rm,
            MessagesSide {
                raw_jsonl: &chat_task.msgs_bytes,
                device_id: &options.device_id,
                device_short,
            },
            MessagesSide {
                raw_jsonl: &remote_msgs_bytes,
                device_id: "remote",
                device_short: "remote00",
            },
            local_leaf,
            local_swipes,
            options.now.as_millisecond(),
        )?;
        let mb = serde_json::to_vec_pretty(&merged.meta).map_err(|e| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("serialize merged group meta: {e}"),
                false,
            )
        })?;
        let mh = merged.meta.compute_content_hash()?;
        let mhlc = merged.meta.meta.hlc.clone();
        let msgs_h = sha256_prefixed(&merged.messages_jsonl);
        let msgs_hlc = merged
            .messages
            .last()
            .map(|m| m.hlc.clone())
            .unwrap_or_else(|| default_hlc.to_owned());
        (
            mb,
            mh,
            mhlc,
            merged.messages_jsonl,
            msgs_h,
            msgs_hlc,
            merged.conflict_records,
        )
    } else {
        let lm: ChatMeta = serde_json::from_slice(&chat_task.meta_bytes).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt local chat meta: {e}"),
                false,
            )
        })?;
        let rm: ChatMeta = serde_json::from_slice(&remote_meta_bytes).map_err(|e| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.sync.invalid_meta",
                format!("corrupt remote chat meta: {e}"),
                false,
            )
        })?;
        let merged = merge_chat_bundle(
            &chat_task.chat_id,
            base_meta_hash,
            &lm,
            &rm,
            MessagesSide {
                raw_jsonl: &chat_task.msgs_bytes,
                device_id: &options.device_id,
                device_short,
            },
            MessagesSide {
                raw_jsonl: &remote_msgs_bytes,
                device_id: "remote",
                device_short: "remote00",
            },
            local_leaf,
            local_swipes,
            options.now.as_millisecond(),
        )?;
        let mb = serde_json::to_vec_pretty(&merged.meta).map_err(|e| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("serialize merged chat meta: {e}"),
                false,
            )
        })?;
        let mh = merged.meta.compute_content_hash()?;
        let mhlc = merged.meta.meta.hlc.clone();
        let msgs_h = sha256_prefixed(&merged.messages_jsonl);
        let msgs_hlc = merged
            .messages
            .last()
            .map(|m| m.hlc.clone())
            .unwrap_or_else(|| default_hlc.to_owned());
        (
            mb,
            mh,
            mhlc,
            merged.messages_jsonl,
            msgs_h,
            msgs_hlc,
            merged.conflict_records,
        )
    };

    for rec in conflicts {
        let saved = write_conflict_archive(vault_root, &rec)?;
        emit_progress(
            progress,
            SyncProgressEvent::ConflictDetected {
                path: chat_task.meta_rel.clone(),
                conflict_file: saved.clone(),
            },
        )
        .await;
        changed_paths.insert(saved);
        summary.conflicts_created = summary.conflicts_created.saturating_add(1);
    }

    atomic_write_bytes(
        &local_path_for_vault_rel(vault_root, &chat_task.meta_rel),
        &mb,
        &chat_task.meta_rel,
    )?;
    atomic_write_bytes(
        &local_path_for_vault_rel(vault_root, &chat_task.msgs_rel),
        &msgs_b,
        &chat_task.msgs_rel,
    )?;
    changed_paths.insert(chat_task.meta_rel.clone());
    changed_paths.insert(chat_task.msgs_rel.clone());

    chat_task.meta_bytes = mb;
    chat_task.meta_hash = mh;
    chat_task.meta_hlc = mhlc;
    chat_task.meta_expected_etag = remote_meta_head.and_then(|h| h.etag);
    chat_task.msgs_bytes = msgs_b;
    chat_task.msgs_hash = msgs_h;
    chat_task.msgs_hlc = msgs_hlc;
    chat_task.msgs_expected_etag = remote_msgs_head.and_then(|h| h.etag);
    Ok(())
}

fn extract_chat_meta_business_hash(is_group: bool, bytes: &[u8]) -> String {
    if is_group {
        if let Ok(meta) = serde_json::from_slice::<GroupChatMeta>(bytes) {
            if let Ok(h) = meta.compute_content_hash() {
                return h;
            }
        }
    } else if let Ok(meta) = serde_json::from_slice::<ChatMeta>(bytes) {
        if let Ok(h) = meta.compute_content_hash() {
            return h;
        }
    }
    sha256_prefixed(bytes)
}

fn hlc_device_short<'a>(hlc: &'a str, fallback: &'a str) -> &'a str {
    if hlc.len() == 27 && hlc.as_bytes()[13] == b'-' && hlc.as_bytes()[18] == b'-' {
        &hlc[19..27]
    } else {
        fallback
    }
}
